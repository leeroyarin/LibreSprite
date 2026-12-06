#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-only
"""Verify studio batch/sheet reference fixtures offline and optionally against LibreSprite C++."""

import argparse
from contextlib import nullcontext
import importlib.util
import json
import struct
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

_THIS_DIR = Path(__file__).resolve().parent
if str(_THIS_DIR) not in sys.path:
    sys.path.insert(0, str(_THIS_DIR))

from normalize_export_json import compare_export_json, normalize_export_json


def load_codec_helpers(repo_root: Path):
    codec_verify = (
        repo_root / "crates" / "pixelee-codecs" / "tests" / "fixtures" / "reference" / "verify_reference.py"
    )
    spec = importlib.util.spec_from_file_location("codecs_verify_ref", codec_verify)
    mod = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(mod)
    return mod


def _ase_str(text: str) -> bytes:
    raw = text.encode("utf-8")
    return struct.pack("<H", len(raw)) + raw


def _ase_chunk(kind: int, body: bytes) -> bytes:
    return struct.pack("<IH", len(body) + 6, kind) + body


def _make_frame(dur: int, chunks: list[bytes]) -> bytes:
    blob = b"".join(chunks)
    return struct.pack("<IHHH2xI", len(blob) + 16, 0xF1FA, len(chunks), dur, len(chunks)) + blob


def build_batch_fixture_ase() -> bytes:
    """Synthesize batch::fixture (8x6 RGBA, 2 frames, linked cel, Idle tag)."""
    pixels = bytes([220, 60, 20, 255, 240, 80, 90, 255])
    l0 = _ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 1, 0, 0, 0, 0, 0, 255) + _ase_str("Layer 1"))
    tbody = bytearray(struct.pack("<H8x", 1))
    tbody.extend(struct.pack("<HHBH6x", 0, 1, 2, 0))
    tbody.extend(struct.pack("<3B1x", 0, 0, 0))
    tbody.extend(_ase_str("Idle"))
    tag = _ase_chunk(0x2018, bytes(tbody))
    c0 = _ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 0, 2, 3, 255, 2, 0, 2, 1) + zlib.compress(pixels))
    c1 = _ase_chunk(0x2005, struct.pack("<HhhBHh5xH", 0, 2, 3, 255, 1, 0, 0))
    frames_blob = _make_frame(80, [l0, tag, c0]) + _make_frame(125, [c1])
    total = 128 + len(frames_blob)
    header = bytearray(128)
    struct.pack_into("<IHHHHHIH", header, 0, total, 0xA5E0, 2, 8, 6, 32, 1, 80)
    header[34] = 1
    header[35] = 1
    return bytes(header) + frames_blob


def build_multilayer_fixture_ase(extra_empty_frames: int = 0) -> bytes:
    """Synthesize a 6x4 RGBA 2-layer (one hidden) 3-frame (frame 2 empty) ASE for layout/filter tests."""
    l0 = _ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 1, 0, 0, 0, 0, 0, 255) + _ase_str("Base"))
    l1 = _ase_chunk(0x2004, struct.pack("<HHHHHHB3x", 0, 0, 0, 0, 0, 0, 200) + _ase_str("Hidden"))
    c0_f0 = _ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 0, 1, 1, 255, 2, 0, 2, 2) + zlib.compress(bytes([10, 200, 30, 255] * 4)))
    c0_f1 = _ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 0, 2, 1, 255, 2, 0, 2, 2) + zlib.compress(bytes([30, 40, 220, 255] * 4)))
    c1_f0 = _ase_chunk(0x2005, struct.pack("<HhhBHh5xHH", 1, 0, 0, 255, 2, 0, 1, 1) + zlib.compress(bytes([250, 250, 10, 255])))
    frames_blob = (
        _make_frame(100, [l0, l1, c0_f0, c1_f0])
        + _make_frame(120, [c0_f1])
        + _make_frame(140, [])
    )
    frames_blob += _make_frame(100, []) * extra_empty_frames
    total = 128 + len(frames_blob)
    header = bytearray(128)
    struct.pack_into("<IHHHHHIH", header, 0, total, 0xA5E0, 3 + extra_empty_frames, 6, 4, 32, 1, 100)
    header[34] = 1
    header[35] = 1
    return bytes(header) + frames_blob


