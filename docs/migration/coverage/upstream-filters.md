# Upstream filters coverage

This matrix maps the [P24](../tasks/P24.md) rows of the [upstream feature list](../import-upstream.md) to Rust tests. The tests are in `crates/pixelee-editor/tests/upstream_filters.rs`, with two conversion checks in `crates/pixelee-editor/src/filters/hue_saturation.rs`.

## How the expected values were made

This is a clean-room implementation under the [import rules](../../../MIGRATION.md#import-rules). No Aseprite source was opened and the running application was not available, so nothing here was observed.

- Options, ranges and defaults come from Aseprite's public scripting reference: `app.command.Outline` (`place` is `'inside'` or `'outside'`; `matrix` is `'circle'`, `'square'`, `'horizontal'` or `'vertical'`; `color`; `bgColor`, which defaults to clear on transparent layers and to the top-left pixel on a background layer; `tiledMode`; `channels`), `app.command.HueSaturation` (`mode` is `'hsl'`, the default, or `'hsv'`; `hue` in -180..180; `saturation`, `lightness` or `value`, and `alpha` in -100..100; default channels red, green, blue and gray) and `app.command.BrightnessContrast` (`brightness` and `contrast` in -100..100, default 0; default channels red, green, blue and gray).
- The release notes for 1.2 name the filters and record that HSV was added to Hue/Saturation (1.2.7) and that an addition mode came back to it (1.2.18).
- The integer matrix form for scripts (256 for the top-left neighbor down to 1 for the bottom-right) comes from a public Aseprite community forum post about the Outline command.
- Color values were worked with Python's `colorsys` module and the formulas below, independently of the Rust code. Cases that land on an exact half after rounding were avoided.

## Design

The filters are new variants of `Filter` in `crates/pixelee-editor/src/filters/` and run through the existing engine, so selection, cel targets, linked cels, background-layer alpha, previews (`filter_preview`), the canvas-sized source, indexed output through `RgbMap` and one undo step per command all work as for the LibreSprite filters (see [filters.md](filters.md)).

- `Filter::Outline(Outline)`: `Outline` holds `color` and `background` in the sprite's format (like `ReplaceColor`), `place: OutlinePlace` (`Inside` or `Outside`, default `Outside`), `matrix: OutlineMatrix` and `tiled: TiledMode`. `OutlineMatrix` is the set of the eight neighbors of a 3x3 grid, with `CIRCLE` (the default), `SQUARE`, `HORIZONTAL`, `VERTICAL` and `NONE`, `contains(dx, dy)`, `with(dx, dy, on)` for the individual toggles, and `from_code` and `code` for the scripting integer. `Outline::default_background(sprite, frame, layer)` gives the dialog's starting background. Neighbors are read with the shared `neighbors` helper.
- `Filter::HueSaturation(HueSaturation)`: `HueSaturation::new(model, hue, saturation, lightness, alpha)` clamps each amount to its range, and `with_addition` picks addition mode. `ColorModel` is `Hsl` or `Hsv`.
- `Filter::BrightnessContrast(BrightnessContrast)`: `BrightnessContrast::new(brightness, contrast)` clamps both amounts. Its `map()` is a 256-entry table, which runs through the color curve filter's per-channel code.

## Formulas

**Outline.** A pixel is background when it matches `background`: with a clear background (alpha 0), any pixel with alpha 0 matches; otherwise every channel must be equal; on indexed images the index must be equal. Outside placement paints each background pixel that has a non-background neighbor in the matrix. Inside placement paints each non-background pixel that has a background neighbor in the matrix. Painting writes the outline color into the targeted channels. On indexed images the index channel writes the outline index; otherwise the targeted channels of the outline's palette color replace those of the pixel's palette color, and the result goes through the RgbMap.

**Hue/Saturation.** Colors convert to HSL or HSV with the standard hexcone formulas: hue from the largest channel and the chroma `max - min`; HSL lightness `(max + min) / 2` and saturation `chroma / (1 - |2L - 1|)`; HSV value `max` and saturation `chroma / max`. The hue becomes `(h + hue) mod 360`. For saturation, lightness or value, and alpha, with `a = amount / 100` and `v` in 0..1:

- relative mode (default): `v + (1 - v) * a` when `a >= 0`, `v * (1 + a)` when `a < 0`, so +100 reaches 1 and -100 reaches 0;
- addition mode: `clamp(v + a, 0, 1)`.

Results round to the nearest byte. Grayscale images change only the gray value (by the lightness or value amount, which are the same for grays) and alpha.

**Brightness/Contrast.** For each targeted channel, with `v` in 0..1 and `b`, `c` the amounts divided by 100: brightness first, `v * (1 + b)` when `b < 0` and `v + (1 - v) * b` otherwise; then contrast, `(v - 0.5) * tan((c + 1) * PI / 4) + 0.5`. The result clamps to 0..1 and rounds to the nearest byte. This is the common brightness and contrast curve used by several open-source editors. At contrast 0 the slope is exactly 1; at -100 every value becomes middle gray (128); at +100 it is a threshold, with 0..127 going to 0 and 128..255 going to 255.

## Outline

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Matrix shapes | Outside placement around one pixel with circle, square, horizontal, vertical, none and a single custom neighbor (direction check). | `outline_filter_options` | Covered |
| Placement | Inside placement with circle and square on a block whose center touches the background only diagonally. | `outline_filter_options` | Covered |
| Background | An opaque background matches exactly; a clear background matches any zero-alpha pixel; a background equal to the shape swaps the roles. | `outline_filter_options` | Covered |
| Canvas edges and tiled mode | Edges repeat without tiling, for outside and inside; tiled X and tiled Y wrap. | `outline_edges_repeat_or_wrap` | Covered |
| Matrix toggles | `with`, `contains`, the scripting integer for every value 0..512 (the center is ignored), and the codes of the presets. | `outline_matrix_toggles_and_codes` | Covered |
| Channels and color modes | Untargeted RGBA channels keep their value; grayscale; indexed with the index channel and through the palette and RgbMap; inside on indexed. | `outline_channels_and_color_modes` | Covered |
| Several cels | All frames and all layers in one undo step; the region; the selection limits painted pixels while neighbors outside it still count. | `outline_on_several_cels_in_one_step` | Covered |
| Default background | Clear on transparent layers, the top-left canvas pixel on a background layer, the transparent index on indexed sprites, clear for a missing cel. | `outline_default_background` | Covered |

## Hue/Saturation

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Conversions | RGB to HSL and HSV and back is exact for 8-bit colors on a grid; standard hues of the primaries. | `conversions_round_trip`, `primaries_have_the_standard_hue` (unit tests) | Covered |
| Hue | Shifts of +120, -120, 180 and 60 degrees in both models. | `hue_saturation_filter_options` | Covered |
| Saturation | +50 and -50, relative and addition, in HSL and HSV; -100 in each model. | `hue_saturation_filter_options` | Covered |
| Lightness and value | +100 and -100; +50 in each model; addition mode in each model. | `hue_saturation_filter_options` | Covered |
| Alpha | -50, +50, +100 and -100 relative; ±50 addition; no change without the alpha channel. | `hue_saturation_filter_options` | Covered |
| Zero adjustment | Changes nothing in either model or mode. | `hue_saturation_filter_options` | Covered |
| Channel targets | Red, green, blue and none alone. | `hue_saturation_filter_options` | Covered |
| Clear pixels and clamping | Clear pixels stay; amounts clamp to their ranges; name and default channels. | `hue_saturation_filter_options` | Covered |
| Grayscale and indexed | Gray ignores hue and saturation; lightness, value, addition and alpha on gray; indexed through the palette and RgbMap, with or without the index channel; clear entries stay. | `hue_saturation_on_grayscale_and_indexed` | Covered |

## Brightness/Contrast

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Sliders | Brightness and contrast at -100, -50, 0, +50 and +100, both at +50, and brightness -100 with contrast +100, through `map()` and through the filter. | `brightness_contrast_filter_options` | Covered |
| Zero and clamping | Zero changes nothing; amounts clamp to -100..100; name and default channels. | `brightness_contrast_filter_options` | Covered |
| Channels and color modes | One channel; alpha when targeted; clear pixels stay; grayscale; indexed through the palette and RgbMap, and index values with the index channel, clamped to the palette. | `brightness_contrast_channels_and_color_modes` | Covered |

## Commands

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Cels and undo | Brightness/Contrast and Hue/Saturation on all frames in one undo step; only visible pixels change, so the cel does not grow. | `color_adjustments_apply_to_cels_in_one_step` | Covered |
| Background layers | The alpha slider does nothing on a background layer, and no step is recorded. | `color_adjustments_apply_to_cels_in_one_step` | Covered |

## Assumptions in place of observation

[Behaviour to observe](../import-upstream.md#behaviour-to-observe-in-the-running-application) item 9 could not be observed. Each choice below is the most plausible reading of the public documentation and should be checked against the running application.

1. **Circle matrix.** In a 3x3 grid a circle is the cross of the four edge neighbors, so `circle` uses top, left, right and bottom, and `square` uses all eight.
2. **Horizontal and vertical.** `horizontal` uses the left and right neighbors; `vertical` uses the neighbors above and below.
3. **Placement.** Outside paints background pixels next to the shape; inside paints the shape's own pixels next to the background. Each pixel reads the unfiltered image, so the outline is one pixel wide.
4. **Background match.** A clear background matches every zero-alpha pixel whatever its RGB. Forum reports suggest Aseprite compares the RGB of clear pixels too; that was treated as a bug and not reproduced.
5. **Canvas edges.** Without tiled mode, pixels beyond the canvas repeat the edge, as in the other neighbor filters, so an inside outline does not run along the canvas edge.
6. **Matrix code.** The scripting integer ignores the center bit (16).
7. **Default matrix and placement.** The reference gives no defaults; `circle` and `outside` were chosen.
8. **Addition mode.** The release notes say only that addition mode came back. Relative mode is the default and moves a share of the way to the limit; addition mode adds the amount as a share of the full range and clamps.
9. **Alpha slider.** It changes alpha only when the alpha channel is targeted, like every other channel, although the default channels leave alpha out. A dialog should turn the alpha channel on when the user moves the alpha slider.
10. **Gray pixels.** Hue and saturation do not change grayscale images.
11. **Index channel.** Hue/Saturation always works on palette colors, since an index has no hue. Brightness/Contrast follows the color curve filter: with the index channel it changes index values, clamped to the palette.
12. **Clear pixels.** Hue/Saturation and Brightness/Contrast leave fully clear pixels alone (alpha 0, or a clear palette entry), so they do not grow a cel over the clear canvas.
13. **Brightness/Contrast formula.** The docs give no formula; the common brightness and contrast curve above was chosen. Brightness applies before contrast.

## Left for frontends

The Outline, Hue/Saturation and Brightness/Contrast dialogs: sliders that preview with `filter_preview` and commit once on release or OK, the 3x3 matrix toggles, the place and matrix choices, color pickers converted with `Sprite::native_color`, the starting background from `Outline::default_background`, the tiled mode from the document preference, and menu entries. Scripting access (P35) can map the reference's parameters onto these types, with `OutlineMatrix::from_code` for integer matrices.
