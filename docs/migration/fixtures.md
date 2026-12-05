# LibreSprite Reference Fixture Matrix

Task record: [A06](tasks/A06.md). Parity baseline: [F10 parity inventory](parity.md).

## 1. Reference Baseline and Capture Environment

- **Legacy source baseline in checkout:** `LibreSprite 1.3-dev` ([config.h](../../src/config.h): `PACKAGE="LibreSprite"`, `VERSION="1.3-dev (local build)"`, `WEBSITE="https://github.com/LibreSprite/LibreSprite/"`), checked against `HEAD` `665a62da4` on branch `work`.
- **Prior Linux capture cited in [HANDOFF.md](../../HANDOFF.md):** PNG pixels and normalized JSON matched `LibreSprite 1.3` on tested indexed, tagged RGBA, and numbered export fixtures (raw Linux reference files were not committed in the checkout).
- **Initial Windows host inventory (`665a62da4`):** No LibreSprite C++ binary (`libresprite` / `libresprite.exe`) is present on `PATH`, `C:\Program Files`, `C:\Program Files (x86)`, `C:\msys64`, `%LOCALAPPDATA%\Programs`, or WSL (`docker-desktop` stopped). `Aseprite 2.0` is installed locally and is **excluded** as a reference oracle because it is a different codebase and version.
- **Fixture directories:**
  - [crates/pixelee-codecs/tests/fixtures/reference/](../../crates/pixelee-codecs/tests/fixtures/reference/README.md) (`matrix.json`, `verify_reference.py`)
  - [crates/pixelee-studio/tests/fixtures/reference/](../../crates/pixelee-studio/tests/fixtures/reference/README.md) (`matrix.json`, `normalize_export_json.py`, `verify_reference.py`)

## 2. Comparison and Normalization Rules

1. **Decoded pixels:** Compare composite RGBA8888 pixels per frame (`width`, `height`, byte-exact `[r, g, b, a]` on all non-zero alpha pixels; fully transparent `a == 0` pixels composite to `[0, 0, 0, 0]`, e.g. `data/icons/doc{32,48,64}.png` carry non-zero RGB under `a == 0` in the tracked PNGs), plus native palette indices (`PLTE` + `tRNS` + scanline index bytes) for indexed sprites. `verify_reference.py` supports 1/2/4/8/16-bit PNGs, Adam7 interlacing, and grayscale/RGB/indexed `tRNS`.
2. **Normalized export JSON:** Normalize host/product metadata via [normalize_export_json.py](../../crates/pixelee-studio/tests/fixtures/reference/normalize_export_json.py):
   - `meta.app` → `"<app>"` (`"https://github.com/LibreSprite/LibreSprite/"` vs `"io.github.leeroyarin.pixeleestudio"`)
   - `meta.version` → `"<version>"` (`"1.3-dev ..."` vs `pixelee-studio` crate version)
   - `meta.image` → basename with normalized path separators (e.g. `C:\tmp\sheet.png` and `/tmp/sheet.png` → `"sheet.png"`)
   - Compare strictly: top-level object keys, `frames` keys/array order, `frame`, `rotated`, `trimmed`, `spriteSourceSize`, `sourceSize`, `duration`, `meta.format` (`I8` vs `RGBA8888`), `meta.size`, `meta.scale`, `meta.frameTags`, `meta.layers` (`name`, `opacity`, `blendMode`, `data`, `color`, `cels`).
3. **ASE metadata:** Compare header (`width`, `height`, `depth_bpp`, `frames`, `transparent`, `ncolors`, `pixel_ratio`, `grid`, `flags`), frame durations, layers (`name`, `flags`, `type`, `level`, `blend`, `opacity`, `user_data`), cels (`frame`, `layer`, `x`, `y`, `z`, `opacity`, `cel_type`, `link_frame`, `width`, `height`, `user_data`), palettes (`color`, `name`), tags (`name`, `from`, `to`, `direction`, `repeat`, `color`, `user_data`), sprite user data, and unhandled chunk IDs via `inspect_ase` / `compare_ase_metadata`.

## 3. Baseline Codec Fixtures (`pixelee-codecs`)

Starts from [compatibility.rs](../../crates/pixelee-codecs/tests/compatibility.rs) and tracked assets in `data/`.

