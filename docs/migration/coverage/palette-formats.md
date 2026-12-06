# A03 palette file formats

[Task card](../tasks/A03.md) · [Palette registry](../../../crates/pixelee-codecs/src/palette/mod.rs) · [Rust tests](../../../crates/pixelee-codecs/tests/palettes.rs)

The palette registry provides path and byte APIs for standalone palettes. Image imports use the sprite registry and take the first frame's palette. Indexed PNG imports keep the full embedded table, including unused entries, order, and alpha. If the decoded image has no palette, import takes unique rendered RGBA values in row-major order.

| Acceptance case | Reference | Rust test |
| --- | --- | --- |
| GPL RGB and optional per-color names | [Bundled AAP-16](../../../data/palettes/aap-16.gpl) and [LibreSprite GPL codec](../../../src/doc/file/gpl_file.cpp) | `palette_registry_and_bundled_gpl_round_trip` |
| JASC PAL RGB, version 0100, and declared count | [LibreSprite PAL codec](../../../src/doc/file/pal_file.cpp) | `jasc_pal_declared_count_and_channels_round_trip` |
| ACT RGB table and optional count and transparency footer | [Adobe color table specification](https://www.adobe.com/devnet-apps/photoshop/fileformatashtml/) | `act_footer_preserves_count_and_transparent_color` |
| Animator six-bit channels and Animator Pro eight-bit table | [LibreSprite COL codec](../../../src/doc/file/col_file.cpp) and [channel expansion](../../../src/doc/color_scales.h) | `animator_col_reads_both_layouts_and_pads_pro_output` |
| HEX one six-digit RGB value per line, with optional hash on input | A03 format definition | `hex_accepts_optional_hashes_and_writes_six_digits` |
| Palette import from registered images | [LibreSprite first-frame palette loader](../../../src/app/file/palette_file.cpp) and generated PNG inputs | `image_import_uses_registry_and_embedded_alpha`, `opaque_png_import_preserves_the_embedded_table`, `truecolor_image_import_uses_first_occurrence_order` |
| Malformed input, unsupported data, and existing-file protection | Generated invalid inputs and filesystem checks | `malformed_inputs_and_lossy_saves_fail_before_replacing_files` |

COL export writes the 256-entry Animator Pro table used by LibreSprite and pads short palettes with opaque black. ACT can carry one fully transparent entry. GPL preserves names. Writers report an error when entries contain alpha or names that their format cannot store. A03 covers standalone palette export and image palette import. Interactive palette workflows are tracked in [U05](../tasks/U05.md) and CLI parity is tracked in [A05](../tasks/A05.md).

On Windows x86_64 with Rust 1.95.0, workspace formatting, all-target codec Clippy, and browser WebAssembly compilation passed. The codec suite passed 34 tests, including all nine A03 regressions. The existing Pixly child-process test remains ignored when run directly and executes through its parent test. Verification used an export of a0c7e6aed with the exact A03 Rust changes to exclude concurrent E06 and F13 work. GPL, PAL, and COL were checked against the bundled palette and LibreSprite format source.
