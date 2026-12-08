#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-only
"""Verify codec reference fixtures offline (tracked repo assets + CLI round-trips) and optionally against LibreSprite C++."""

import argparse
from contextlib import contextmanager, nullcontext
import json
import struct
import subprocess
import tempfile
import zlib
from pathlib import Path

_ADAM7_PASSES = (
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
)

_VALID_PNG_DEPTHS = {
    0: {1, 2, 4, 8, 16},
    2: {8, 16},
    3: {1, 2, 4, 8},
    4: {8, 16},
    6: {8, 16},
}


def _unfilter_scanlines(raw: bytes, idx: int, width: int, height: int, bpp: int, channels: int) -> tuple[list[bytes], int]:
    if width == 0 or height == 0:
        return [], idx
    bits_per_pixel = bpp * channels
    stride = (width * bits_per_pixel + 7) // 8
    filter_step = max(1, (bits_per_pixel + 7) // 8)
    rows: list[bytes] = []
    prev = bytearray(stride)
    for _ in range(height):
        if idx + 1 + stride > len(raw):
            raise ValueError("truncated PNG scanline stream")
        ftype = raw[idx]
        idx += 1
        scan = bytearray(raw[idx : idx + stride])
        idx += stride
        if ftype == 0:
            pass
        elif ftype == 1:
            for i in range(filter_step, stride):
                scan[i] = (scan[i] + scan[i - filter_step]) & 0xFF
        elif ftype == 2:
            for i in range(stride):
                scan[i] = (scan[i] + prev[i]) & 0xFF
        elif ftype == 3:
            for i in range(stride):
                a = scan[i - filter_step] if i >= filter_step else 0
                scan[i] = (scan[i] + ((a + prev[i]) >> 1)) & 0xFF
        elif ftype == 4:
            for i in range(stride):
                a = scan[i - filter_step] if i >= filter_step else 0
                b = prev[i]
                c = prev[i - filter_step] if i >= filter_step else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                scan[i] = (scan[i] + pr) & 0xFF
        else:
            raise ValueError(f"unsupported PNG filter {ftype}")
        rows.append(bytes(scan))
        prev = scan
    return rows, idx


def _extract_samples(row: bytes, width: int, bpp: int, channels: int) -> list[int]:
    total = width * channels
    if bpp == 8:
        return list(row[:total])
    if bpp == 16:
        return [struct.unpack_from(">H", row, i * 2)[0] for i in range(total)]
    samples: list[int] = []
    mask = (1 << bpp) - 1
    per_byte = 8 // bpp
    for byte in row:
        for shift_idx in range(per_byte):
            if len(samples) >= total:
                break
            shift = 8 - bpp * (shift_idx + 1)
            samples.append((byte >> shift) & mask)
    return samples[:total]


def decode_png(path: Path) -> dict:
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError(f"{path}: not a PNG")
    pos = 8
    idat = bytearray()
    plte = None
    trns = b""
    w = h = bpp = ctype = interlace = None
    saw_iend = False
    while pos + 8 <= len(data):
        length, kind = struct.unpack_from(">I4s", data, pos)
        pos += 8
        if pos + length + 4 > len(data):
            raise ValueError(f"{path}: truncated PNG chunk {kind!r}")
        chunk = data[pos : pos + length]
        pos += length + 4
        if kind == b"IHDR":
            if length != 13:
                raise ValueError(f"{path}: invalid IHDR length {length}")
            w, h, bpp, ctype, comp, filt, interlace = struct.unpack(">IIBBBBB", chunk)
            if comp != 0 or filt != 0 or interlace not in (0, 1):
                raise ValueError(f"{path}: unsupported PNG header flags")
            if ctype not in _VALID_PNG_DEPTHS or bpp not in _VALID_PNG_DEPTHS[ctype]:
                raise ValueError(f"{path}: invalid PNG color_type={ctype} bpp={bpp}")
        elif kind == b"PLTE":
            if length % 3 != 0:
                raise ValueError(f"{path}: invalid PLTE length {length}")
            plte = [tuple(chunk[i : i + 3]) for i in range(0, len(chunk), 3)]
        elif kind == b"tRNS":
            trns = chunk
        elif kind == b"IDAT":
            idat.extend(chunk)
        elif kind == b"IEND":
            saw_iend = True
            break

    if w is None or not saw_iend or not idat:
        raise ValueError(f"{path}: missing IHDR, IDAT, or IEND")

    raw = zlib.decompress(bytes(idat))
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]

    if interlace == 0:
        raw_rows, idx = _unfilter_scanlines(raw, 0, w, h, bpp, channels)
        if idx != len(raw):
            raise ValueError(f"{path}: trailing bytes in PNG stream ({len(raw) - idx})")
        sample_grid = [_extract_samples(r, w, bpp, channels) for r in raw_rows]
    else:
        sample_grid = [[0] * (w * channels) for _ in range(h)]
        raw_rows = []
        idx = 0
        for x0, y0, dx, dy in _ADAM7_PASSES:
            pw = (w - x0 + dx - 1) // dx if w > x0 else 0
            ph = (h - y0 + dy - 1) // dy if h > y0 else 0
            if pw == 0 or ph == 0:
                continue
            pass_rows, idx = _unfilter_scanlines(raw, idx, pw, ph, bpp, channels)
            for py, prow in enumerate(pass_rows):
                y = y0 + py * dy
                psamples = _extract_samples(prow, pw, bpp, channels)
                for px in range(pw):
                    x = x0 + px * dx
                    dst = px * channels
                    sample_grid[y][x * channels : (x + 1) * channels] = psamples[dst : dst + channels]
        if idx != len(raw):
            raise ValueError(f"{path}: trailing bytes in interlaced PNG stream ({len(raw) - idx})")
        if bpp == 8:
            raw_rows = [bytes(row) for row in sample_grid]

    trns_gray = struct.unpack(">H", trns[:2])[0] if ctype == 0 and len(trns) >= 2 else None
    trns_rgb = struct.unpack(">HHH", trns[:6]) if ctype == 2 and len(trns) >= 6 else None
    max_sample = (1 << bpp) - 1

    def to_u8(val: int) -> int:
        if bpp == 8:
            return val
        if bpp == 16:
            return val >> 8
        return (val * 255 + max_sample // 2) // max_sample

    rgba = bytearray()
    for row_samples in sample_grid:
        if ctype == 6:
            for i in range(0, len(row_samples), 4):
                rgba.extend(to_u8(v) for v in row_samples[i : i + 4])
        elif ctype == 2:
            for i in range(0, len(row_samples), 3):
                r, g, b = row_samples[i : i + 3]
                a = 0 if trns_rgb == (r, g, b) else 255
                rgba.extend((to_u8(r), to_u8(g), to_u8(b), a))
        elif ctype == 4:
            for i in range(0, len(row_samples), 2):
                g, a = to_u8(row_samples[i]), to_u8(row_samples[i + 1])
                rgba.extend((g, g, g, a))
        elif ctype == 0:
            for g in row_samples:
                g8 = to_u8(g)
                a = 0 if trns_gray == g else 255
                rgba.extend((g8, g8, g8, a))
        elif ctype == 3:
            if plte is None:
                raise ValueError(f"{path}: indexed PNG missing PLTE")
            for p in row_samples:
                if p >= len(plte):
                    raise ValueError(f"{path}: palette index {p} out of range ({len(plte)})")
                rgb = plte[p]
                a = trns[p] if p < len(trns) else 255
                rgba.extend((*rgb, a))

    return {
        "width": w,
        "height": h,
        "bpp": bpp,
        "color_type": ctype,
        "interlace": interlace,
        "plte": plte,
        "trns": trns,
        "rows": raw_rows,
        "rgba": bytes(rgba),
    }


def _read_ase_string(buf: bytes, offset: int) -> tuple[str, int]:
    (slen,) = struct.unpack_from("<H", buf, offset)
    offset += 2
    text = buf[offset : offset + slen].decode("utf-8")
    return text, offset + slen


def inspect_ase(path: Path) -> dict:
    data = path.read_bytes()
    if len(data) < 128:
        raise ValueError(f"{path}: truncated ASE header")
    size, magic, frames, w, h, bpp, flags, speed = struct.unpack_from("<IHHHHHIH", data, 0)
    if magic != 0xA5E0 or size != len(data):
        raise ValueError(f"{path}: invalid ASE header")
    transparent = data[28]
    ncolors = struct.unpack_from("<H", data, 32)[0] or 256
    pixel_w, pixel_h = data[34], data[35]
    grid = list(struct.unpack_from("<hhHH", data, 36))

    pos = 128
    layers: list[dict] = []
    cels: list[dict] = []
    tags: list[dict] = []
    palettes: dict[int, list[dict]] = {}
    sprite_user_data = None
    frame_durations: list[int] = []
    chunk_types: set[str] = set()
    unhandled: set[str] = set()
    modern_palette = False

    for frame_idx in range(frames):
        fsize, fmagic, old_cnt, dur, _res, ext_cnt = struct.unpack_from("<IHHH2sI", data, pos)
        if fmagic != 0xF1FA:
            raise ValueError(f"{path}: invalid ASE frame magic")
        cnt = ext_cnt if (old_cnt == 0xFFFF and ext_cnt > 0) else old_cnt
        frame_durations.append(dur or speed)
        cpos = pos + 16
        anchor: tuple[str, int] = ("sprite", 0)
        frame_palette = None

        for _ in range(cnt):
            csize, ckind = struct.unpack_from("<IH", data, cpos)
            chunk = data[cpos + 6 : cpos + csize]
            cpos += csize
            chunk_types.add(hex(ckind))

            if ckind == 0x2004:
                lflags, ltype, level, _dw, _dh, blend, opacity = struct.unpack_from("<HHHHHHB3x", chunk, 0)
                name, _ = _read_ase_string(chunk, 16)
                layers.append(
                    {
                        "name": name,
                        "flags": lflags,
                        "type": ltype,
                        "level": level,
                        "blend": blend,
                        "opacity": opacity,
                        "user_data": None,
                    }
                )
                anchor = ("layer", len(layers) - 1)
            elif ckind == 0x2005:
                layer_idx, cx, cy, opacity, cel_type, cz = struct.unpack_from("<HhhBHh5x", chunk, 0)
                entry: dict = {
                    "frame": frame_idx,
                    "layer": layer_idx,
                    "x": cx,
                    "y": cy,
                    "z": cz,
                    "opacity": opacity,
                    "cel_type": cel_type,
                    "user_data": None,
                }
                if cel_type == 1:
                    entry["link_frame"] = struct.unpack_from("<H", chunk, 16)[0]
                elif cel_type in (0, 2):
                    cw, ch = struct.unpack_from("<HH", chunk, 16)
                    entry["width"] = cw
                    entry["height"] = ch
                cels.append(entry)
                anchor = ("cel", len(cels) - 1)
            elif ckind == 0x2018:
                (tcount,) = struct.unpack_from("<H8x", chunk, 0)
                toff = 10
                start_tag = len(tags)
                for _ in range(tcount):
                    tfrom, tto, tdir, trepeat = struct.unpack_from("<HHBH6x", chunk, toff)
                    tr, tg, tb = struct.unpack_from("<3B1x", chunk, toff + 13)
                    tname, toff = _read_ase_string(chunk, toff + 17)
                    tags.append(
                        {
                            "name": tname,
                            "from": tfrom,
                            "to": tto,
                            "direction": tdir,
                            "repeat": trepeat,
                            "color": [tr, tg, tb],
                            "user_data": None,
                        }
                    )
                anchor = ("tag", start_tag) if len(tags) > start_tag else ("opaque", 0)
            elif ckind == 0x2019:
                psize, pfrom, pto = struct.unpack_from("<III8x", chunk, 0)
                poff = 20
                entries = [{"color": [0, 0, 0, 255], "name": None} for _ in range(psize)]
                for pidx in range(pfrom, pto + 1):
                    pflags, pr, pg, pb, pa = struct.unpack_from("<H4B", chunk, poff)
                    poff += 6
                    pname = None
                    if pflags & 1:
                        pname, poff = _read_ase_string(chunk, poff)
                    entries[pidx] = {"color": [pr, pg, pb, pa], "name": pname}
                frame_palette = entries
                modern_palette = True
            elif ckind in (0x0004, 0x000B, 0x0011) and not modern_palette:
                six_bits = ckind != 0x0004
                (packets,) = struct.unpack_from("<H", chunk, 0)
                poff = 2
                pidx = 0
                entries = frame_palette or []
                for _ in range(packets):
                    skip_n, count_n = chunk[poff], chunk[poff + 1] or 256
                    poff += 2
                    pidx += skip_n
                    if pidx + count_n > len(entries):
                        entries.extend([{"color": [0, 0, 0, 255], "name": None}] * (pidx + count_n - len(entries)))
                    for i in range(pidx, pidx + count_n):
                        r, g, b = chunk[poff], chunk[poff + 1], chunk[poff + 2]
                        poff += 3
                        if six_bits:
                            r = (min(r, 63) << 2) | (min(r, 63) >> 4)
                            g = (min(g, 63) << 2) | (min(g, 63) >> 4)
                            b = (min(b, 63) << 2) | (min(b, 63) >> 4)
                        entries[i] = {"color": [r, g, b, 255], "name": None}
                    pidx += count_n
                frame_palette = entries
            elif ckind == 0x2020:
                (uflags,) = struct.unpack_from("<I", chunk, 0)
                uoff = 4
                utext = None
                ucolor = None
                if uflags & 1:
                    utext, uoff = _read_ase_string(chunk, uoff)
                if uflags & 2:
                    ucolor = list(chunk[uoff : uoff + 4])
                    uoff += 4
                udata = {"text": utext, "color": ucolor}
                kind_a, idx_a = anchor
                if kind_a == "sprite":
                    sprite_user_data = udata
                elif kind_a == "layer":
                    layers[idx_a]["user_data"] = udata
                elif kind_a == "cel":
                    cels[idx_a]["user_data"] = udata
                elif kind_a == "tag":
                    tags[idx_a]["user_data"] = udata
                    anchor = ("tag", idx_a + 1) if idx_a + 1 < len(tags) else ("opaque", 0)
            elif ckind not in (0x0004, 0x000B, 0x0011):
                unhandled.add(hex(ckind))
                anchor = ("opaque", 0)

        if frame_palette is not None:
            palettes[frame_idx] = frame_palette
        pos += fsize

    return {
        "width": w,
        "height": h,
        "depth_bpp": bpp,
        "frames": frames,
        "flags": flags,
        "transparent": transparent,
        "ncolors": ncolors,
        "pixel_ratio": [pixel_w or 1, pixel_h or 1],
        "grid": grid,
        "frame_durations": frame_durations,
        "layers": layers,
        "cels": cels,
        "tags": tags,
        "palettes": palettes,
        "sprite_user_data": sprite_user_data,
        "chunk_types_sample": sorted(chunk_types),
        "unhandled_chunks": sorted(unhandled),
    }


def compare_ase_metadata(expected: dict, actual: dict) -> list[str]:
    diffs: list[str] = []
    for key in (
        "width",
        "height",
        "depth_bpp",
        "frames",
        "flags",
        "transparent",
        "ncolors",
        "pixel_ratio",
        "grid",
        "frame_durations",
        "layers",
        "tags",
        "palettes",
        "sprite_user_data",
        "unhandled_chunks",
    ):
        if expected.get(key) != actual.get(key):
            diffs.append(f"ASE {key} mismatch:\n  expected={expected.get(key)}\n  actual={actual.get(key)}")

    exp_cels = {(c["frame"], c["layer"]): c for c in expected.get("cels", [])}
    act_cels = {(c["frame"], c["layer"]): c for c in actual.get("cels", [])}
    if exp_cels != act_cels:
        diffs.append(f"ASE cels mismatch:\n  expected={exp_cels}\n  actual={act_cels}")
    return diffs


def _ase_str(text: str) -> bytes:
    raw = text.encode("utf-8")
    return struct.pack("<H", len(raw)) + raw


def _ase_chunk(kind: int, body: bytes) -> bytes:
    return struct.pack("<IH", len(body) + 6, kind) + body


def _ase_user_data(text: str | None = None, color: tuple[int, int, int, int] | None = None) -> bytes:
    flags = (1 if text is not None else 0) | (2 if color is not None else 0)
    body = bytearray(struct.pack("<I", flags))
    if text is not None:
        body.extend(_ase_str(text))
    if color is not None:
        body.extend(bytes(color))
    return _ase_chunk(0x2020, bytes(body))


def build_compatibility_sample_ase(depth_bpp: int, layer_opacity: int = 190) -> bytes:
    """Synthesize compatibility::sample(depth) as an ASE binary."""
    if depth_bpp == 32:
        pixels = bytes([200, 40, 20, 255, 0, 0, 0, 0, 0, 50, 200, 255])
    elif depth_bpp == 16:
        pixels = bytes([150, 255, 0, 0, 75, 255])
    elif depth_bpp == 8:
        pixels = bytes([1, 0, 2])
    else:
        raise ValueError(f"unsupported ASE bpp {depth_bpp}")

    palette = [
        ((0, 0, 0, 0), "Color 0"),
        ((200, 40, 20, 255), "Color 1"),
        ((0, 50, 200, 255), "Color 2"),
    ]

    # Frame 0 chunks
    f0_chunks: list[bytes] = []
    for lname, op in (("Layer 1", 255), ("Highlights", layer_opacity)):
        lbody = struct.pack("<HHHHHHB3x", 1, 0, 0, 0, 0, 0, op) + _ase_str(lname)
        f0_chunks.append(_ase_chunk(0x2004, lbody))
        if lname == "Highlights":
            f0_chunks.append(_ase_user_data(text="Layer note"))

    # Tag chunk + tag user data
    tbody = bytearray(struct.pack("<H8x", 1))
    tbody.extend(struct.pack("<HHBH6x", 0, 1, 2, 3))
    tbody.extend(struct.pack("<3B1x", 20, 200, 100))
    tbody.extend(_ase_str("Idle"))
    f0_chunks.append(_ase_chunk(0x2018, bytes(tbody)))
    f0_chunks.append(_ase_user_data(text="Tag note"))

    # Palette chunk
    pbody = bytearray(struct.pack("<III8x", len(palette), 0, len(palette) - 1))
    for rgba, name in palette:
        pbody.extend(struct.pack("<H4B", 1, *rgba))
        pbody.extend(_ase_str(name))
    f0_chunks.append(_ase_chunk(0x2019, bytes(pbody)))

    # Cel on layer 1, frame 0
    comp = zlib.compress(pixels)
    c0_body = struct.pack("<HhhBHh5xHH", 1, 1, 2, 255, 2, 0, 3, 1) + comp
    f0_chunks.append(_ase_chunk(0x2005, c0_body))

    # Frame 1 chunks: linked cel to frame 0
    c1_body = struct.pack("<HhhBHh5xH", 1, 2, 2, 255, 1, 0, 0)
    f1_chunks = [_ase_chunk(0x2005, c1_body)]

    def make_frame(dur: int, chunks: list[bytes]) -> bytes:
        blob = b"".join(chunks)
        return struct.pack("<IHHH2xI", len(blob) + 16, 0xF1FA, len(chunks), dur, len(chunks)) + blob

    frames_blob = make_frame(80, f0_chunks) + make_frame(130, f1_chunks)
    total_size = 128 + len(frames_blob)
    header = bytearray(128)
    struct.pack_into("<IHHHHHIH", header, 0, total_size, 0xA5E0, 2, 5, 4, depth_bpp, 1, 80)
    header[28] = 0
    struct.pack_into("<H", header, 32, len(palette))
    header[34] = 1
    header[35] = 1
    return bytes(header) + frames_blob


def build_a01_libresprite_chunks_ase() -> bytes:
    """Synthesize an ASE exercising every LibreSprite chunk type (0x0004, 0x2004, 0x2005 raw/link/zlib, 0x2018, 0x2020)."""
    f0_chunks: list[bytes] = [_ase_user_data(text="Sprite note", color=(10, 20, 30, 255))]

    # 0x0004 only (256-entry opaque palette, no 0x2019)
    p0004 = bytearray(struct.pack("<HBB", 1, 0, 0))
    for i in range(256):
        p0004.extend((i, 255 - i, 40))
    f0_chunks.append(_ase_chunk(0x0004, bytes(p0004)))

    # 0x2004: background layer + group layer + child layer with user data
    f0_chunks.append(_ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 0x000B, 0, 0, 0, 0, 0, 255) + _ase_str("Background")))
    f0_chunks.append(_ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 0x0003, 1, 0, 0, 0, 0, 0) + _ase_str("Group")))
    f0_chunks.append(_ase_user_data(color=(90, 80, 70, 255)))
    f0_chunks.append(_ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 0x0003, 0, 1, 0, 0, 5, 180) + _ase_str("Lighten Child")))
    f0_chunks.append(_ase_user_data(text="Child note"))

    # 0x2018 + sparse 0x2020
    tbody = bytearray(struct.pack("<H8x", 2))
    for tname, tfrom, tto, tdir, trepeat, tcol in (
        ("Intro", 0, 0, 0, 0, (255, 0, 0)),
        ("Loop", 0, 1, 3, 2, (0, 255, 128)),
    ):
        tbody.extend(struct.pack("<HHBH6x", tfrom, tto, tdir, trepeat))
        tbody.extend(struct.pack("<3B1x", *tcol))
        tbody.extend(_ase_str(tname))
    f0_chunks.append(_ase_chunk(0x2018, bytes(tbody)))
    f0_chunks.append(_ase_user_data())
    f0_chunks.append(_ase_user_data(text="Second tag", color=(1, 2, 3, 255)))

    # 0x2005 raw (type 0) + compressed (type 2) + user data
    f0_chunks.append(_ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 0, 0, 0, 255, 0, 0, 4, 3) + bytes([1] * 12)))
    f0_chunks.append(_ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 2, 1, 1, 200, 2, -1, 2, 2) + zlib.compress(bytes([2, 3, 4, 5]))))
    f0_chunks.append(_ase_user_data(text="Cel note", color=(40, 50, 60, 255)))

    # Frame 1: 0x2005 link (type 1)
    f1_chunks = [_ase_chunk(0x2005, struct.pack("<HhhBHh5xH", 2, 1, 1, 150, 1, 4, 0))]

    def make_frame(dur: int, chunks: list[bytes]) -> bytes:
        blob = b"".join(chunks)
        return struct.pack("<IHHH2xI", len(blob) + 16, 0xF1FA, len(chunks), dur, len(chunks)) + blob

    frames_blob = make_frame(80, f0_chunks) + make_frame(120, f1_chunks)
    header = bytearray(128)
    struct.pack_into("<IHHHHHIH", header, 0, 128 + len(frames_blob), 0xA5E0, 2, 4, 3, 8, 1, 80)
    header[34] = 1
    header[35] = 1
    return bytes(header) + frames_blob