def run_cli(exe: str, args: list[str], cwd: Path | None = None, check: bool = True) -> subprocess.CompletedProcess:
    proc = subprocess.run([exe, *args], cwd=cwd, capture_output=True, text=True)
    if check and proc.returncode != 0:
        raise RuntimeError(f"command failed ({proc.returncode}): {exe} {' '.join(args)}\n{proc.stderr}")
    return proc


def rgba_pixel(decoded: dict, x: int, y: int) -> tuple[int, int, int, int]:
    idx = (y * decoded["width"] + x) * 4
    return tuple(decoded["rgba"][idx : idx + 4])


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pixelee", required=True, help="Path to pixelee-studio binary")
    parser.add_argument("--libresprite", help="Optional path to LibreSprite C++ binary")
    parser.add_argument("--repo-root", default=".", help="Repository root")
    parser.add_argument("--output-dir", type=Path, help="Create this directory and retain comparison artifacts")
    args = parser.parse_args()

    root = Path(args.repo_root).resolve()
    codecs = load_codec_helpers(root)
    decode_png = codecs.decode_png
    inspect_ase = codecs.inspect_ase
    compare_ase_metadata = codecs.compare_ase_metadata
    reference_case = codecs.reference_case

    matrix_path = _THIS_DIR / "matrix.json"
    matrix = json.loads(matrix_path.read_text(encoding="utf-8"))
    print(f"Loaded {len(matrix['cases'])} studio fixture cases from {matrix_path.name}")

    if args.output_dir:
        args.output_dir.mkdir(parents=True, exist_ok=False)
        output = nullcontext(args.output_dir.resolve())
    else:
        output = tempfile.TemporaryDirectory(prefix="pixelee-studio-ref-")
    with output as tmp:
        tmp_dir = Path(tmp)
        source_ase = tmp_dir / "source.ase"
        source_ase.write_bytes(build_batch_fixture_ase())
        multi_ase = tmp_dir / "multi.ase"
        multi_ase.write_bytes(build_multilayer_fixture_ase())

        # 1. batch-order-scale
        d_order = tmp_dir / "order"
        d_order.mkdir()
        run_cli(
            args.pixelee,
            [
                "--batch",
                str(source_ase),
                "--save-as",
                str(d_order / "before.ase"),
                "--scale",
                "2",
                "--save-as",
                str(d_order / "after.ase"),
            ],
        )
        before_meta = inspect_ase(d_order / "before.ase")
        after_meta = inspect_ase(d_order / "after.ase")
        assert (before_meta["width"], before_meta["height"]) == (8, 6)
        assert (after_meta["width"], after_meta["height"]) == (16, 12)
        print("[PASS] batch-order-scale (offline Rust)")

        # 2. sheet-tagged-rgba-linked-trim-pad
        d_tagged = tmp_dir / "tagged"
        d_tagged.mkdir()
        tagged_png = d_tagged / "sheet.png"
        tagged_json = d_tagged / "sheet.json"
        tagged_proc = run_cli(
            args.pixelee,
            [
                "--batch",
                "--layer",
                "Layer 1",
                "--frame-tag",
                "Idle",
                "--list-tags",
                str(source_ase),
                "--trim",
                "--border-padding",
                "1",
                "--inner-padding",
                "1",
                "--format",
                "json-array",
                "--sheet",
                str(tagged_png),
                "--data",
                str(tagged_json),
            ],
        )
        assert "Idle" in tagged_proc.stdout.splitlines()
        tagged_doc = normalize_export_json(json.loads(tagged_json.read_text(encoding="utf-8")))
        assert isinstance(tagged_doc["frames"], list) and len(tagged_doc["frames"]) == 2
        assert tagged_doc["frames"][0]["frame"] == tagged_doc["frames"][1]["frame"]
        assert tagged_doc["frames"][1]["duration"] == 125
        assert tagged_doc["frames"][0]["spriteSourceSize"] == {"x": 2, "y": 3, "w": 2, "h": 1}
        assert tagged_doc["meta"]["frameTags"][0]["name"] == "Idle"
        tagged_img = decode_png(tagged_png)
        assert rgba_pixel(tagged_img, 2, 2) == (220, 60, 20, 255)
        print("[PASS] sheet-tagged-rgba-linked-trim-pad (offline Rust)")

        # 3. sheet-indexed-shared-palette (splash.ase)
        splash = root / "data" / "splash.ase"
        tracked_png = root / "data" / "splash.png"
        sheet_png = tmp_dir / "splash_sheet.png"
        sheet_json = tmp_dir / "splash_sheet.json"
        run_cli(
            args.pixelee,
            [
                "--batch",
                str(splash),
                "--list-layers",
                "--list-tags",
                "--sheet",
                str(sheet_png),
                "--data",
                str(sheet_json),
            ],
        )
        ref_pixels = decode_png(tracked_png)
        got_pixels = decode_png(sheet_png)
        assert ref_pixels["rgba"] == got_pixels["rgba"], "splash sheet pixels differ from data/splash.png"
        raw_json = json.loads(sheet_json.read_text(encoding="utf-8"))
        norm_json = normalize_export_json(raw_json)
        assert norm_json["meta"]["app"] == "<app>"
        assert norm_json["meta"]["version"] == "<version>"
        assert norm_json["meta"]["image"] == "splash_sheet.png"
        assert norm_json["meta"]["format"] == "I8"
        assert norm_json["meta"]["size"] == {"w": 320, "h": 160}
        assert len(norm_json["meta"]["layers"]) == 54
        assert norm_json["meta"]["frameTags"] == []
        assert "splash.ase" in norm_json["frames"]
        print("[PASS] sheet-indexed-shared-palette (offline Rust sheet + normalized JSON)")

        # 4. sheet-numbered-sequence
        d_seq = tmp_dir / "seq"
        d_seq.mkdir()
        run_cli(args.pixelee, ["--batch", str(source_ase), "--save-as", str(d_seq / "frame.png")])
        seq_files = sorted(p.name for p in d_seq.glob("frame*.png"))
        assert seq_files == ["frame1.png", "frame2.png"], f"unexpected sequence files: {seq_files}"
        for name in seq_files:
            img = decode_png(d_seq / name)
            assert (img["width"], img["height"]) == (8, 6)
            assert rgba_pixel(img, 2, 3) == (220, 60, 20, 255)
        print("[PASS] sheet-numbered-sequence (offline Rust)")

        # 5. sheet-layouts-and-padding
        d_lay = tmp_dir / "layouts"
        d_lay.mkdir()
        layout_outputs: dict[str, tuple[Path, Path]] = {}
        for layout in ("horizontal", "vertical", "rows", "columns", "packed"):
            sp = d_lay / f"sheet_{layout}.png"
            sj = d_lay / f"sheet_{layout}.json"
            run_cli(
                args.pixelee,
                [
                    "--batch",
                    str(multi_ase),
                    "--sheet-type",
                    layout,
                    "--sheet-width",
                    "32",
                    "--sheet-height",
                    "32",
                    "--border-padding",
                    "1",
                    "--shape-padding",
                    "2",
                    "--inner-padding",
                    "1",
                    "--ignore-empty",
                    "--format",
                    "json-hash",
                    "--sheet",
                    str(sp),
                    "--data",
                    str(sj),
                ],
            )
            ldoc = normalize_export_json(json.loads(sj.read_text(encoding="utf-8")))
            limg = decode_png(sp)
            assert ldoc["meta"]["size"] == {"w": limg["width"], "h": limg["height"]}
            assert isinstance(ldoc["frames"], dict) and len(ldoc["frames"]) == 2
            layout_outputs[layout] = (sp, sj)
        print("[PASS] sheet-layouts-and-padding (all 5 layouts offline Rust)")

        # 6. sheet-layer-split-and-filter
        d_split = tmp_dir / "split"
        d_split.mkdir()
        split_png = d_split / "split.png"
        split_json = d_split / "split.json"
        split_proc = run_cli(
            args.pixelee,
            [
                "--batch",
                "--all-layers",
                "--split-layers",
                "--list-layers",
                "--frame-range",
                "0,1",
                "--filename-format",
                "{title}_{layer}_{frame}.{extension}",
                str(multi_ase),
                "--sheet",
                str(split_png),
                "--data",
                str(split_json),
            ],
        )
        assert set(["Base", "Hidden"]).issubset(set(split_proc.stdout.splitlines()))
        split_doc = normalize_export_json(json.loads(split_json.read_text(encoding="utf-8")))
        assert set(split_doc["frames"].keys()) == {
            "multi_Base_0.ase",
            "multi_Base_1.ase",
            "multi_Hidden_0.ase",
            "multi_Hidden_1.ase",
        }
        print("[PASS] sheet-layer-split-and-filter (offline Rust)")

        # 7. batch-crop-shrink + json-array crop/sheet geometry invariant
        d_crop = tmp_dir / "crop"
        d_crop.mkdir()
        run_cli(
            args.pixelee,
            ["--batch", str(source_ase), "--crop", "1,1,4,4", "--save-as", str(d_crop / "crop.png")],
        )
        c1 = decode_png(d_crop / "crop1.png")
        assert (c1["width"], c1["height"]) == (4, 4)
        assert rgba_pixel(c1, 1, 2) == (220, 60, 20, 255)

        run_cli(
            args.pixelee,
            ["--batch", str(source_ase), "--shrink-to", "4,4", "--save-as", str(d_crop / "shrink.png")],
        )
        s1 = decode_png(d_crop / "shrink1.png")
        assert (s1["width"], s1["height"]) == (4, 3)

        run_cli(
            args.pixelee,
            [
                "--batch",
                str(source_ase),
                "--crop",
                "1,1,4,4",
                "--shrink-to",
                "2,2",
                "--save-as",
                str(d_crop / "out.png"),
            ],
        )
        cs1 = decode_png(d_crop / "out1.png")
        # In batch.rs, --shrink-to runs immediately (8x6 -> 2x1) and --crop applies during --save-as (back to 4x4).
        assert (cs1["width"], cs1["height"]) == (4, 4)

        cropped_png = tmp_dir / "cropped_sheet.png"
        cropped_json = tmp_dir / "cropped_sheet.json"
        run_cli(
            args.pixelee,
            [
                "--batch",
                str(splash),
                "--crop",
                "10,20,100,50",
                "--border-padding",
                "2",
                "--inner-padding",
                "1",
                "--format",
                "json-array",
                "--sheet",
                str(cropped_png),
                "--data",
                str(cropped_json),
            ],
        )
        c_json = normalize_export_json(json.loads(cropped_json.read_text(encoding="utf-8")))
        assert isinstance(c_json["frames"], list) and len(c_json["frames"]) == 1
        assert c_json["frames"][0]["frame"] == {"x": 2, "y": 2, "w": 322, "h": 162}
        assert c_json["meta"]["size"] == {"w": 326, "h": 166}
        print("[PASS] batch-crop-shrink + json-array padding invariant (offline Rust)")

        # 8. batch-script-storage-transaction (if binary built with scripting)
        d_scr = tmp_dir / "script"
        d_scr.mkdir()
        (d_scr / "paint.js").write_text(
            "app.transaction(() => {\n"
            "  const image = app.activeImage;\n"
            "  const rgb = app.pixelColor.rgba(Number(storage.get('red')), 10, 9, 255);\n"
            "  image.putPixel(0, 0, rgb);\n"
            "});\n",
            encoding="utf-8",
        )
        (d_scr / "failure.js").write_text("app.activeImage.clear(0); throw new Error('stop');\n", encoding="utf-8")
        scr_proc = run_cli(
            args.pixelee,
            [
                "-b",
                str(source_ase),
                "--set",
                "red=217",
                "--script",
                str(d_scr / "paint.js"),
                "--save-as",
                str(d_scr / "painted.ase"),
            ],
            check=False,
        )
        if scr_proc.returncode != 0 and "--features scripting" in scr_proc.stderr:
            print("[SKIP] batch-script-storage-transaction (pixelee-studio built without scripting feature)")
        else:
            assert scr_proc.returncode == 0, scr_proc.stderr
            run_cli(args.pixelee, ["--batch", str(d_scr / "painted.ase"), "--save-as", str(d_scr / "painted.png")])
            p1 = decode_png(d_scr / "painted1.png")
            # activeImage is the cel at (x=2, y=3), so cel (0, 0) renders at sprite (2, 3)
            assert rgba_pixel(p1, 2, 3) == (217, 10, 9, 255)
            fail_proc = run_cli(
                args.pixelee,
                ["-b", str(source_ase), "--script", str(d_scr / "failure.js"), "--save-as", str(d_scr / "failed.ase")],
                check=False,
            )
            assert fail_proc.returncode != 0 and not (d_scr / "failed.ase").exists()
            print("[PASS] batch-script-storage-transaction (offline Rust)")

        # 9. Live LibreSprite C++ comparisons when --libresprite is provided
        if args.libresprite:
            failures = []
            with reference_case("sheet-indexed-shared-palette-live", failures):
                d_cpp_splash = tmp_dir / "cpp_splash"
                d_cpp_splash.mkdir()
                cpp_png = d_cpp_splash / "splash_sheet.png"
                cpp_json = d_cpp_splash / "splash_sheet.json"
                run_cli(
                    args.libresprite,
                    [
                        "--batch",
                        str(splash),
                        "--list-layers",
                        "--list-tags",
                        "--sheet",
                        str(cpp_png),
                        "--data",
                        str(cpp_json),
                    ],
                )
                cpp_pixels = decode_png(cpp_png)
                assert cpp_pixels["rgba"] == got_pixels["rgba"], "LibreSprite C++ vs Rust sheet RGBA mismatch"
                assert cpp_pixels["rows"] == got_pixels["rows"], "LibreSprite C++ vs Rust sheet indexed rows mismatch"
                diffs = compare_export_json(json.loads(cpp_json.read_text(encoding="utf-8")), raw_json)
                assert not diffs, "\n".join(diffs)

            with reference_case("sheet-tagged-rgba-linked-trim-pad-live", failures):
                # Tagged RGBA linked trim+pad
                d_cpp_tagged = tmp_dir / "cpp_tagged"
                d_cpp_tagged.mkdir()
                cpp_t_png = d_cpp_tagged / "sheet.png"
                cpp_t_json = d_cpp_tagged / "sheet.json"
                run_cli(
                    args.libresprite,
                    [
                        "--batch",
                        "--layer",
                        "Layer 1",
                        "--frame-tag",
                        "Idle",
                        "--list-tags",
                        str(source_ase),
                        "--trim",
                        "--border-padding",
                        "1",
                        "--inner-padding",
                        "1",
                        "--format",
                        "json-array",
                        "--sheet",
                        str(cpp_t_png),
                        "--data",
                        str(cpp_t_json),
                    ],
                )
                assert decode_png(cpp_t_png)["rgba"] == tagged_img["rgba"]
                tdiffs = compare_export_json(
                    json.loads(cpp_t_json.read_text(encoding="utf-8")),
                    json.loads(tagged_json.read_text(encoding="utf-8")),
                )
                assert not tdiffs, "\n".join(tdiffs)

            with reference_case("batch-order-scale-capture", failures):
                # Order + scale
                d_cpp_order = tmp_dir / "cpp_order"
                d_cpp_order.mkdir()
                run_cli(
                    args.libresprite,
                    [
                        "--batch",
                        str(source_ase),
                        "--save-as",
                        str(d_cpp_order / "before.ase"),
                        "--scale",
                        "2",
                        "--save-as",
                        str(d_cpp_order / "after.ase"),
                    ],
                )
            for fname in ("before.ase", "after.ase"):
                with reference_case(f"batch-order-scale-{fname}", failures):
                    cpp_ase = inspect_ase(d_cpp_order / fname)
                    rust_ase = inspect_ase(d_order / fname)
                    adiffs = compare_ase_metadata(cpp_ase, rust_ase)
                    if adiffs:
                        expected_palette = {0: [
                            {"color": [0, 0, 0, 255], "name": None},
                            {"color": [220, 60, 20, 255], "name": None},
                            {"color": [240, 80, 90, 255], "name": None},
                        ]}
                        assert set(diff.splitlines()[0] for diff in adiffs) == {
                            "ASE ncolors mismatch:", "ASE palettes mismatch:",
                        }, "\n".join(adiffs)
                        assert (cpp_ase["ncolors"], rust_ase["ncolors"]) == (3, 256)
                        assert cpp_ase["palettes"] == expected_palette and not rust_ase["palettes"]
                        print(f"[KNOWN A01] {fname}: LibreSprite generates three palette entries for RGBA.")
                    for binary, directory in ((args.libresprite, d_cpp_order), (args.pixelee, d_order)):
                        output = directory / f"{fname}.png"
                        run_cli(binary, ["--batch", str(directory / fname), "--save-as", str(output)])
                    for frame in (1, 2):
                        png = f"{fname}{frame}.png"
                        assert decode_png(d_cpp_order / png)["rgba"] == decode_png(d_order / png)["rgba"]

            with reference_case("sheet-numbered-sequence-live", failures):
                # Numbered sequence
                d_cpp_seq = tmp_dir / "cpp_seq"
                d_cpp_seq.mkdir()
                run_cli(args.libresprite, ["--batch", str(source_ase), "--save-as", str(d_cpp_seq / "frame.png")])
                cpp_seq_files = sorted(p.name for p in d_cpp_seq.glob("frame*.png"))
                assert cpp_seq_files == seq_files, f"sequence filenames differ: {cpp_seq_files} vs {seq_files}"
                for fname in seq_files:
                    assert decode_png(d_cpp_seq / fname)["rgba"] == decode_png(d_seq / fname)["rgba"]

            long_ase = tmp_dir / "long.ase"
            long_ase.write_bytes(build_multilayer_fixture_ase(extra_empty_frames=9))
            comparisons = [
                (layout, [], multi_ase, [
                    "--sheet-type", layout, "--border-padding", "1", "--inner-padding", "1",
                    "--shape-padding", "2", "--ignore-empty", "--format", "json-array",
                ])
                for layout in ("horizontal", "vertical", "rows", "columns", "packed")
            ]
            comparisons.extend([
                ("rows-fixed", [], multi_ase, ["--sheet-type", "rows", "--sheet-width", "9", "--list-layers"]),
                ("columns-fixed", [], multi_ase, ["--sheet-type", "columns", "--sheet-height", "7"]),
                ("packed-fixed", [], multi_ase, ["--sheet-pack", "--sheet-width", "16", "--sheet-height", "16"]),
                ("split-visible", ["--split-layers", "--list-layers"], multi_ase, []),
                ("split-all", ["--split-layers", "--all-layers", "--list-layers"], multi_ase, ["--trim", "--ignore-empty"]),
                ("range", ["--frame-range", "1,2"], multi_ase, ["--filename-format", "{title}_{tag}_{frame}.{extension}"]),
                ("hash-order", [], long_ase, ["--format", "json-hash"]),
            ])
            for name, before, source, after in comparisons:
                with reference_case(f"sheet-{name}-live", failures):
                    results = []
                    for engine, binary in (("cpp", args.libresprite), ("rust", args.pixelee)):
                        directory = tmp_dir / "a04" / name / engine
                        directory.mkdir(parents=True)
                        png, data = directory / "sheet.png", directory / "sheet.json"
                        run_cli(binary, ["--batch", *before, str(source), *after, "--sheet", str(png), "--data", str(data)])
                        results.append((decode_png(png), json.loads(data.read_text(encoding="utf-8"))))
                    (cpp_image, cpp_json), (rust_image, rust_json) = results
                    for key in ("width", "height", "rgba"):
                        assert cpp_image[key] == rust_image[key], f"{name} sheet {key} differs"
                    diffs = compare_export_json(cpp_json, rust_json)
                    assert not diffs, "\n".join(diffs)

            cli_cases = [
                ("grouped-flags", source_ase, ["-bv"], ["--save-as", "out.png"]),
                ("debug-output", source_ase, ["-b", "--debug"], ["--save-as", "out.png"]),
                ("crop-repeated", source_ase, ["-b"], [
                    "--crop", "1,1,4,4", "--save-as", "first.png", "--save-as", "later.png",
                    "--sheet", "sheet.png", "--data", "sheet.json",
                ]),
                ("crop-shrink", source_ase, ["-b"], [
                    "--crop", "1,1,4,4", "--shrink-to", "2,2", "--save-as", "out.png",
                ]),
                ("shrink-after-crop", source_ase, ["-b"], [
                    "--crop", "1,1,4,4", "--save-as", "first.png", "--shrink-to", "2,2",
                    "--sheet", "sheet.png", "--data", "sheet.json",
                ]),
                ("split-numbering", multi_ase, ["-b", "--all-layers", "--split-layers"], [
                    "--crop", "1,1,3,3", "--save-as", "out.png",
                ]),
                ("numeric-suffix", source_ase, ["-b"], ["--save-as", "frame007.png"]),
                ("explicit-numbering", source_ase, ["-b", "--filename-format", "{title}-{frame00}.{extension}"], [
                    "--save-as", "frame.png",
                ]),
                ("tag-numbering", source_ase, ["-b", "--filename-format", "{tag}-{tagframe00}.{extension}"], [
                    "--save-as", "frame.png",
                ]),
                ("sheet-stdout", source_ase, ["-b"], ["--sheet", "sheet.png"]),
            ]
            for name, source, before, after in cli_cases:
                with reference_case(f"cli-{name}-live", failures):
                    results = []
                    for engine, binary in (("cpp", args.libresprite), ("rust", args.pixelee)):
                        directory = tmp_dir / "a05" / name / engine
                        directory.mkdir(parents=True)
                        proc = run_cli(binary, [*before, str(source), *after], cwd=directory)
                        images = {path.name: decode_png(path) for path in directory.glob("*.png")}
                        assert images, f"{engine} produced no image files for {name}"
                        metadata = None
                        if name == "sheet-stdout":
                            start = proc.stdout.index("{")
                            metadata, _ = json.JSONDecoder().raw_decode(proc.stdout[start:])
                        elif (directory / "sheet.json").is_file():
                            metadata = json.loads((directory / "sheet.json").read_text(encoding="utf-8"))
                        results.append((images, metadata))
                    (cpp_images, cpp_json), (rust_images, rust_json) = results
                    assert cpp_images.keys() == rust_images.keys(), (cpp_images.keys(), rust_images.keys())
                    for filename in cpp_images:
                        for key in ("width", "height", "rgba"):
                            assert cpp_images[filename][key] == rust_images[filename][key], (filename, key)
                    if cpp_json is not None:
                        diffs = compare_export_json(cpp_json, rust_json)
                        assert not diffs, "\n".join(diffs)

            if failures:
                print(f"{len(failures)} live studio comparison(s) differed.")
                return 1
        else:
            print("[SKIP] live LibreSprite C++ comparison (--libresprite not provided)")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