| Fixture ID | Source / Test | LibreSprite Version & Platform | Command / Steps | Compared Outputs | Status at `665a62da4` |
| --- | --- | --- | --- | --- | --- |
| `codec-splash-ase-vs-png` | [splash.ase](../../data/splash.ase) vs [splash.png](../../data/splash.png) | Tracked repo asset (`LibreSprite` splash); verified on Windows (`pixelee-studio 0.1.0`) | `pixelee-studio --batch data/splash.ase --save-as <out>/splash.png` | Indexed 320×160 PNG pixels, 33-entry `PLTE`+`tRNS`, rendered RGBA8888, ASE header/54 layers | **Verified against tracked asset** (`verify_reference.py` exact match; live C++ binary pending) |
| `codec-tracked-pcx-ico-png` | `data/fonts/*.pcx` (5 files), `data/icons/{ase,doc}*.png`, `data/icons/{ase,doc}.ico`, `data/skins/{classic,default}/{palette,sheet}.png` | Tracked repo assets; verified decode & PNG round-trip on Windows (`pixelee-studio 0.1.0`) | `pixelee-studio --batch <asset> --save-as <out>/<name>.png` | Decoded dimensions (19 tracked assets) and PNG RGBA round-trip match | **Offline decode/round-trip verified** (live C++ binary comparison pending) |
| `codec-ase-roundtrip-rgba-linked` | `compatibility::sample(Depth::Rgba)` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch sample_rgba.ase --save-as roundtrip.ase --save-as frame.png` | Decoded RGBA pixels, full ASE header/layers/cels/links/tags/palette/user_data | **Offline Rust CLI & unit test pass** (`verify_reference.py` + `compatibility.rs`); **Pending LibreSprite capture** |
| `codec-ase-roundtrip-grayscale-linked` | `compatibility::sample(Depth::Grayscale)` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch sample_gray.ase --save-as roundtrip.ase --save-as frame.png` | Decoded grayscale+alpha pixels, full ASE metadata, linked cel | **Offline Rust CLI & unit test pass**; **Pending LibreSprite capture** |
| `codec-ase-roundtrip-indexed-linked` | `compatibility::sample(Depth::Indexed)` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch sample_indexed.ase --save-as roundtrip.ase --save-as frame.png` | Indexed pixels, named 3-color palette, linked cel, tags | **Offline Rust CLI & unit test pass**; **Pending LibreSprite capture** |
| `codec-ase-unsupported-chunks` | `compatibility::unsupported_chunks_are_preserved_and_protect_an_existing_save` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch with_chunks.ase --save-as resaved.ase` | Chunk preservation vs explicit edit-protection error | **Rust protection test passes**; **Pending LibreSprite capture** (`A01`) |
| `codec-raster-pcx-indexed` | `compatibility::legacy_raster_and_animation_codecs_preserve_pixels` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch sample.ase --save-as sample.pcx` | Decoded indexed pixels and 256-color RGB palette | **Offline Rust CLI & unit test pass**; **Pending LibreSprite capture** |
| `codec-raster-flc-indexed` | `compatibility::legacy_raster_and_animation_codecs_preserve_pixels` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch sample.ase --save-as sample.flc` | Decoded indexed pixels and frame durations (`80ms`, `130ms`) | **Offline Rust CLI & unit test pass**; **Pending LibreSprite capture** |
| `codec-raster-webp-still-and-anim` | `compatibility::legacy_raster_and_animation_codecs_preserve_pixels` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch sample.ase --save-as sample.webp` | Decoded RGBA pixels (still); animated WebP deferred to `A02` | **Offline Rust CLI still round-trip passes**; **Pending LibreSprite capture** |
| `codec-pixly-anim` | `compatibility::pixly_keeps_sprite_dimensions_layers_and_frame_timing` | Target: `LibreSprite 1.3-dev` (Linux/Windows) | `libresprite --batch sample.ase --save-as sprite.anim` | `.anim` XML + `.png` sidecar, dimensions, layers, frame timing, pixels | **Offline Rust CLI & unit test pass**; **Pending LibreSprite capture** |

## 4. Baseline Batch and Sprite-Sheet Fixtures (`pixelee-studio`)

Starts from [batch.rs](../../crates/pixelee-studio/tests/batch.rs) and [HANDOFF.md](../../HANDOFF.md).

| Fixture ID | Source / Test | LibreSprite Version & Platform | Command / Steps | Compared Outputs | Status at `665a62da4` |
| --- | --- | --- | --- | --- | --- |
| `batch-order-scale` | `batch::batch_operations_follow_command_line_order` | Target: `LibreSprite 1.3-dev` | `libresprite --batch source.ase --save-as before.ase --scale 2 --save-as after.ase` | `before.ase` (`8×6`), `after.ase` (`16×12`), ASE metadata | **Offline Rust CLI & `batch.rs` pass**; **Pending LibreSprite capture** |
| `sheet-tagged-rgba-linked-trim-pad` | `batch::sheets_include_trim_padding_tag_and_link_metadata` | Prior Linux `LibreSprite 1.3` match noted in `HANDOFF.md`; Windows capture pending | `libresprite --batch --layer "Layer 1" --frame-tag Idle --list-tags source.ase --trim --border-padding 1 --inner-padding 1 --format json-array --sheet sheet.png --data sheet.json` | Sheet PNG pixels, normalized JSON (`frame`, `spriteSourceSize`, `duration`, `meta.frameTags`), linked cel dedup | **Offline Rust CLI & `batch.rs` pass**; **Pending LibreSprite capture** |
| `sheet-indexed-shared-palette` | [splash.ase](../../data/splash.ase) + `HANDOFF.md` indexed baseline | Prior Linux `LibreSprite 1.3` match noted in `HANDOFF.md`; offline Rust sheet verified on Windows | `libresprite --batch data/splash.ase --list-layers --list-tags --sheet splash_sheet.png --data splash_sheet.json` | Sheet PNG matches `data/splash.png` RGBA (`320×160`), normalized JSON (`I8`, 54 layers, `frameTags: []`) | **Offline Rust sheet verified** (`verify_reference.py`); **Pending LibreSprite capture** |
| `sheet-numbered-sequence` | `HANDOFF.md` numbered export + `batch::save_copies` | Prior Linux `LibreSprite 1.3` match noted in `HANDOFF.md`; offline Rust sequence verified | `libresprite --batch source.ase --save-as frame.png` | Output sequence filenames (`frame1.png`, `frame2.png`) and per-frame decoded PNG pixels | **Offline Rust CLI sequence verified** (`verify_reference.py`); **Pending LibreSprite capture** (`A05`) |
| `batch-script-storage-transaction` | `batch::scripts_receive_storage_and_edit_native_sprite_pixels` | Target: `LibreSprite 1.3-dev` | `libresprite -b source.ase --set red=217 --script paint.js --save-as painted.ase` | Painted pixels (`[217, 10, 9, 255]`) and rollback on exception | **Offline Rust CLI (`--features scripting`) & `batch.rs` pass**; **Pending LibreSprite capture** (`F12`, `A07`) |

## 5. Expansion Matrix (F10 Parity & Downstream Tasks)

| Area | Planned Fixture Cases | Reference Origin in F10 / C++ | Covering Task(s) |
| --- | --- | --- | --- |
| ASE extended chunks | `0x2006` cel extra, `0x2007` color profile, `0x2008` external file, `0x2016` mask, `0x2022` slice, `0x2023` tileset | [ase_format.cpp](../../src/app/file/ase_format.cpp) | [A01](tasks/A01.md) |
| Raster & animation variants | GIF loop/transparent options, animated WebP, RGBA→FLI/FLC via quantization, multi-size ICO, JPEG quality, BMP/QOI/TGA | [parity.md](parity.md#built-in-file-handlers) | [A02](tasks/A02.md), [E10](tasks/E10.md) |
| Palette formats | Standalone `.gpl`, `.pal` (JASC), `.col`, `.act`, `.hex`, and image-to-palette import + `--palette` CLI default | [palette_file.cpp](../../src/app/file/palette_file.cpp) | [A03](tasks/A03.md), [E11](tasks/E11.md) |
| Sprite sheet layouts & filters | `--sheet-type` (`horizontal`, `vertical`, `rows`, `columns`, `packed`), `--sheet-width`/`--sheet-height`, `--shape-padding`, `--ignore-empty`, `--split-layers`, `--all-layers`, `--frame-range`, `--list-layers`, `--format json-hash`, `--filename-format`, and sheet import (offline Rust layout/split/crop cases run in `verify_reference.py`) | [document_exporter.cpp](../../src/app/document_exporter.cpp) | [A04](tasks/A04.md) |
| CLI options & fallback import | `--crop`, `--shrink-to`, `--verbose`/`--debug`, grouped short flags (`-bv`), unknown/mismatched/empty extensions (`she` fallback) | [app_options.cpp](../../src/app/app_options.cpp), [file.cpp](../../src/app/file/file.cpp) | [A05](tasks/A05.md), [A10](tasks/A10.md) |
| Filters & color modes | `ColorCurve`, `ConvolutionMatrix`, `Despeckle` (median), `InvertColor`, `ReplaceColor`, RGBA/Grayscale/Indexed conversion | [parity.md](parity.md#filters) | [E10](tasks/E10.md), [E12](tasks/E12.md) |
| Editor tools, inks, selection, transforms | `pencil`, `eraser`, `line`, `spray`, `paint_bucket`, `curve`, shapes, `blur`, `jumble`, paint inks, symmetry/tiled, masks, flip/rotate | [parity.md](parity.md#tools) | [E01](tasks/E01.md)–[E09](tasks/E09.md) |
| Scripting & script formats | `App`/`Sprite`/`Layer`/`Cel`/`Selection`/`Image` API, bundled `ppm.js` and `c_array.js` formats, host permissions | [parity.md](parity.md#script-api) | [F12](tasks/F12.md), [A07](tasks/A07.md)–[A09](tasks/A09.md) |

## 6. Source-Inspection Parity Notes for Follow-Up

Reading [document_exporter.cpp](../../src/app/document_exporter.cpp), [cmd_export_sprite_sheet.cpp](../../src/app/commands/cmd_export_sprite_sheet.cpp), and [app.cpp](../../src/app/app.cpp) alongside [atlas.rs](../../crates/pixelee-studio/src/atlas.rs) and [batch.rs](../../crates/pixelee-studio/src/batch.rs) surfaced behaviors that need explicit fixture verification in `A04` and `A05`:

- **Layer opacity in `meta.layers`:** C++ `createDataFile` (`document_exporter.cpp:852`) writes `layerImg->opacity()`, while Rust (`atlas.rs:600`) writes `sprite.effective_layer_opacity(layer)` (forcing `255` on background layers or when `!layer_opacity_valid`).
- **Tag + `horizontal` layout (command vs CLI):** Interactive/command `ExportSpriteSheetCommand::onExecute` (`cmd_export_sprite_sheet.cpp:982`) sets `columns = sprite->totalFrames()` for `Horizontal` even when a `frameTag` narrows `nframes`, whereas the CLI `--batch --sheet-type horizontal` path (`app.cpp:298-308`, `document_exporter.cpp:232-304`) leaves `m_textureWidth == 0` so `SimpleLayoutSamples` lays out only the captured tag frames — matching Rust `atlas.rs`. Verify both CLI and command paths if `A04` exposes `ExportSpriteSheet` commands.
- **Packed layout + `--shape-padding` / `--border-padding`:** C++ `BestFitLayoutSamples` (`document_exporter.cpp:400-432`) notes `// TODO Add support for shape paddings` and passes `sample.requiredSize()` into `PackingRects` starting at `(0, 0)` without `shapePadding` or left/top `borderPadding` (`createEmptyTexture` lines `691-692` add `borderPadding` only to right/bottom when `width == 0`/`height == 0`). Rust `atlas.rs:372-421` similarly omits `shape` and left/top `border` during `pack_in`, adding `border` only in `width.max(x + w + border)`.
- **`--crop` + `--save-as` + `--sheet` / `--shrink-to`:** In Rust `batch.rs`, `--crop` applies only inside `save()` (`--save-as`) and restores `doc.project.sprite = original` afterward, leaving `atlas::Input` uncropped; similarly, `--shrink-to` runs immediately in-order while `--crop` waits until `--save-as` (so `--crop 1,1,4,4 --shrink-to 2,2 --save-as out.png` shrinks `8×6` to `2×1` and then crops/resizes to `4×4`). In C++ `app.cpp:431-525`, `--crop` also runs only inside `--save-as`, **but** mutates `doc` in-place via `CropSpriteCommand`; verify both `--crop` + `--save-as` + `--sheet` and `--crop` + `--shrink-to` against live LibreSprite in `A05`.