def build_a01_legacy6bit_ase() -> bytes:
    """Synthesize a 6-bit 0x000b FLI_COLOR ASE fixture."""
    p000b = bytearray(struct.pack("<HBB", 1, 0, 3))
    p000b.extend((0, 0, 0, 63, 0, 0, 0, 63, 31))
    chunks = [
        _ase_chunk(0x000B, bytes(p000b)),
        _ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 0x0003, 0, 0, 0, 0, 0, 255) + _ase_str("Layer 1")),
        _ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 0, 0, 0, 255, 0, 0, 2, 2) + bytes([1, 2, 2, 1])),
    ]
    blob = b"".join(chunks)
    frame = struct.pack("<IHHH2xI", len(blob) + 16, 0xF1FA, len(chunks), 100, len(chunks)) + blob
    header = bytearray(128)
    struct.pack_into("<IHHHHHIH", header, 0, 128 + len(frame), 0xA5E0, 1, 2, 2, 8, 1, 100)
    header[32] = 3
    header[34] = 1
    header[35] = 1
    return bytes(header) + frame


def run_cli(exe: str, args: list[str], cwd: Path | None = None) -> subprocess.CompletedProcess:
    proc = subprocess.run([exe, *args], cwd=cwd, capture_output=True, text=True)
    if proc.returncode != 0:
        raise RuntimeError(f"command failed ({proc.returncode}): {exe} {' '.join(args)}\n{proc.stderr}")
    return proc


