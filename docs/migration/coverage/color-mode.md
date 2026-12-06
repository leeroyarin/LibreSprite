# Color mode coverage

This matrix maps the [E10](../tasks/E10.md) acceptance to Rust tests. Editor tests are in `crates/pixelee-editor/tests/color_mode.rs`; the conversions, the dithering and the palette optimizer are tested in `crates/pixelee-core/tests/quantize.rs`, and the box queue of the median cut in the unit tests of `crates/pixelee-core/src/quantize.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected pixels and palettes were worked by hand from the C++ source:

- Conversions follow `render::convert_pixel_format` in `src/render/quantization.cpp`, `RgbMap` in `src/doc/rgbmap.cpp`, `Palette::findBestfit` in `src/doc/palette.cpp` and `rgba_luma` in `src/doc/color.h`. The whole-sprite change follows `cmd::SetPixelFormat` in `src/app/cmd/set_pixel_format.cpp` and `Sprite::rgbMap` in `src/doc/sprite.cpp`.
- Ordered dithering follows `BayerMatrix` and `OrderedDither` in `src/render/ordered_dither.h`. The Bayer matrices match `src/render/ordered_dither_tests.cpp`.
- Palettes from the sprite follow `create_palette_from_sprite` and `PaletteOptimizer` in `src/render/quantization.cpp`, `ColorHistogram<5, 6, 5, 5>` in `src/render/color_histogram.h`, `median_cut` in `src/render/median_cut.h`, `Remap` in `src/doc/remap.h` and `Palette::applyRemap`.
- The commands follow `ChangePixelFormatCommand` in `src/app/commands/cmd_change_pixel_format.cpp`, `ColorQuantizationCommand` in `src/app/commands/cmd_color_quantization.cpp` and `cmd::SetPalette` in `src/app/cmd/set_palette.cpp`.

## Design

`pixelee-core` gains the `quantize` module:

- `Dithering` (`None` or `Ordered`), `bayer_matrix::<N>()`, `grayscale_palette()` and `convert_pixel_format`, which adds ordered dithering to the conversion from [E13](../tasks/E13.md). The private `convert` in `convert.rs` is now `pub(crate)` so both share it.
- `Sprite::set_color_mode(depth, dithering)` converts every cel with the palette of its frame, sets cels to full opacity for indexed results, and replaces all palettes with one grayscale palette at frame 0 for grayscale results.
- `Sprite::create_palette(frames, colors, with_alpha)` renders the frames and runs `PaletteOptimizer`, which is public with `feed_image`, `feed_color` and `calculate`.

The editor gains `commands::color_mode`:

- `Session::set_color_mode(depth, dithering)` and `Document::set_color_mode`.
- `Session::palette_from_sprite(frame, target, with_alpha)` and `Document::palette_from_sprite(target, with_alpha)`, which uses the current frame. `PaletteTarget::New(colors)` makes a new palette; `PaletteTarget::Entries(picks)` fills the picked entries of the current palette, which covers LibreSprite's "replace current palette" and "current range".

Each command is one undo step with `Region::Document`. Changing to the current mode, or making the palette that is already there, is no change and no step.

## Conversions

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| RGBA to grayscale | `rgba_luma` with alpha kept; every palette becomes one grayscale palette at frame 0. | `rgba_to_grayscale_and_back_uses_luma_and_a_grayscale_palette` | Covered |
| Grayscale to RGBA | Value copied to each channel with alpha; palettes kept. | `rgba_to_grayscale_and_back_uses_luma_and_a_grayscale_palette` | Covered |
| RGBA to indexed | Through the RgbMap; cels become fully opaque; the palette is kept. | `rgba_to_indexed_maps_through_the_rgbmap` | Covered |
| Transparent layers | The RgbMap never picks the transparent index; transparent pixels become it, also when it is not 0. | `rgba_to_indexed_maps_through_the_rgbmap`, `color_mode_change_is_one_undo_step` | Covered |
| Background layers | Once the sprite has a background layer the RgbMap has no mask. | `rgba_to_indexed_maps_through_the_rgbmap` | Covered |
| Indexed to RGBA and grayscale | The transparent index is clear on transparent layers and a color on background layers. | `indexed_conversions_keep_transparency_on_transparent_layers` | Covered |
| Ordered dithering | 8x8 Bayer matrix by image coordinates, with LibreSprite's row and column order; RGBA sources only. | `ordered_dithering_follows_the_bayer_matrix`, `bayer_matrices_match_libresprite` | Covered |
| Missing palette | Indexed conversion without a palette fails and changes nothing. | `indexed_conversion_needs_a_palette`, `a_failed_color_mode_change_leaves_no_step` | Covered |
| Undo | One step that undo and redo restore; the same mode is no step. | `color_mode_change_is_one_undo_step` | Covered |

## Palette from sprite

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Exact colors | Up to 256 different colors in the order they came; alpha is opaque unless kept. | `palette_optimizer_keeps_up_to_256_exact_colors` | Covered |
| Median cut | More colors than entries, or more than 256 colors, use the histogram; boxes split where the points balance. | `median_cut_splits_where_the_points_balance`, `palette_optimizer_keeps_up_to_256_exact_colors` | Covered |
| Box order | Boxes of equal volume leave the queue in libstdc++'s order. | `equal_boxes_leave_the_queue_in_libstdcxx_order` | Covered |
| Transparent index | Kept as opaque black unless the only layer is a background layer. | `create_palette_renders_every_frame` | Covered |
| Frames and visibility | Every frame is rendered; hidden layers are left out. | `create_palette_renders_every_frame` | Covered |
| New palette | Replaces the palette in use at the current frame, as one undo step. | `palette_from_sprite_replaces_the_palette_of_the_current_frame` | Covered |
| Picked entries | Fills the picked entries in order; no picks is no change; picks past the palette fail. | `palette_from_sprite_fills_picked_entries` | Covered |

## Known differences

- **Mask remap quirk.** `PaletteOptimizer::calculate` keeps LibreSprite's `Remap`, whose unmapped last entry lands on index 0. With a transparent index other than 0, the first color is lost, and so is the color at 0 when the transparent index is past the colors used. The port keeps this so palettes match.
- **Short results.** When fewer colors come out than entries were picked, LibreSprite reads past the end of its temporary palette. The port keeps the old entries.
- **Image mask color.** LibreSprite converts with each image's own mask color, which is normally the sprite's transparent index. The port has no per-image mask color and uses the transparent index.
- **Missing palette.** LibreSprite sprites always have a palette. The port refuses indexed conversion when a frame with cels has none.
- **Rendering.** LibreSprite fills the canvas under an indexed sprite's visible background layer with its transparent color before making a palette. The port renders from transparent, which only differs when the background cel does not cover the canvas.
- **Heap order.** Boxes of equal volume follow libstdc++. Builds with another C++ library may order them differently.
- **Palette entry names.** New entries have no name.
- **Dialog.** The dialog, its saved "with alpha" preference and the progress job belong to the frontends.