## 7. Verification Record (`944deb6ea` + A06 additions)

- `cargo test --locked --workspace --features scripting,extensions` (`CARGO_TARGET_DIR=target/agent-A2`, at `944deb6ea`): **38 passed, 0 failed** (1 `pixelee-codecs` unit, 7 `compatibility.rs`, 1 `pixelee-core` unit, 23 `pixelee-editor` unit, 6 `batch.rs`, plus 0-fail doctests).
- `crates/pixelee-codecs/tests/fixtures/reference/verify_reference.py --pixelee target/agent-A2/debug/pixelee-studio.exe`: verified `data/splash.ase` → PNG matches tracked `data/splash.png` (RGBA, indexed rows, 33 `PLTE`+`tRNS`, 54-layer ASE metadata), 19 tracked `data/` assets (`fonts/*.pcx`, `icons/*.png`, `icons/*.ico`, `skins/*/sheet.png` + `palette.png`), `compatibility::sample` ASE round-trips (`Rgba`/`Grayscale`/`Indexed`), and `pcx`/`flc`/`webp`/`anim` CLI round-trips.
- `crates/pixelee-studio/tests/fixtures/reference/verify_reference.py --pixelee target/agent-A2/debug/pixelee-studio.exe`: verified all 8 baseline + layout/split/crop/script batch/sheet cases offline (`batch-order-scale`, `sheet-tagged-rgba-linked-trim-pad`, `sheet-indexed-shared-palette`, `sheet-numbered-sequence`, `sheet-layouts-and-padding` across all 5 layouts, `sheet-layer-split-and-filter`, `batch-crop-shrink`, `batch-script-storage-transaction`).
- `normalize_export_json.py` self-tests: verified POSIX/Windows `meta.image` normalization, top-level extra/missing key detection, `json-hash` frame key-order detection, and non-dict root rejection.
- **Initial offline-only run:** Live LibreSprite C++ binary comparison (`--libresprite` flag skipped because no LibreSprite C++ binary is installed on this Windows host or WSL; `--libresprite` harness branch smoke-tested only via self-comparison against `pixelee-studio.exe`).

