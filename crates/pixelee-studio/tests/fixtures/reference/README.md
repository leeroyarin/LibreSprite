# LibreSprite Batch & Sprite-Sheet Reference Fixtures

This directory holds the CLI batch, sprite-sheet export, and scripting fixture matrix and comparison helpers for [A06](../../../../docs/migration/fixtures.md).

## What lives here

- `matrix.json`: Baseline batch/sheet cases from `crates/pixelee-studio/tests/batch.rs` and `HANDOFF.md`, plus F10/A04/A05/F12 expansion cases.
- `normalize_export_json.py`: Export JSON normalizer and structural comparator (`meta.app`, `meta.version`, and `meta.image` basename/separator normalization; strict top-level key, `json-hash` key-order, and `json-array` checks).
- `verify_reference.py`: Offline CLI verifier exercising all 8 `matrix.json` batch/sheet/layout/split/crop/script cases against `pixelee-studio --batch` and optional live LibreSprite C++ vs `pixelee-studio` comparator (`--libresprite <path>`).

## Known Differences Documented for Normalization & Follow-up

1. `meta.app` and `meta.version` differ intentionally (`https://github.com/LibreSprite/LibreSprite/` + `1.3-dev (...)` vs `io.github.leeroyarin.pixeleestudio` + crate version).
2. `meta.image` embeds the CLI `--sheet` path argument; normalize to basename for cross-platform/cross-tempdir comparison.
3. Source inspection highlights pending A04/A05 verification items against LibreSprite C++ (`src/app/document_exporter.cpp`, `src/app/commands/cmd_export_sprite_sheet.cpp`, `src/app/app.cpp`):
   - `BestFitLayoutSamples` (`--sheet-type packed`) omits `shapePadding` and left/top `borderPadding` inside `PackingRects` (`createEmptyTexture` adds `borderPadding` only on right/bottom when `width == 0`/`height == 0`), matching `atlas.rs`.
   - Interactive/command `ExportSpriteSheetCommand::onExecute` sets `columns = sprite->totalFrames()` for `Horizontal` even when a tag filter is active, whereas CLI `--batch --sheet-type horizontal` (`app.cpp`) uses `SimpleLayoutSamples` with `m_textureWidth == 0` and lays out only captured tag frames (matching Rust).
   - `createDataFile` prints `layerImg->opacity()` directly, whereas Rust prints `sprite.effective_layer_opacity(layer)` (255 on background or when `!layer_opacity_valid`).
   - `--crop` runs only inside `--save-as` in both engines, but C++ `app.cpp` mutates `doc` in-place while Rust `batch.rs` restores `doc.project.sprite` after `--save-as`.
