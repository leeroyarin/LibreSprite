# Filters coverage

This matrix maps the [E12](../tasks/E12.md) acceptance to Rust tests. All tests are in `crates/pixelee-editor/tests/filters.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected pixels were worked by hand from the C++ source:

- Each filter follows its file in `src/filters/`: `invert_color_filter.cpp`, `replace_color_filter.cpp`, `convolution_matrix_filter.cpp`, `color_curve.cpp` with `color_curve_filter.cpp`, and `median_filter.cpp`. Neighbors follow `get_neighboring_pixels` in `src/filters/neighboring_pixels.h`.
- Stock matrices are `data/convmatr.def`, read like `ConvolutionMatrixStock::reloadStock` in `src/app/commands/filters/convolution_matrix_stock.cpp` and `tok_read` in `src/app/util/filetoks.cpp`.
- Selection, cel targets, the background-layer alpha rule and the canvas-sized source follow `FilterManagerImpl` in `src/app/commands/filters/filter_manager_impl.cpp`, `ImagesCollector` in `src/doc/images_collector.cpp` and `cmd::PatchCel`. Default channels come from the `cmd_*.cpp` files in `src/app/commands/filters/`.
- Indexed results go through `RgbMap` (`src/doc/rgbmap.cpp`) with the mask index of `Sprite::rgbMap`.

## Design

The code is in `crates/pixelee-editor/src/filters/`. `Filter` is an enum of the five filters with their settings: `ReplaceColor`, `ConvolutionMatrix` (validated size, center and values, with `stock()` and `parse_stock()`), `ColorCurve` and `Despeckle` (validated size). `Channels` is the named flag type for LibreSprite's channel targets, and `CelTarget` names the four cel targets of LibreSprite's target button.

`Filter::apply` is the pure function. It takes a `FilterSource` (a cel image placed on the canvas, with its palette, RgbMap mask index and fill index), the channels, an area and an optional mask, and returns only the pixels that change, in canvas coordinates. `Filter::apply_to_image` filters a whole image. `filter_preview` and `Document::filter_preview` run the filter on an area of the current cel without editing, for previews. `Session::apply_filter` and `Document::apply_filter` apply a filter to the target cels as one undo step through `Session::apply` and `Sprite::paint_native`.

Replace color takes colors in the sprite's format, so frontends convert picked colors with `Sprite::native_color`. Convolution and despeckle carry their own `TiledMode`; frontends pass the document's tiled mode, as LibreSprite does.

## Filters

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Stock matrices | 39 matrices in file order; auto divisor and bias for positive, zero and negative sums; explicit divisors and biases; default channels add gray with any of r, g, b. | `stock_matrices_follow_convmatr_def` | Covered |
| Stock reader | Comments, CRLF, `+` signs and fractions; the first malformed entry ends the file; invalid matrices are rejected. | `stock_reader_stops_at_the_first_malformed_matrix` | Covered |
| Invert | RGBA and grayscale channels, alpha. | `invert_flips_the_targeted_channels` | Covered |
| Invert indexed | Through the palette and RgbMap; clear entries map to the mask index; the index channel flips the index. | `invert_maps_indexed_colors_through_the_palette` | Covered |
| Replace color | Tolerance; untargeted channels always match and keep their value; grayscale. | `replace_color_matches_within_the_tolerance` | Covered |
| Replace color indexed | Index distance with the index channel; palette colors otherwise. | `replace_color_on_indexed_images` | Covered |
| Convolution | Brightness clamps; negative on grayscale. | `convolution_brightness_and_negative` | Covered |
| Convolution edges | Edges repeat; tiled X wraps. | `convolution_blur_repeats_or_wraps_the_edges` | Covered |
| Convolution alpha | Transparent neighbors drop their factor from the divisor. | `convolution_drops_transparent_neighbors_from_the_divisor` | Covered |
| Neighbor reads | The lagging read column of `get_neighboring_pixels` for windows wider than the canvas. | `convolution_reads_neighbors_like_get_neighboring_pixels` | Covered |
| Convolution indexed | Index channel sums; a zero divisor keeps the pixel; palette colors through the RgbMap. | `convolution_on_indexed_images` | Covered |
| Color curve values | No points, one point, linear interpolation, ends, point order, removal, identity. | `color_curve_values_interpolate_linearly` | Covered |
| Color curve | RGBA and grayscale channels; values clamp to 0..=255. | `color_curve_maps_the_targeted_channels` | Covered |
| Color curve indexed | Index channel; results clamp to the palette size; palette colors. | `color_curve_on_indexed_images_stays_in_the_palette` | Covered |
| Despeckle | Median of a 3x3 and a 3x1 window; size limits. | `despeckle_takes_the_median` | Covered |
| Despeckle tiled | Tiled Y wraps at the top. | `despeckle_wraps_tiled_edges` | Covered |
| Despeckle indexed | Index channel; palette colors. | `despeckle_on_indexed_images` | Covered |
| Whole images | `apply_to_image`. | `apply_to_image_filters_the_whole_image` | Covered |

## Commands

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Selection | The shown selection limits pixels and the reported region; one undo step; redo. | `filters_follow_the_selection_and_undo_in_one_step` | Covered |
| Hidden selection | A hidden selection does not limit the filter. | `hidden_selections_do_not_limit_filters` | Covered |
| Background layers | The alpha channel is left out. | `background_layers_keep_their_alpha` | Covered |
| Cel targets | Current, all frames, all layers and both; one undo step each; frame and all-frames regions. | `cel_targets_choose_frames_and_layers` | Covered |
| Layer checks | Hidden and locked layers are skipped. | `hidden_and_locked_layers_are_skipped` | Covered |
| Linked cels | Filtered once; the link stays; the region covers all frames. | `linked_cels_are_filtered_once` | Covered |
| Canvas source | Pixels around the cel are filtered and grow the cel. | `filters_reach_the_canvas_outside_the_cel` | Covered |
| Previews | A region of the current cel, inside the selection, without editing; the command gives the same pixels. | `previews_run_on_a_region_without_editing` | Covered |
| Indexed sessions | The frame palette and the RgbMap mask. | `indexed_sessions_use_the_frame_palette` | Covered |
| Errors and no-ops | A missing frame is an error; a filter that changes nothing records no step. | `filters_reject_missing_frames_and_report_no_change` | Covered |

## Known differences

- **Indexed pixels outside the cel.** LibreSprite fills the canvas-sized copy with index 0, which `PatchCel` can write back as visible pixels when the transparent index is not 0. The port reads the transparent index there. The result is the same when the transparent index is 0.
- **Trimming.** LibreSprite trims the cel after patching it. The port writes only the changed pixels and does not trim, so a cel whose border becomes transparent keeps its size. Rendered pixels are the same.
- **Median on indexed green.** `MedianFilter::applyToIndexed` reads untargeted green with `pal->getEntry(color)` on a color that is already RGBA. The port uses the green of the pixel's palette entry.
- **Selections off the left edge.** LibreSprite locks mask bits with a width that is too small when the selection starts left of the canvas. The port checks each pixel against the mask.
- **Linked cel positions.** Linked cels share their position in LibreSprite. In the port each linked cel has its own position; the filter uses the position of the cel that holds the pixels.
- **User matrices.** LibreSprite also reads `convmatr.usr` and `convmatr.gen`. The port embeds `convmatr.def`; frontends can add user files with `ConvolutionMatrix::parse_stock`.
- **Replace color input.** LibreSprite converts `app::Color` values with `color_for_layer`. The port takes colors in the sprite's format.
- **Not ported.** The filter dialogs, the color curve editor, live preview drawing, progress and cancelling are frontend work.