## LibreSprite 1.3 capture on Windows

The reference executable was the official [LibreSprite 1.3 Windows x64 portable release](https://github.com/LibreSprite/LibreSprite/releases/tag/v1.3). The ZIP matched GitHub's SHA-256 digest `8408d2f962121948e9fbee053756b5e1e7e88d6d645120574d13fca66d475874`, and the executable reported `LibreSprite 1.3` with `--batch --version`. The comparison used the Rust CLI built with `--features scripting` at `48efab5d5`.

Both fixture verifiers take `--pixelee <exe> --libresprite <exe> --output-dir <new-dir>`. Each runs the commands in its matrix and retains intermediate inputs, Rust outputs, and the C++ reference files. They report independent comparison outcomes and return a failing exit code if any output differs. The committed [codec](../../crates/pixelee-codecs/tests/fixtures/reference/libresprite-1.3-win64/) and [studio](../../crates/pixelee-studio/tests/fixtures/reference/libresprite-1.3-win64/) captures keep the generated inputs and C++ outputs. The JSON captures use the image basename in place of the local absolute path.

| Live comparison | Result | Follow-up |
| --- | --- | --- |
| Splash render, RGBA/grayscale/indexed linked-cel renders | Decoded pixels matched. Indexed rows and palettes matched where checked. | Reference coverage recorded |
| PCX, FLC, and Pixly export then reopen | Decoded first frame matched. | Remaining format variants in [A02](tasks/A02.md) |
| Indexed and tagged RGBA sheets | Decoded pixels and normalized export JSON matched. | Expanded sheet cases in [A04](tasks/A04.md) |
| Numbered frame export | Filenames and decoded frame pixels matched. | Expanded CLI cases in [A05](tasks/A05.md) |
| ASE re-save at all three depths | LibreSprite 1.3 wrote an independent cel where Rust retained the link, omitted palette names and the tag repeat, and attached the tag note to the last layer. The rendered pixels matched. | Review preservation rules in [A01](tasks/A01.md) |
| Ordered save, scale, and save | Both files matched their output dimensions. LibreSprite emitted a three-color palette and header count before and after scaling, while Rust emitted no palette chunk and a count of 256. | [A05](tasks/A05.md) and [F12](tasks/F12.md) |

The packaged 1.3 release and the checkout's 1.3-dev legacy source are distinct revisions. The capture describes the behavior of the released executable. WebP, extra sheet layouts and scripting remain covered by the offline matrix until their live cases are captured.