@contextmanager
def reference_case(name: str, failures: list[str]):
    """Report a fixture difference while preserving the remaining reference comparisons."""
    try:
        yield
    except (AssertionError, OSError, RuntimeError, ValueError) as error:
        failures.append(name)
        print(f"[DIFF] {name}: {error or 'outputs differ'}")
    else:
        print(f"[PASS] {name}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pixelee", required=True, help="Path to pixelee-studio binary")
    parser.add_argument("--libresprite", help="Optional path to LibreSprite C++ binary")
    parser.add_argument("--repo-root", default=".", help="Repository root")
    parser.add_argument("--output-dir", type=Path, help="Create this directory and retain comparison artifacts")
    args = parser.parse_args()

    root = Path(args.repo_root).resolve()
    matrix_path = Path(__file__).resolve().with_name("matrix.json")
    matrix = json.loads(matrix_path.read_text(encoding="utf-8"))
    print(f"Loaded {len(matrix['cases'])} codec fixture cases from {matrix_path.name}")

    if args.output_dir:
        args.output_dir.mkdir(parents=True, exist_ok=False)
        output = nullcontext(args.output_dir.resolve())
    else:
        output = tempfile.TemporaryDirectory(prefix="pixelee-codecs-ref-")
    with output as tmp:
        tmp_dir = Path(tmp)

        # 1. Tracked splash.ase vs splash.png + ASE metadata inspection
        splash_ase = root / "data" / "splash.ase"
        splash_png = root / "data" / "splash.png"
        ase_meta = inspect_ase(splash_ase)
        assert (ase_meta["width"], ase_meta["height"], ase_meta["depth_bpp"]) == (320, 160, 8)
        assert len(ase_meta["layers"]) == 54 and ase_meta["frames"] == 1
        rust_splash = tmp_dir / "splash_rust.png"
        run_cli(args.pixelee, ["--batch", str(splash_ase), "--save-as", str(rust_splash)])

        ref_img = decode_png(splash_png)
        got_img = decode_png(rust_splash)
        assert (ref_img["width"], ref_img["height"]) == (got_img["width"], got_img["height"])
        assert ref_img["rgba"] == got_img["rgba"], "splash RGBA pixels mismatch"
        assert ref_img["rows"] == got_img["rows"], "splash indexed rows mismatch"
        assert ref_img["plte"] == got_img["plte"], "splash PLTE mismatch"
        assert ref_img["trns"] == got_img["trns"], "splash tRNS mismatch"
        print(
            f"[PASS] codec-splash-ase-vs-png: {ase_meta['width']}x{ase_meta['height']} "
            f"bpp={ase_meta['depth_bpp']} layers={len(ase_meta['layers'])} chunks={ase_meta['chunk_types_sample']}"
        )

        # 2. All tracked raster/font/icon/skin assets decode cleanly
        tracked_checks = [
            ("data/fonts/allegro.pcx", 257, 321),
            ("data/fonts/anipro_fixed.pcx", 225, 22),
            ("data/fonts/anipro_variable.pcx", 225, 22),
            ("data/fonts/ase1.pcx", 177, 154),
            ("data/fonts/ase2.pcx", 257, 449),
            ("data/icons/ase16.png", 16, 16),
            ("data/icons/ase32.png", 32, 32),
            ("data/icons/ase48.png", 48, 48),
            ("data/icons/ase64.png", 64, 64),
            ("data/icons/ase.ico", 64, 64),
            ("data/icons/doc16.png", 16, 16),
            ("data/icons/doc32.png", 32, 32),
            ("data/icons/doc48.png", 48, 48),
            ("data/icons/doc64.png", 64, 64),
            ("data/icons/doc.ico", 64, 64),
            ("data/skins/classic/palette.png", 16, 16),
            ("data/skins/classic/sheet.png", 300, 272),
            ("data/skins/default/palette.png", 16, 16),
            ("data/skins/default/sheet.png", 300, 272),
        ]
        for idx_asset, (rel, ew, eh) in enumerate(tracked_checks):
            src = root / rel
            out = tmp_dir / f"tracked_{idx_asset}_{src.stem}.png"
            run_cli(args.pixelee, ["--batch", str(src), "--save-as", str(out)])
            decoded = decode_png(out)
            assert (decoded["width"], decoded["height"]) == (ew, eh), f"{rel} size mismatch: {decoded['width']}x{decoded['height']}"
            if src.suffix.lower() == ".png":
                orig_png = decode_png(src)
                for off in range(0, len(orig_png["rgba"]), 4):
                    pa = orig_png["rgba"][off : off + 4]
                    pb = decoded["rgba"][off : off + 4]
                    if pa != pb:
                        assert pa[3] == 0 and pb == b"\x00\x00\x00\x00", (
                            f"{rel} PNG round-trip pixel mismatch at byte {off}: {tuple(pa)} vs {tuple(pb)}"
                        )
        print(f"[PASS] tracked assets decode/roundtrip ({len(tracked_checks)} assets)")

        # 3. Synthesize compatibility::sample(Rgba/Grayscale/Indexed) and verify ASE & codec round-trips
        sample_files: dict[int, Path] = {}
        for label, bpp in (("rgba", 32), ("gray", 16), ("indexed", 8)):
            src_ase = tmp_dir / f"sample_{label}.ase"
            src_ase.write_bytes(build_compatibility_sample_ase(bpp))
            sample_files[bpp] = src_ase
            src_meta = inspect_ase(src_ase)

            rt_ase = tmp_dir / f"rt_{label}.ase"
            frame_png = tmp_dir / f"frame_{label}.png"
            run_cli(
                args.pixelee,
                ["--batch", str(src_ase), "--save-as", str(rt_ase), "--save-as", str(frame_png)],
            )
            rt_meta = inspect_ase(rt_ase)
            diffs = compare_ase_metadata(src_meta, rt_meta)
            assert not diffs, f"ASE round-trip {label} diffs:\n" + "\n".join(diffs)
            f1 = decode_png(tmp_dir / f"frame_{label}1.png")
            f2 = decode_png(tmp_dir / f"frame_{label}2.png")
            assert (f1["width"], f1["height"]) == (5, 4) and (f2["width"], f2["height"]) == (5, 4)
            assert f1["rgba"] != f2["rgba"], f"{label} linked cel at different x should render differently"
            print(f"[PASS] codec-ase-roundtrip-{label}-linked (ASE metadata + frame PNGs)")

        # 3b. A01: edited ASE round-trips across every chunk LibreSprite writes/reads
        a01_full = tmp_dir / "a01_libresprite_chunks.ase"
        a01_full.write_bytes(build_a01_libresprite_chunks_ase())
        a01_edited = tmp_dir / "a01_edited.ase"
        a01_frame = tmp_dir / "a01_edited_frame.png"
        run_cli(
            args.pixelee,
            ["--batch", str(a01_full), "--scale", "2", "--save-as", str(a01_edited), "--save-as", str(a01_frame)],
        )
        a01_meta = inspect_ase(a01_edited)
        assert (a01_meta["width"], a01_meta["height"]) == (8, 6)
        assert not a01_meta["unhandled_chunks"], f"unexpected unhandled chunks: {a01_meta['unhandled_chunks']}"
        assert len(a01_meta["layers"]) == 3 and a01_meta["layers"][1]["type"] == 1
        assert a01_meta["sprite_user_data"] == {"text": "Sprite note", "color": [10, 20, 30, 255]}
        assert a01_meta["tags"][1]["user_data"] == {"text": "Second tag", "color": [1, 2, 3, 255]}
        assert len(a01_meta["palettes"][0]) == 256
        a01_6bit = tmp_dir / "a01_6bit.ase"
        a01_6bit.write_bytes(build_a01_legacy6bit_ase())
        a01_6bit_edited = tmp_dir / "a01_6bit_edited.ase"
        run_cli(args.pixelee, ["--batch", str(a01_6bit), "--scale", "2", "--save-as", str(a01_6bit_edited)])
        a01_6bit_meta = inspect_ase(a01_6bit_edited)
        assert a01_6bit_meta["palettes"][0][1]["color"] == [255, 0, 0, 255]
        assert a01_6bit_meta["palettes"][0][2]["color"] == [0, 255, 125, 255]
        print("[PASS] codec-ase-edited-libresprite-chunks (0x0004, 0x000b, 0x2004, 0x2005, 0x2018, 0x2019, 0x2020)")

        # 4. PCX, FLC, GIF, animated WebP, Pixly (.anim), BMP/QOI/TGA/JPG/ICO offline round-trips
        idx_opaque = tmp_dir / "sample_indexed_opaque.ase"
        idx_opaque.write_bytes(build_compatibility_sample_ase(8, layer_opacity=255))
        rgba_src = tmp_dir / "sample_rgba_opaque.ase"
        rgba_src.write_bytes(build_compatibility_sample_ase(32, layer_opacity=255))
        run_cli(args.pixelee, ["--batch", str(idx_opaque), "--save-as", str(tmp_dir / "ref_idx_opaque.png")])
        run_cli(args.pixelee, ["--batch", str(rgba_src), "--save-as", str(tmp_dir / "ref_rgba_opaque.png")])
        ref_idx_f1 = decode_png(tmp_dir / "ref_idx_opaque1.png")
        ref_rgba_f1 = decode_png(tmp_dir / "ref_rgba_opaque1.png")
        ref_rgba_f2 = decode_png(tmp_dir / "ref_rgba_opaque2.png")

        for ext, src in (
            ("pcx", idx_opaque),
            ("flc", idx_opaque),
            ("gif", idx_opaque),
            ("webp", rgba_src),
            ("anim", rgba_src),
        ):
            saved = tmp_dir / f"codec_out.{ext}"
            reopened = tmp_dir / f"codec_reopen_{ext}.png"
            run_cli(args.pixelee, ["--batch", str(src), "--save-as", str(saved)])
            open_target = tmp_dir / f"codec_out1.{ext}" if ext == "pcx" else saved
            assert open_target.exists(), f"missing expected output {open_target}"
            run_cli(args.pixelee, ["--batch", str(open_target), "--save-as", str(reopened)])
            re_f1_path = tmp_dir / f"codec_reopen_{ext}1.png"
            re_f1 = decode_png(re_f1_path) if re_f1_path.exists() else decode_png(reopened)
            assert (re_f1["width"], re_f1["height"]) == (5, 4)
            if ext in ("pcx", "flc"):
                assert re_f1["rows"] == ref_idx_f1["rows"], f"{ext} indexed rows mismatch"
                assert re_f1["plte"][:3] == ref_idx_f1["plte"][:3], f"{ext} RGB palette mismatch"
            elif ext == "gif":
                assert re_f1["rgba"] == ref_idx_f1["rgba"], "gif frame 1 RGBA mismatch"
                re_f2 = decode_png(tmp_dir / f"codec_reopen_{ext}2.png")
                assert re_f2["rgba"] == decode_png(tmp_dir / "ref_idx_opaque2.png")["rgba"], "gif frame 2 RGBA mismatch"
            else:
                assert re_f1["rgba"] == ref_rgba_f1["rgba"], f"{ext} frame 1 RGBA mismatch"
                if ext == "webp":
                    re_f2 = decode_png(tmp_dir / f"codec_reopen_{ext}2.png")
                    assert re_f2["rgba"] == ref_rgba_f2["rgba"], "webp frame 2 RGBA mismatch"
            if ext == "pcx":
                assert (tmp_dir / f"codec_out2.{ext}").exists(), f"missing sequence frame 2 for {ext}"
            if ext == "anim":
                assert (tmp_dir / "codec_out.png").exists(), "Pixly sidecar PNG missing"

        # RGBA -> FLC & RGBA -> GIF offline quantization/animation checks
        for ext in ("flc", "gif"):
            rgba_anim = tmp_dir / f"codec_rgba_out.{ext}"
            rgba_reopen = tmp_dir / f"codec_rgba_reopen_{ext}.png"
            run_cli(args.pixelee, ["--batch", str(rgba_src), "--save-as", str(rgba_anim)])
            run_cli(args.pixelee, ["--batch", str(rgba_anim), "--save-as", str(rgba_reopen)])
            f1_png = decode_png(tmp_dir / f"codec_rgba_reopen_{ext}1.png")
            f2_png = decode_png(tmp_dir / f"codec_rgba_reopen_{ext}2.png")
            assert (f1_png["width"], f1_png["height"]) == (5, 4)
            assert (f2_png["width"], f2_png["height"]) == (5, 4)
            if ext == "gif":
                assert f1_png["rgba"] == ref_rgba_f1["rgba"]
                assert f2_png["rgba"] == ref_rgba_f2["rgba"]

        # Opaque still raster formats (BMP, QOI, TGA, JPG, ICO) & tracked icons
        opaque_still = tmp_dir / "opaque_still.ase"
        still_chunks = b"".join([
            _ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 3, 0, 0, 0, 0, 0, 255) + _ase_str("Layer 1")),
            _ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 0, 0, 0, 255, 0, 0, 4, 3) + bytes([200, 80, 40, 255] * 12)),
        ])
        still_frame = struct.pack("<IHHH2xI", len(still_chunks) + 16, 0xF1FA, 2, 100, 2) + still_chunks
        still_hdr = bytearray(128)
        struct.pack_into("<IHHHHHIH", still_hdr, 0, 128 + len(still_frame), 0xA5E0, 1, 4, 3, 32, 1, 100)
        still_hdr[34] = 1
        still_hdr[35] = 1
        opaque_still.write_bytes(bytes(still_hdr) + still_frame)
        for ext in ("bmp", "qoi", "tga", "jpg", "ico"):
            still_out = tmp_dir / f"still_out.{ext}"
            still_re = tmp_dir / f"still_re_{ext}.png"
            run_cli(args.pixelee, ["--batch", str(opaque_still), "--save-as", str(still_out)])
            run_cli(args.pixelee, ["--batch", str(still_out), "--save-as", str(still_re)])
            dec = decode_png(still_re)
            assert (dec["width"], dec["height"]) == (4, 3), f"{ext} dimension mismatch"
            if ext != "jpg":
                assert dec["rgba"] == bytes([200, 80, 40, 255] * 12), f"{ext} RGBA mismatch"

        for icon_name in ("ase.ico", "doc.ico"):
            icon_path = root / "data" / "icons" / icon_name
            icon_png = tmp_dir / f"icon_{icon_name}.png"
            run_cli(args.pixelee, ["--batch", str(icon_path), "--save-as", str(icon_png)])
            dec = decode_png(icon_png)
            assert dec["width"] > 0 and dec["height"] > 0, f"failed decoding {icon_name}"

        print("[PASS] codec-raster-pcx/flc/gif/webp/bmp/qoi/tga/jpg/ico & codec-pixly-anim offline round-trips")

        # 5. Live LibreSprite C++ comparisons when --libresprite is supplied
        if args.libresprite:
            failures = []
            with reference_case("codec-splash-live", failures):
                cpp_splash = tmp_dir / "splash_cpp.png"
                run_cli(args.libresprite, ["--batch", str(splash_ase), "--save-as", str(cpp_splash)])
                cpp_img = decode_png(cpp_splash)
                assert cpp_img["rgba"] == got_img["rgba"], "LibreSprite C++ vs Rust splash RGBA mismatch"
                assert cpp_img["rows"] == got_img["rows"], "LibreSprite C++ vs Rust splash indexed rows mismatch"
                assert cpp_img["plte"] == got_img["plte"], "LibreSprite C++ vs Rust splash PLTE mismatch"
                assert cpp_img["trns"] == got_img["trns"], "LibreSprite C++ vs Rust splash tRNS mismatch"

            for label, bpp in (("rgba", 32), ("gray", 16), ("indexed", 8)):
                with reference_case(f"codec-{label}-capture", failures):
                    cpp_rt = tmp_dir / f"cpp_rt_{label}.ase"
                    cpp_f = tmp_dir / f"cpp_frame_{label}.png"
                    run_cli(
                        args.libresprite,
                        ["--batch", str(sample_files[bpp]), "--save-as", str(cpp_rt), "--save-as", str(cpp_f)],
                    )
                with reference_case(f"codec-{label}-metadata", failures):
                    rust_rt = inspect_ase(tmp_dir / f"rt_{label}.ase")
                    cpp_rt_meta = inspect_ase(cpp_rt)
                    diffs = compare_ase_metadata(cpp_rt_meta, rust_rt)
                    assert not diffs, f"LibreSprite C++ vs Rust ASE {label} mismatch:\n" + "\n".join(diffs)
                with reference_case(f"codec-{label}-pixels", failures):
                    for n in (1, 2):
                        c_png = decode_png(tmp_dir / f"cpp_frame_{label}{n}.png")
                        r_png = decode_png(tmp_dir / f"frame_{label}{n}.png")
                        assert c_png["rgba"] == r_png["rgba"], f"{label} frame {n} RGBA mismatch"
                        if bpp == 8:
                            assert c_png["rows"] == r_png["rows"] and c_png["plte"] == r_png["plte"]

            for ext, src in (
                ("pcx", idx_opaque),
                ("flc", idx_opaque),
                ("gif", idx_opaque),
                ("anim", rgba_src),
            ):
                with reference_case(f"codec-{ext}-live", failures):
                    cpp_saved = tmp_dir / f"cpp_out.{ext}"
                    cpp_reopen = tmp_dir / f"cpp_reopen_{ext}.png"
                    run_cli(args.libresprite, ["--batch", str(src), "--save-as", str(cpp_saved)])
                    cpp_open = tmp_dir / f"cpp_out1.{ext}" if ext == "pcx" and (tmp_dir / f"cpp_out1.{ext}").exists() else cpp_saved
                    run_cli(args.libresprite, ["--batch", str(cpp_open), "--save-as", str(cpp_reopen)])
                    c_img = decode_png(tmp_dir / f"cpp_reopen_{ext}1.png") if (tmp_dir / f"cpp_reopen_{ext}1.png").exists() else decode_png(cpp_reopen)
                    r_img = decode_png(tmp_dir / f"codec_reopen_{ext}1.png") if (tmp_dir / f"codec_reopen_{ext}1.png").exists() else decode_png(tmp_dir / f"codec_reopen_{ext}.png")
                    assert c_img["rgba"] == r_img["rgba"], f"LibreSprite C++ vs Rust {ext} RGBA mismatch"

            # Cross-decode checks: LibreSprite C++ opens Rust outputs and Rust opens LibreSprite C++ outputs
            for ext in ("gif", "bmp", "tga", "qoi", "jpg", "webp"):
                with reference_case(f"codec-cross-{ext}-live", failures):
                    if ext == "gif":
                        rust_file = tmp_dir / "codec_out.gif"
                        src_for_cpp = idx_opaque
                    elif ext == "webp":
                        rust_file = tmp_dir / "still_out.webp"
                        run_cli(args.pixelee, ["--batch", str(opaque_still), "--save-as", str(rust_file)])
                        src_for_cpp = opaque_still
                    else:
                        rust_file = tmp_dir / f"still_out.{ext}"
                        src_for_cpp = opaque_still
                    cpp_decodes_rust = tmp_dir / f"cpp_dec_rust_{ext}.png"
                    run_cli(args.libresprite, ["--batch", str(rust_file), "--save-as", str(cpp_decodes_rust)])
                    cpp_file = tmp_dir / f"cpp_still.{ext}"
                    run_cli(args.libresprite, ["--batch", str(src_for_cpp), "--save-as", str(cpp_file)])
                    rust_decodes_cpp = tmp_dir / f"rust_dec_cpp_{ext}.png"
                    run_cli(args.pixelee, ["--batch", str(cpp_file), "--save-as", str(rust_decodes_cpp)])
                    if ext != "jpg":
                        c_path = tmp_dir / f"cpp_dec_rust_{ext}1.png" if ext == "gif" else cpp_decodes_rust
                        r_path = tmp_dir / f"rust_dec_cpp_{ext}1.png" if ext == "gif" else rust_decodes_cpp
                        assert decode_png(c_path)["rgba"] == decode_png(r_path)["rgba"], f"cross-decode RGBA mismatch for {ext}"

            with reference_case("codec-cross-rgba-flc-live", failures):
                rust_flc = tmp_dir / "codec_rgba_out.flc"
                cpp_flc_png = tmp_dir / "cpp_dec_rust_rgba_flc.png"
                run_cli(args.libresprite, ["--batch", str(rust_flc), "--save-as", str(cpp_flc_png)])
                c_f1 = decode_png(tmp_dir / "cpp_dec_rust_rgba_flc1.png")
                r_f1 = decode_png(tmp_dir / "codec_rgba_reopen_flc1.png")
                assert c_f1["rgba"] == r_f1["rgba"], "LibreSprite C++ vs Rust quantized RGBA->FLC frame 1 mismatch"

            with reference_case("codec-cross-ico-cpp-to-rust-live", failures):
                cpp_ico = tmp_dir / "cpp_still.ico"
                run_cli(args.libresprite, ["--batch", str(opaque_still), "--save-as", str(cpp_ico)])
                rust_ico_png = tmp_dir / "rust_dec_cpp_ico.png"
                run_cli(args.pixelee, ["--batch", str(cpp_ico), "--save-as", str(rust_ico_png)])
                assert decode_png(rust_ico_png)["rgba"] == bytes([200, 80, 40, 255] * 12)

            if failures:
                print(f"{len(failures)} live codec comparison(s) differed.")
                return 1
        else:
            print("[SKIP] live LibreSprite C++ comparison (--libresprite not provided)")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
