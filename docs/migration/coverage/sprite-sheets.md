# A04 sprite sheets

[Task card](../tasks/A04.md) · [Atlas library](../../../crates/pixelee-studio/src/atlas.rs) · [Rust suite](../../../crates/pixelee-studio/tests/atlas.rs) · [Live verifier](../../../crates/pixelee-studio/tests/fixtures/reference/verify_reference.py)

| Case | Reference and check |
| --- | --- |
| Horizontal, vertical, rows, columns, and packed export with border, shape, and inner padding | The Windows LibreSprite 1.3 CLI exports the same generated multilayer ASE. The verifier compares dimensions, RGBA pixels, and normalized JSON. The vertical CLI layout uses row placement and wraps when a width is supplied. |
| Single-axis and packed fixed sizes | Live width-only, height-only, and two-axis packed cases. A single dimension sets a wrap limit. A specified width and height also set the minimum texture size. |
| Layer and frame filtering | Live comparisons for visible layers, all layers, layer metadata, tag restriction, frame range, ignored empty frames, trimming, linked cels, and custom names. |
| JSON array and hash | Live comparisons include a 12-frame hash to check capture order after frame 9. The Rust suite also checks duplicate-name errors and stored layer opacity. |
| Grouping frames by tag | The library splits each selected range at the intersecting tag boundaries, with a row or column per tag. The Rust fixture verifies names and placement against the tag-grouping behavior in the C++ exporter source. |
| Horizontal, vertical, row-major, and column-major import | The Rust suite checks traversal, offset, and partial tile fill against the C++ Import Sprite Sheet command. The legacy columns layout only imports complete tiles. |
| Import transparency and history | Rust fixtures check indexed palette and transparency, grayscale alpha, frame duration, atomic failure, undo, and redo. The imported indexed frames use the source frame's palette. |

The installed LibreSprite 1.3 executable lacks the parameter metadata needed for a headless run of Import Sprite Sheet. Import and per-tag grouping are verified against the checked-out C++ implementation and Rust fixtures. Interactive dialog wiring and acceptance belong to [U06](../tasks/U06.md).

[LibreSprite C++ exporter](../../../src/app/document_exporter.cpp) · [Import Sprite Sheet command](../../../src/app/commands/cmd_import_sprite_sheet.cpp) · [Export Sprite Sheet command](../../../src/app/commands/cmd_export_sprite_sheet.cpp)

On Windows x86_64 with Rust 1.95.0, the 18 studio tests with scripting and extensions passed, including nine A04 regressions. Workspace formatting, all-target studio Clippy with those features, and browser WebAssembly compilation passed. The Rust checks used an export of 25c15a18d with the exact A04 sources. The live verifier passed all 12 new PNG and normalized JSON comparisons and all existing sheet cases. The two known before and after scale ASE palette metadata differences reproduced. [A05](../tasks/A05.md)

After F13 integrated, workspace formatting and all nine A04 regressions passed again on an export of a73dfe261 with the exact A04 sources.
