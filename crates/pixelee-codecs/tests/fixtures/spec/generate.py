#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-only
"""Clean-room ASE specification fixture generator.

Builds binary fixtures from the public ASE file format specification without
reading or copying any Aseprite source files or binaries.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import struct
import sys
import zlib
from pathlib import Path

ASE_MAGIC = 0xA5E0
FRAME_MAGIC = 0xF1FA

CHUNK_OLD_PALETTE_8 = 0x0004
CHUNK_OLD_PALETTE_6 = 0x0011
CHUNK_LAYER = 0x2004
CHUNK_CEL = 0x2005
CHUNK_CEL_EXTRA = 0x2006
CHUNK_COLOR_PROFILE = 0x2007
CHUNK_EXTERNAL_FILES = 0x2008
CHUNK_MASK = 0x2016
CHUNK_PATH = 0x2017
CHUNK_TAGS = 0x2018
CHUNK_PALETTE = 0x2019
CHUNK_USER_DATA = 0x2020
CHUNK_SLICE_DEPRECATED = 0x2021
CHUNK_SLICE = 0x2022
CHUNK_TILESET = 0x2023

SPEC_DIR = Path(__file__).resolve().parent


def encode_string(text: str) -> bytes:
    raw = text.encode("utf-8")
    return struct.pack("<H", len(raw)) + raw


def encode_chunk(kind: int, payload: bytes) -> bytes:
    return struct.pack("<IH", len(payload) + 6, kind) + payload


def encode_frame(chunks: list[bytes], duration: int = 100, chunk_count_override: int | None = None) -> bytes:
    body = b"".join(chunks)
    count = len(chunks) if chunk_count_override is None else chunk_count_override
    old_count = count if count < 0xFFFF else 0xFFFF
    ext_count = count
    header = struct.pack("<IHHH2sI", 16 + len(body), FRAME_MAGIC, old_count, duration, b"\x00\x00", ext_count)
    return header + body


def encode_ase(
    *,
    width: int,
    height: int,
    depth: int,
    frames: list[bytes],
    flags: int = 1,
    speed: int = 100,
    transparent: int = 0,
    num_colors: int = 4,
    pixel_ratio: tuple[int, int] = (1, 1),
    grid: tuple[int, int, int, int] = (0, 0, 16, 16),
) -> bytes:
    total = 128 + sum(len(frame) for frame in frames)
    header = bytearray(128)
    struct.pack_into(
        "<IHHHHHIH8sB3sH2B2h2H",
        header,
        0,
        total,
        ASE_MAGIC,
        len(frames),
        width,
        height,
        depth,
        flags,
        speed,
        b"\x00" * 8,
        transparent,
        b"\x00\x00\x00",
        num_colors,
        pixel_ratio[0],
        pixel_ratio[1],
        grid[0],
        grid[1],
        grid[2],
        grid[3],
    )
    return bytes(header) + b"".join(frames)


def layer_chunk(
    name: str,
    *,
    flags: int = 3,
    layer_type: int = 0,
    level: int = 0,
    blend: int = 0,
    opacity: int = 255,
    tileset_index: int | None = None,
    uuid: bytes | None = None,
) -> bytes:
    payload = bytearray(
        struct.pack(
            "<HHHHHHB3s",
            flags,
            layer_type,
            level,
            0,
            0,
            blend,
            opacity,
            b"\x00\x00\x00",
        )
    )
    payload.extend(encode_string(name))
    if layer_type == 2:
        payload.extend(struct.pack("<I", 0 if tileset_index is None else tileset_index))
    if uuid is not None:
        if len(uuid) != 16:
            raise ValueError("UUID must be 16 bytes")
        payload.extend(uuid)
    return encode_chunk(CHUNK_LAYER, bytes(payload))


def cel_chunk(
    layer_index: int,
    cel_type: int,
    *,
    x: int = 0,
    y: int = 0,
    opacity: int = 255,
    z: int = 0,
    width: int = 0,
    height: int = 0,
    pixels: bytes = b"",
    link_frame: int = 0,
    bits_per_tile: int = 32,
    tile_words: list[int] | None = None,
) -> bytes:
    payload = bytearray(struct.pack("<HhhBHh5s", layer_index, x, y, opacity, cel_type, z, b"\x00" * 5))
    if cel_type == 0:
        payload.extend(struct.pack("<HH", width, height))
        payload.extend(pixels)
    elif cel_type == 1:
        payload.extend(struct.pack("<H", link_frame))
    elif cel_type == 2:
        payload.extend(struct.pack("<HH", width, height))
        payload.extend(zlib.compress(pixels))
    elif cel_type == 3:
        raw_tiles = b"".join(struct.pack("<I", word) for word in (tile_words or []))
        payload.extend(
            struct.pack(
                "<HHHIIII10s",
                width,
                height,
                bits_per_tile,
                0x1FFFFFFF,
                0x20000000,
                0x40000000,
                0x80000000,
                b"\x00" * 10,
            )
        )
        payload.extend(zlib.compress(raw_tiles))
    else:
        raise ValueError(f"unsupported cel_type {cel_type}")
    return encode_chunk(CHUNK_CEL, bytes(payload))


def cel_extra_chunk(flags: int = 1, x: int = 0x00018000, y: int = 0x00020000, w: int = 0x00028000, h: int = 0x00030000) -> bytes:
    payload = struct.pack("<Iiiii16s", flags, x, y, w, h, b"\x00" * 16)
    return encode_chunk(CHUNK_CEL_EXTRA, payload)


def color_profile_chunk(profile_type: int, flags: int = 0, gamma: int = 0x00010000, icc: bytes = b"") -> bytes:
    payload = bytearray(struct.pack("<HHI8s", profile_type, flags, gamma, b"\x00" * 8))
    if profile_type == 2:
        payload.extend(struct.pack("<I", len(icc)))
        payload.extend(icc)
    return encode_chunk(CHUNK_COLOR_PROFILE, bytes(payload))


def external_files_chunk(entries: list[tuple[int, int, str]]) -> bytes:
    payload = bytearray(struct.pack("<I8s", len(entries), b"\x00" * 8))
    for entry_id, entry_type, filename in entries:
        payload.extend(struct.pack("<IB7s", entry_id, entry_type, b"\x00" * 7))
        payload.extend(encode_string(filename))
    return encode_chunk(CHUNK_EXTERNAL_FILES, bytes(payload))


def mask_chunk(x: int, y: int, width: int, height: int, name: str, bitmap: bytes) -> bytes:
    payload = bytearray(struct.pack("<hhHH8s", x, y, width, height, b"\x00" * 8))
    payload.extend(encode_string(name))
    payload.extend(bitmap)
    return encode_chunk(CHUNK_MASK, bytes(payload))


def path_chunk() -> bytes:
    return encode_chunk(CHUNK_PATH, b"")


def tags_chunk(tags: list[tuple[int, int, int, int, tuple[int, int, int], str]]) -> bytes:
    payload = bytearray(struct.pack("<H8s", len(tags), b"\x00" * 8))
    for frame_from, frame_to, direction, repeat, rgb, name in tags:
        payload.extend(
            struct.pack(
                "<HHBH6s3BB",
                frame_from,
                frame_to,
                direction,
                repeat,
                b"\x00" * 6,
                rgb[0],
                rgb[1],
                rgb[2],
                0,
            )
        )
        payload.extend(encode_string(name))
    return encode_chunk(CHUNK_TAGS, bytes(payload))


def palette_chunk(size: int, first: int, entries: list[tuple[int, int, int, int, str | None]]) -> bytes:
    last = first + len(entries) - 1
    payload = bytearray(struct.pack("<III8s", size, first, last, b"\x00" * 8))
    for r, g, b, a, name in entries:
        flags = 1 if name is not None else 0
        payload.extend(struct.pack("<H4B", flags, r, g, b, a))
        if name is not None:
            payload.extend(encode_string(name))
    return encode_chunk(CHUNK_PALETTE, bytes(payload))


def old_palette_chunk(kind: int, packets: list[tuple[int, list[tuple[int, int, int]]]]) -> bytes:
    payload = bytearray(struct.pack("<H", len(packets)))
    for skip, colors in packets:
        count_byte = 0 if len(colors) == 256 else len(colors)
        payload.extend(struct.pack("<BB", skip, count_byte))
        for r, g, b in colors:
            payload.extend(struct.pack("<3B", r, g, b))
    return encode_chunk(kind, bytes(payload))


def encode_property_value(prop_type: int, value: object) -> bytes:
    if prop_type == 0x0001:
        return struct.pack("<B", 1 if value else 0)
    if prop_type == 0x0002:
        return struct.pack("<b", int(value))
    if prop_type == 0x0003:
        return struct.pack("<B", int(value))
    if prop_type == 0x0004:
        return struct.pack("<h", int(value))
    if prop_type == 0x0005:
        return struct.pack("<H", int(value))
    if prop_type == 0x0006:
        return struct.pack("<i", int(value))
    if prop_type == 0x0007:
        return struct.pack("<I", int(value))
    if prop_type == 0x0008:
        return struct.pack("<q", int(value))
    if prop_type == 0x0009:
        return struct.pack("<Q", int(value))
    if prop_type == 0x000A:
        return struct.pack("<i", int(value))
    if prop_type == 0x000B:
        return struct.pack("<f", float(value))
    if prop_type == 0x000C:
        return struct.pack("<d", float(value))
    if prop_type == 0x000D:
        return encode_string(str(value))
    if prop_type == 0x000E:
        x, y = value  # type: ignore[misc]
        return struct.pack("<ii", x, y)
    if prop_type == 0x000F:
        w, h = value  # type: ignore[misc]
        return struct.pack("<ii", w, h)
    if prop_type == 0x0010:
        x, y, w, h = value  # type: ignore[misc]
        return struct.pack("<iiii", x, y, w, h)
    if prop_type == 0x0011:
        items = list(value)  # type: ignore[arg-type]
        out = bytearray(struct.pack("<IH", len(items), 0x0004))
        for item in items:
            out.extend(encode_property_value(0x0004, item))
        return bytes(out)
    if prop_type == 0x0012:
        props = list(value)  # type: ignore[arg-type]
        return encode_property_map_entries(props)
    if prop_type == 0x0013:
        raw = bytes(value)  # type: ignore[arg-type]
        if len(raw) != 16:
            raise ValueError("UUID property requires 16 bytes")
        return raw
    raise ValueError(f"unsupported property type {prop_type:#x}")


def encode_property_map_entries(props: list[tuple[str, int, object]]) -> bytes:
    body = bytearray(struct.pack("<I", len(props)))
    for key, prop_type, value in props:
        body.extend(encode_string(key))
        body.extend(struct.pack("<H", prop_type))
        body.extend(encode_property_value(prop_type, value))
    return bytes(body)


def user_data_chunk(
    *,
    text: str | None = None,
    color: tuple[int, int, int, int] | None = None,
    properties_maps: list[tuple[int, list[tuple[str, int, object]]]] | None = None,
) -> bytes:
    flags = 0
    if text is not None:
        flags |= 1
    if color is not None:
        flags |= 2
    if properties_maps is not None:
        flags |= 4
    payload = bytearray(struct.pack("<I", flags))
    if text is not None:
        payload.extend(encode_string(text))
    if color is not None:
        payload.extend(struct.pack("<4B", *color))
    if properties_maps is not None:
        maps_bytes = bytearray(struct.pack("<I", len(properties_maps)))
        for ext_key, props in properties_maps:
            maps_bytes.extend(struct.pack("<I", ext_key))
            maps_bytes.extend(encode_property_map_entries(props))
        payload.extend(struct.pack("<I", 4 + len(maps_bytes)))
        payload.extend(maps_bytes)
    return encode_chunk(CHUNK_USER_DATA, bytes(payload))


def deprecated_slice_chunk(name: str) -> bytes:
    payload = bytearray(struct.pack("<III", 1, 0, 0))
    payload.extend(encode_string(name))
    payload.extend(struct.pack("<IiiII", 0, 0, 0, 2, 2))
    return encode_chunk(CHUNK_SLICE_DEPRECATED, bytes(payload))


def slice_chunk(
    name: str,
    keys: list[tuple[int, int, int, int, int, tuple[int, int, int, int] | None, tuple[int, int] | None]],
) -> bytes:
    flags = 0
    if any(key[5] is not None for key in keys):
        flags |= 1
    if any(key[6] is not None for key in keys):
        flags |= 2
    payload = bytearray(struct.pack("<III", len(keys), flags, 0))
    payload.extend(encode_string(name))
    for frame, x, y, w, h, nine_patch, pivot in keys:
        payload.extend(struct.pack("<IiiII", frame, x, y, w, h))
        if flags & 1:
            cx, cy, cw, ch = nine_patch or (0, 0, 0, 0)
            payload.extend(struct.pack("<iiII", cx, cy, cw, ch))
        if flags & 2:
            px, py = pivot or (0, 0)
            payload.extend(struct.pack("<ii", px, py))
    return encode_chunk(CHUNK_SLICE, bytes(payload))


def tileset_chunk(
    tileset_id: int,
    name: str,
    *,
    flags: int = 2 | 4,
    num_tiles: int = 2,
    tile_w: int = 2,
    tile_h: int = 2,
    base_index: int = 1,
    external_ref: tuple[int, int] | None = None,
    tile_pixels: bytes | None = None,
) -> bytes:
    payload = bytearray(
        struct.pack("<IIIHHh14s", tileset_id, flags, num_tiles, tile_w, tile_h, base_index, b"\x00" * 14)
    )
    payload.extend(encode_string(name))
    if flags & 1:
        ext_file_id, ext_tileset_id = external_ref or (1, 0)
        payload.extend(struct.pack("<II", ext_file_id, ext_tileset_id))
    if flags & 2:
        compressed = zlib.compress(tile_pixels or b"\x00" * (num_tiles * tile_w * tile_h * 4))
        payload.extend(struct.pack("<I", len(compressed)))
        payload.extend(compressed)
    return encode_chunk(CHUNK_TILESET, bytes(payload))


def rgba_2x2(seed: int = 0) -> bytes:
    return bytes([
        (200 + seed) & 0xFF, 40, 20, 255,
        0, (180 + seed) & 0xFF, 90, 255,
        20, 60, (220 + seed) & 0xFF, 255,
        255, 255, 255, 128,
    ])


def build_valid_fixtures() -> list[tuple[dict[str, object], bytes]]:
    fixtures: list[tuple[dict[str, object], bytes]] = []

    def add(
        filename: str,
        description: str,
        *,
        header_flags: list[int],
        layer_types: list[int],
        cel_types: list[int],
        chunks: list[str],
        round_trip_mode: str,
        data: bytes,
    ) -> None:
        fixtures.append(
            (
                {
                    "file": f"valid/{filename}",
                    "description": description,
                    "header_flags": header_flags,
                    "layer_types": layer_types,
                    "cel_types": cel_types,
                    "chunks": chunks,
                    "round_trip_mode": round_trip_mode,
                    "sha256": hashlib.sha256(data).hexdigest(),
                },
                data,
            )
        )

    # 1. Header flag 1 (valid layer opacity)
    add(
        "header-flag-1-layer-opacity.aseprite",
        "Header flag 1 (layer opacity valid), 32bpp RGBA, image layer type 0, compressed cel type 2.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Base", flags=3, layer_type=0, opacity=180),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(1), opacity=200),
                ])
            ],
        ),
    )

    # 2. Header flag 2 (group layer blend/opacity valid)
    add(
        "header-flag-2-group-opacity-blend.aseprite",
        "Header flag 2 (group blend and opacity valid) combined with flag 1 on a group layer (type 1) and child layer (type 0).",
        header_flags=[1, 2],
        layer_types=[0, 1],
        cel_types=[2],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="preserve_header_flag_only",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=3,
            frames=[
                encode_frame([
                    layer_chunk("Group", flags=3, layer_type=1, level=0, blend=1, opacity=150),
                    layer_chunk("Child", flags=3, layer_type=0, level=1, blend=0, opacity=220),
                    cel_chunk(1, 2, width=2, height=2, pixels=rgba_2x2(2)),
                ])
            ],
        ),
    )

    # 3. Header flag 4 (layers have UUID)
    sample_uuid = bytes(range(16))
    add(
        "header-flag-4-layer-uuid.aseprite",
        "Header flag 4 (layers have 16-byte UUID) appended to layer chunk 0x2004.",
        header_flags=[1, 4],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="preserve_header_flag_only",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=5,
            frames=[
                encode_frame([
                    layer_chunk("WithUUID", flags=3, layer_type=0, uuid=sample_uuid),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(3)),
                ])
            ],
        ),
    )

    # 4. Layer type 0 flags (1,2,4,8,16,32,64) and classic blend modes (0..15)
    add(
        "layer-type-0-flags-and-blends.aseprite",
        "Layer type 0 exercising layer flags 1..64 (visible, editable, lock movement, background, prefer linked, collapsed, reference) and classic blend modes.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Background", flags=1 | 2 | 8, layer_type=0, blend=0, opacity=255),
                    layer_chunk("LockedPrefLink", flags=1 | 4 | 16, layer_type=0, blend=2, opacity=210),
                    layer_chunk("CollapsedRef", flags=1 | 32 | 64, layer_type=0, blend=14, opacity=128),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(4)),
                    cel_chunk(1, 2, width=2, height=2, pixels=rgba_2x2(5)),
                ])
            ],
        ),
    )

    # 5. Layer type 1 nested groups
    add(
        "layer-type-1-nested-groups.aseprite",
        "Nested layer groups (layer type 1) at levels 0..2 including collapsed group flag 32 and child image layers (type 0).",
        header_flags=[1],
        layer_types=[0, 1],
        cel_types=[2],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("RootGroup", flags=3, layer_type=1, level=0),
                    layer_chunk("InnerCollapsed", flags=3 | 32, layer_type=1, level=1),
                    layer_chunk("Leaf", flags=3, layer_type=0, level=2),
                    cel_chunk(2, 2, width=2, height=2, pixels=rgba_2x2(6)),
                ])
            ],
        ),
    )

    # 6. Layer type 2 tilemap layer
    add(
        "layer-type-2-tilemap.aseprite",
        "Tilemap layer (0x2004 type 2) referencing a tileset chunk (0x2023); rejected as unsupported on open until tilemap model lands.",
        header_flags=[1],
        layer_types=[2],
        cel_types=[],
        chunks=["0x2004", "0x2023"],
        round_trip_mode="unsupported_on_open",
        data=encode_ase(
            width=4,
            height=4,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    tileset_chunk(0, "Tiles", num_tiles=2, tile_w=2, tile_h=2),
                    layer_chunk("TileLayer", flags=3, layer_type=2, tileset_index=0),
                ])
            ],
        ),
    )

    # 7. Cel type 0 raw pixels & z-index
    add(
        "cel-type-0-raw-and-zindex.aseprite",
        "Cel type 0 (raw uncompressed pixels) with non-zero offsets and positive/negative z-index values.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[0],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=4,
            height=4,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Bottom", flags=3),
                    layer_chunk("Top", flags=3),
                    cel_chunk(0, 0, x=1, y=0, z=2, opacity=255, width=2, height=2, pixels=rgba_2x2(7)),
                    cel_chunk(1, 0, x=0, y=1, z=-3, opacity=180, width=2, height=2, pixels=rgba_2x2(8)),
                ])
            ],
        ),
    )

    # 8. Cel type 1 linked cel
    add(
        "cel-type-1-linked.aseprite",
        "Cel type 1 (linked cel) on frame 1 pointing to compressed cel on frame 0.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[1, 2],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([layer_chunk("Main", flags=3), cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(9))], duration=90),
                encode_frame([cel_chunk(0, 1, link_frame=0, x=1, y=1, opacity=200)], duration=120),
            ],
        ),
    )

    # 9. Cel type 2 compressed 8bpp indexed
    add(
        "cel-type-2-compressed-8bpp.aseprite",
        "Cel type 2 (zlib compressed) in 8bpp Indexed mode with modern 0x2019 palette.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2019"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=8,
            flags=1,
            num_colors=4,
            frames=[
                encode_frame([
                    layer_chunk("Indexed", flags=3),
                    palette_chunk(
                        4,
                        0,
                        [
                            (0, 0, 0, 0, "Transparent"),
                            (220, 50, 40, 255, "Red"),
                            (40, 190, 80, 255, "Green"),
                            (40, 80, 220, 255, "Blue"),
                        ],
                    ),
                    cel_chunk(0, 2, width=2, height=2, pixels=bytes([0, 1, 2, 3])),
                ])
            ],
        ),
    )

    # 10. Cel type 2 compressed 16bpp grayscale
    add(
        "cel-type-2-compressed-16bpp.aseprite",
        "Cel type 2 (zlib compressed) in 16bpp Grayscale mode.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=16,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Gray", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=bytes([0, 0, 128, 255, 255, 255, 64, 180])),
                ])
            ],
        ),
    )

    # 11. Cel type 3 compressed tilemap
    add(
        "cel-type-3-compressed-tilemap.aseprite",
        "Cel type 3 (compressed tilemap) on tilemap layer with 0x2023 tileset; rejected as unsupported on open until tilemap support lands.",
        header_flags=[1],
        layer_types=[2],
        cel_types=[3],
        chunks=["0x2004", "0x2005", "0x2023"],
        round_trip_mode="unsupported_on_open",
        data=encode_ase(
            width=4,
            height=4,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    tileset_chunk(0, "Ground", num_tiles=2, tile_w=2, tile_h=2),
                    layer_chunk("Tiles", flags=3, layer_type=2, tileset_index=0),
                    cel_chunk(0, 3, width=2, height=2, tile_words=[1, 0x20000001, 0x40000001, 0x80000001]),
                ])
            ],
        ),
    )

    # 12. Legacy palette 0x0004 (8-bit RGB)
    add(
        "chunk-0004-old-palette-8bit.aseprite",
        "Legacy 0x0004 palette chunk (8-bit RGB packets) in 8bpp indexed sprite.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x0004", "0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=8,
            flags=1,
            num_colors=4,
            frames=[
                encode_frame([
                    old_palette_chunk(CHUNK_OLD_PALETTE_8, [(0, [(0, 0, 0), (255, 0, 0)]), (1, [(0, 255, 0)])]),
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=bytes([0, 1, 2, 3])),
                ])
            ],
        ),
    )

    # 13. Legacy palette 0x0011 (6-bit RGB)
    add(
        "chunk-0011-old-palette-6bit.aseprite",
        "Legacy 0x0011 palette chunk (6-bit VGA 0..63 RGB values) in 8bpp indexed sprite.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x0011", "0x2004", "0x2005"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=8,
            flags=1,
            num_colors=3,
            frames=[
                encode_frame([
                    old_palette_chunk(CHUNK_OLD_PALETTE_6, [(0, [(0, 0, 0), (63, 0, 0), (0, 63, 31)])]),
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=bytes([0, 1, 2, 1])),
                ])
            ],
        ),
    )

    # 14. Chunk 0x2006 Cel Extra
    add(
        "chunk-2006-cel-extra.aseprite",
        "Chunk 0x2006 (Cel Extra precise bounds) immediately following 0x2005 cel.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2006"],
        round_trip_mode="preserve_unhandled_on_edit",
        data=encode_ase(
            width=4,
            height=4,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Precise", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(10)),
                    cel_extra_chunk(),
                ])
            ],
        ),
    )

    # 15. Chunk 0x2007 Color Profile (sRGB + fixed gamma)
    add(
        "chunk-2007-color-profile-srgb.aseprite",
        "Chunk 0x2007 (Color Profile) type 1 (sRGB) with flag 1 (fixed gamma 2.2).",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2007"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    color_profile_chunk(1, flags=1, gamma=0x00023333),
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(11)),
                ])
            ],
        ),
    )

    # 16. Chunk 0x2007 Color Profile (embedded ICC)
    synthetic_icc = b"\x00\x00\x00\x20TESTacsp" + b"\x00" * 20
    add(
        "chunk-2007-color-profile-icc.aseprite",
        "Chunk 0x2007 (Color Profile) type 2 with synthetic embedded ICC payload.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2007"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    color_profile_chunk(2, flags=0, icc=synthetic_icc),
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(12)),
                ])
            ],
        ),
    )

    # 17. Chunk 0x2008 External Files
    add(
        "chunk-2008-external-files.aseprite",
        "Chunk 0x2008 (External Files) covering entry types 0 (palette), 1 (tileset), 2 (layer extension), and 3 (tile extension).",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2008"],
        round_trip_mode="preserve_unhandled_on_edit",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    external_files_chunk([
                        (1, 0, "shared.gpl"),
                        (2, 1, "tileset.aseprite"),
                        (3, 2, "ext.layer"),
                        (4, 3, "ext.tile"),
                    ]),
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(13)),
                ])
            ],
        ),
    )

    # 18. Chunk 0x2016 Mask (deprecated)
    add(
        "chunk-2016-mask-deprecated.aseprite",
        "Chunk 0x2016 (Deprecated Mask chunk) with 2x2 1bpp bitmap.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2016"],
        round_trip_mode="preserve_unhandled_on_edit",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(14)),
                    mask_chunk(0, 0, 2, 2, "Selection", b"\xC0\xC0"),
                ])
            ],
        ),
    )

    # 19. Chunk 0x2017 Path (never used)
    add(
        "chunk-2017-path-unused.aseprite",
        "Chunk 0x2017 (Path chunk, reserved/unused in specification) ensuring full 0x2004..=0x2023 chunk coverage.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2017"],
        round_trip_mode="preserve_unhandled_on_edit",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(15)),
                    path_chunk(),
                ])
            ],
        ),
    )

    # 20. Chunk 0x2018 Tags (all 4 directions + repeat + per-tag user data)
    add(
        "chunk-2018-tags-all-directions.aseprite",
        "Chunk 0x2018 (Tags) covering Forward (0), Reverse (1), PingPong (2), PingPongReverse (3), repeat counts, and per-tag 0x2020 user data.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2018", "0x2020"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Anim", flags=3),
                    tags_chunk([
                        (0, 1, 0, 0, (200, 40, 40), "Fwd"),
                        (1, 2, 1, 2, (40, 200, 40), "Rev"),
                        (0, 3, 2, 1, (40, 40, 200), "Ping"),
                        (2, 3, 3, 4, (200, 200, 40), "PingRev"),
                    ]),
                    user_data_chunk(text="First tag note"),
                    user_data_chunk(text=None, color=None),
                    user_data_chunk(text="Third tag note"),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(16)),
                ]),
                encode_frame([cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(17))]),
                encode_frame([cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(18))]),
                encode_frame([cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(19))]),
            ],
        ),
    )

    # 21. Chunk 0x2019 Palette (named entries + partial range update in frame 1)
    add(
        "chunk-2019-palette-named-partial.aseprite",
        "Chunk 0x2019 (Palette) with entry names (flag 1) in frame 0 and partial from..to update in frame 1.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2019"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=8,
            flags=1,
            num_colors=4,
            frames=[
                encode_frame([
                    layer_chunk("Idx", flags=3),
                    palette_chunk(
                        4,
                        0,
                        [
                            (0, 0, 0, 0, "Bg"),
                            (255, 0, 0, 255, "Red"),
                            (0, 255, 0, 255, "Green"),
                            (0, 0, 255, 255, "Blue"),
                        ],
                    ),
                    cel_chunk(0, 2, width=2, height=2, pixels=bytes([0, 1, 2, 3])),
                ]),
                encode_frame([
                    palette_chunk(4, 2, [(255, 255, 0, 255, "Yellow"), (255, 0, 255, 255, None)]),
                    cel_chunk(0, 2, width=2, height=2, pixels=bytes([0, 2, 3, 1])),
                ]),
            ],
        ),
    )

    # 22. Chunk 0x2020 User Data (flags 1, 2, 3 on sprite, layer, cel, tag)
    add(
        "chunk-2020-user-data-text-color.aseprite",
        "Chunk 0x2020 (User Data) with flag 1 (text), flag 2 (RGBA color), and flag 3 (both) attached to sprite, layer, cel, and tag.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2018", "0x2020"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    user_data_chunk(text="Sprite meta", color=(10, 20, 30, 255)),
                    layer_chunk("Layer0", flags=3),
                    user_data_chunk(text="Layer meta"),
                    tags_chunk([(0, 0, 0, 0, (100, 110, 120), "Loop")]),
                    user_data_chunk(color=(200, 100, 50, 255)),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(20)),
                    user_data_chunk(text="Cel meta", color=(255, 255, 255, 128)),
                ])
            ],
        ),
    )

    # 23. Chunk 0x2020 User Data with properties (flag 4)
    add(
        "chunk-2020-user-data-properties.aseprite",
        "Chunk 0x2020 (User Data) with flag 4 (typed property maps) alongside text/color flags.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2020"],
        round_trip_mode="editable",
        data=encode_ase(
            width=2,
            height=2,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("PropsLayer", flags=3),
                    user_data_chunk(
                        text="Has properties",
                        color=(12, 34, 56, 255),
                        properties_maps=[
                            (
                                0,
                                [
                                    ("solid", 0x0001, True),
                                    ("damage", 0x0004, 42),
                                    ("weight", 0x000B, 1.5),
                                    ("label", 0x000D, "hero"),
                                    ("anchor", 0x000E, (1, 2)),
                                    ("hitbox", 0x0010, (0, 0, 2, 2)),
                                    ("scores", 0x0011, [10, 20]),
                                ],
                            ),
                            (1, [("nested", 0x0012, [("inner", 0x0004, 7)])]),
                        ],
                    ),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(21)),
                ])
            ],
        ),
    )

    # 24. Chunk 0x2021 Slice (deprecated)
    add(
        "chunk-2021-slice-deprecated.aseprite",
        "Chunk 0x2021 (Deprecated Slice chunk) handled as unsupported on edited save without silent drop.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2021"],
        round_trip_mode="preserve_unhandled_on_edit",
        data=encode_ase(
            width=4,
            height=4,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Layer0", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(22)),
                    deprecated_slice_chunk("OldSlice"),
                ])
            ],
        ),
    )

    # 25. Chunk 0x2022 Slice (9-patch + pivot)
    add(
        "chunk-2022-slices.aseprite",
        "Chunk 0x2022 (Slice) with 9-patch center (flag 1) and pivot (flag 2) across two keyframes.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2022"],
        round_trip_mode="preserve_unhandled_on_edit",
        data=encode_ase(
            width=8,
            height=8,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    layer_chunk("Button", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(23)),
                    slice_chunk(
                        "NinePatchBtn",
                        [
                            (0, 0, 0, 8, 8, (2, 2, 4, 4), (4, 4)),
                            (1, 1, 1, 6, 6, (1, 1, 4, 4), (3, 3)),
                        ],
                    ),
                ]),
                encode_frame([cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(24))]),
            ],
        ),
    )

    # 26. Chunk 0x2023 Tileset (embedded + external flags)
    add(
        "chunk-2023-tileset.aseprite",
        "Chunk 0x2023 (Tileset) with embedded compressed tile graphics (flags 2|4) alongside standard image layer.",
        header_flags=[1],
        layer_types=[0],
        cel_types=[2],
        chunks=["0x2004", "0x2005", "0x2023"],
        round_trip_mode="preserve_unhandled_on_edit",
        data=encode_ase(
            width=4,
            height=4,
            depth=32,
            flags=1,
            frames=[
                encode_frame([
                    tileset_chunk(
                        0,
                        "WorldTiles",
                        flags=2 | 4,
                        num_tiles=2,
                        tile_w=2,
                        tile_h=2,
                        tile_pixels=b"\x00" * 16 + rgba_2x2(25),
                    ),
                    layer_chunk("Preview", flags=3),
                    cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2(26)),
                ])
            ],
        ),
    )

    return fixtures


def build_malformed_fixtures() -> list[tuple[dict[str, object], bytes]]:
    base = encode_ase(
        width=2,
        height=2,
        depth=8,
        flags=1,
        num_colors=2,
        frames=[
            encode_frame([
                layer_chunk("Layer0", flags=3),
                palette_chunk(2, 0, [(0, 0, 0, 0, None), (255, 255, 255, 255, None)]),
                cel_chunk(0, 2, width=2, height=2, pixels=bytes([0, 1, 1, 0])),
            ])
        ],
    )

    fixtures: list[tuple[dict[str, object], bytes]] = []

    def add(filename: str, description: str, category: str, data: bytes) -> None:
        fixtures.append(
            (
                {
                    "file": f"malformed/{filename}",
                    "description": description,
                    "category": category,
                    "sha256": hashlib.sha256(data).hexdigest(),
                },
                data,
            )
        )

    # Truncated header
    add("truncated-header.aseprite", "Truncated 64-byte header (< 128 bytes).", "truncated_header", base[:64])

    # Truncated chunk (frame claims full size, file ends mid-chunk)
    trunc_chunk = bytearray(base[:-5])
    struct.pack_into("<I", trunc_chunk, 0, len(trunc_chunk))
    add("truncated-chunk.aseprite", "Truncated inside compressed cel chunk payload.", "truncated_chunk", bytes(trunc_chunk))

    # Chunk size < 6
    small_chunk = bytearray(base)
    struct.pack_into("<I", small_chunk, 144, 5)
    add("chunk-size-underflow.aseprite", "Chunk size 5 (< 6-byte chunk header).", "invalid_chunk_size", bytes(small_chunk))

    # Chunk size beyond frame/file
    huge_chunk = bytearray(base)
    struct.pack_into("<I", huge_chunk, 144, 0x00100000)
    add("chunk-size-beyond-file.aseprite", "Chunk size extends past frame and file end.", "size_beyond_file", bytes(huge_chunk))

    # Frame size beyond file
    huge_frame = bytearray(base)
    struct.pack_into("<I", huge_frame, 128, 0x00010000)
    add("frame-size-beyond-file.aseprite", "Frame size extends past EOF.", "size_beyond_file", bytes(huge_frame))

    # Out-of-range cel layer index
    bad_cel_layer = encode_ase(
        width=2,
        height=2,
        depth=32,
        flags=1,
        frames=[encode_frame([layer_chunk("Only0", flags=3), cel_chunk(5, 2, width=2, height=2, pixels=rgba_2x2())])],
    )
    add("out-of-range-cel-layer.aseprite", "Cel references layer index 5 when only 1 layer exists.", "out_of_range_index", bad_cel_layer)

    # Out-of-range tag frame index
    bad_tag_frame = encode_ase(
        width=2,
        height=2,
        depth=32,
        flags=1,
        frames=[encode_frame([layer_chunk("L", flags=3), tags_chunk([(0, 4, 0, 0, (1, 2, 3), "BadTag")])])],
    )
    add("out-of-range-tag-frame.aseprite", "Tag frame_to=4 in a 1-frame sprite.", "out_of_range_index", bad_tag_frame)

    # Out-of-range palette range (to >= size)
    bad_pal_payload = struct.pack("<III8sH4B", 2, 0, 5, b"\x00" * 8, 0, 0, 0, 0, 255)
    bad_pal = encode_ase(
        width=2,
        height=2,
        depth=8,
        flags=1,
        num_colors=2,
        frames=[encode_frame([layer_chunk("L", flags=3), encode_chunk(CHUNK_PALETTE, bad_pal_payload)])],
    )
    add("out-of-range-palette-index.aseprite", "Palette chunk last_index=5 exceeds palette size=2.", "out_of_range_index", bad_pal)

    # Corrupt zlib stream in compressed cel
    bad_zlib_payload = bytearray(struct.pack("<HhhBHh5sHH", 0, 0, 0, 255, 2, 0, b"\x00" * 5, 2, 2))
    bad_zlib_payload.extend(b"\x78\x9c\xff\xff\xff\xff")
    bad_zlib = encode_ase(
        width=2,
        height=2,
        depth=32,
        flags=1,
        frames=[encode_frame([layer_chunk("L", flags=3), encode_chunk(CHUNK_CEL, bytes(bad_zlib_payload))])],
    )
    add("corrupt-zlib-cel.aseprite", "Compressed cel (type 2) containing corrupt zlib stream.", "corrupt_stream", bad_zlib)

    # Invalid UTF-8 layer name
    bad_utf8_layer = bytearray(struct.pack("<HHHHHHB3s", 3, 0, 0, 0, 0, 0, 255, b"\x00\x00\x00"))
    bad_utf8_layer.extend(struct.pack("<H2s", 2, b"\xff\xfe"))
    bad_utf8 = encode_ase(
        width=2,
        height=2,
        depth=32,
        flags=1,
        frames=[encode_frame([encode_chunk(CHUNK_LAYER, bytes(bad_utf8_layer))])],
    )
    add("invalid-utf8-layer-name.aseprite", "Layer chunk with non-UTF-8 name bytes.", "invalid_utf8", bad_utf8)

    # Unknown layer type 99
    bad_layer_type = encode_ase(
        width=2,
        height=2,
        depth=32,
        flags=1,
        frames=[encode_frame([layer_chunk("UnknownType", flags=3, layer_type=99)])],
    )
    add("unknown-layer-type.aseprite", "Layer chunk with unknown layer_type=99.", "unknown_subtype", bad_layer_type)

    # Unknown cel type 99
    bad_cel_type_payload = struct.pack("<HhhBHh5s", 0, 0, 0, 255, 99, 0, b"\x00" * 5)
    bad_cel_type = encode_ase(
        width=2,
        height=2,
        depth=32,
        flags=1,
        frames=[encode_frame([layer_chunk("L", flags=3), encode_chunk(CHUNK_CEL, bad_cel_type_payload)])],
    )
    add("unknown-cel-type.aseprite", "Cel chunk with unknown cel_type=99.", "unknown_subtype", bad_cel_type)

    # Unknown chunk type 0x7FFF (preserved on unchanged save, rejected on edited save)
    unknown_chunk_file = encode_ase(
        width=2,
        height=2,
        depth=32,
        flags=1,
        frames=[
            encode_frame([
                layer_chunk("L", flags=3),
                cel_chunk(0, 2, width=2, height=2, pixels=rgba_2x2()),
                encode_chunk(0x7FFF, b"\xde\xad\xbe\xef"),
            ])
        ],
    )
    add(
        "unknown-chunk-0x7fff.aseprite",
        "Unknown chunk type 0x7FFF; preserved on unchanged save and rejected with Error::Unsupported on edited save.",
        "unknown_chunk_type",
        unknown_chunk_file,
    )

    return fixtures


def generate_all() -> dict[Path, bytes]:
    valid = build_valid_fixtures()
    malformed = build_malformed_fixtures()
    files: dict[Path, bytes] = {}
    valid_meta: list[dict[str, object]] = []
    malformed_meta: list[dict[str, object]] = []

    for meta, data in valid:
        valid_meta.append(meta)
        files[SPEC_DIR / str(meta["file"])] = data
    for meta, data in malformed:
        malformed_meta.append(meta)
        files[SPEC_DIR / str(meta["file"])] = data

    manifest = {
        "schema_version": 1,
        "spec_reference": "https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md",
        "required_coverage": {
            "header_flags": [1, 2, 4],
            "layer_types": [0, 1, 2],
            "cel_types": [0, 1, 2, 3],
            "chunks": [
                "0x0004",
                "0x0011",
                "0x2004",
                "0x2005",
                "0x2006",
                "0x2007",
                "0x2008",
                "0x2016",
                "0x2017",
                "0x2018",
                "0x2019",
                "0x2020",
                "0x2021",
                "0x2022",
                "0x2023",
            ],
        },
        "valid": valid_meta,
        "malformed": malformed_meta,
    }
    files[SPEC_DIR / "manifest.json"] = (json.dumps(manifest, indent=2) + "\n").encode("utf-8")
    return files


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true", help="Verify committed fixtures match generator output")
    args = parser.parse_args()

    expected = generate_all()
    if args.check:
        mismatches: list[str] = []
        for path, data in sorted(expected.items()):
            if not path.exists():
                mismatches.append(f"missing: {path.relative_to(SPEC_DIR)}")
            elif path.read_bytes() != data:
                mismatches.append(f"stale: {path.relative_to(SPEC_DIR)}")
        for sub in ("valid", "malformed"):
            folder = SPEC_DIR / sub
            if folder.exists():
                for actual in sorted(folder.iterdir()):
                    if actual.is_file() and actual not in expected:
                        mismatches.append(f"unexpected: {actual.relative_to(SPEC_DIR)}")
        if mismatches:
            for msg in mismatches:
                print(msg, file=sys.stderr)
            return 1
        print(f"OK: {len(expected)} spec files verified")
        return 0

    for path, data in expected.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    print(f"Wrote {len(expected)} spec files under {SPEC_DIR}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
