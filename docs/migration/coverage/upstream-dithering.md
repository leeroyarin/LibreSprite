# Dithering in color-mode conversion coverage

This matrix maps the [P23](../tasks/P23.md) acceptance to Rust tests. The core tests are in `crates/pixelee-core/tests/upstream_dithering.rs` and the CLI tests in `crates/pixelee-studio/tests/upstream_dithering_cli.rs`. The task rows are in the [upstream acceptance matrix](import-upstream.md) under "Conversion dithering" and "Conversion CLI". The existing None and Ordered conversions of [E10](../tasks/E10.md) are covered in [color-mode.md](color-mode.md) and keep their results.

## How the expected values were made

This is a clean-room implementation under the [import rules](../../../MIGRATION.md#import-rules). No Aseprite source was read, no Aseprite asset was copied, and the running application was not observed. The sources are:

- The [upstream feature list](../import-upstream.md) row "Dithering in color-mode conversion": none, ordered with each matrix, old, Floyd-Steinberg, the dithering factor, matching criteria and preview.
- The [CLI documentation](https://www.aseprite.org/docs/cli/): `--color-mode` takes `rgb`, `grayscale` or `indexed` and "changes the color mode to the given MODE of all previously opened sprites"; `--dithering-algorithm` takes `none`, `ordered` or `old`; `--dithering-matrix` takes `bayer8x8`, `bayer4x4`, `bayer2x2` or the id of a matrix from an installed extension; both "affect the RGB → Indexed conversion". Its example is `-b rgb-sprite.ase --dithering-algorithm ordered --dithering-matrix bayer8x8 --color-mode indexed --save-as idx-output.png`.
- The [scripting API reference for `ChangePixelFormat`](https://www.aseprite.org/api/command/ChangePixelFormat): `dithering` is `ordered`, `old` or `error-diffusion`; `dithering-matrix` is a Bayer name or "a matrix ID from any extension"; `toGray` is `luma`, `hsv` or `hsl`; `fitCriteria` is `rgb`, `linearizedRGB`, `ciexyz`, `cielab` or `default`; `rgbmap` is `octree`, `rgb5a3` or `default`.
- The [1.2 release notes](https://aseprite.org/release-notes/12/): v1.2.10 "Added Floyd-Steinberg dithering to convert RGBA images to Indexed", and v1.2-beta10 "Better Color Mode conversion UI with Preview". The [current release notes](https://www.aseprite.org/release-notes/): v1.3.9 "New criterias to match similar RGB colors with color palette entries" and v1.3.14-beta1 "Added `fitCriteria` parameter".
- Standard algorithms: Bayer ordered dithering, two-color mixing for ordered dithering with an arbitrary palette, Floyd and Steinberg's error diffusion weights (7, 3, 5, 1)/16, the sRGB transfer function, the sRGB to CIE XYZ (D65) matrix and CIE 1976 L\*a\*b\*.
- LibreSprite's GPL `src/render/ordered_dither.h` for the "old" algorithm, already ported by E10.

Expected values in the tests were worked by hand from the formulas below. The fit-criteria distances were computed with a separate script from the same formulas.

## Design

`pixelee_core::quantize` gains, all additive:

- `DitheringAlgorithm` (`None`, `Ordered`, `Old`, `ErrorDiffusion`) with `name` and `from_name` for `none`, `ordered`, `old` and `error-diffusion`.
- `DitheringMatrix`: `new(width, height, values)` for a custom matrix given row by row (how extension matrices would arrive), `bayer(size)` for any power of two from 2 to 256, `named` for `bayer8x8`, `bayer4x4` and `bayer2x2`, and `value(x, y)` repeated over the image. The default is `bayer8x8`.
- `DitheringOptions`: algorithm, matrix and factor (0 to 100, default 100), with private fields and `with_factor` rejecting values over 100. `From<Dithering>` maps `Dithering::Ordered` to `Old` with `bayer8x8` at 100.
- `FitCriteria` (`Default`, `Rgb`, `LinearizedRgb`, `CieXyz`, `CieLab`) and `ToGray` (`Luma`, `Hsv`, `Hsl`), with the scripting API names.
- `ColorModeOptions` collecting dithering, fit criteria and gray method; `convert_pixel_format_with` and `Sprite::set_color_mode_with`. The old `convert_pixel_format` and `Sprite::set_color_mode` call them with `Dithering` converted.

`pixelee_editor` gains `Session::set_color_mode_with` and `Document::set_color_mode_with`, one undo step like `set_color_mode`.

The batch CLI gains `--color-mode`, `--dithering-algorithm` and `--dithering-matrix`.

## Algorithms

Dithering only applies to RGBA images converted to indexed, as in LibreSprite and as the CLI documentation says ("RGB → Indexed"). A factor of 0, or the `none` algorithm, takes the plain conversion. The closest entry comes from the fit criteria below; the transparent index is never a match for a color. The matrix value at image pixel `(x, y)` is `value(x, y)`, and `max` is the largest value of the matrix.

- **None.** Each pixel takes its closest entry (LibreSprite's conversion).
- **Old.** LibreSprite's `OrderedDither`: `p1` is the closest entry, `p2` the closest entry to the mirrored color `2c - p1`. With `d = dist(p1, c)` and `m = dist(p1, p2)`, where `dist` weights the squared channel differences by 21, 71, 7 and 1, the ratio is `q = 64 * d / m` in integers, and the pixel takes `p2` when `q * factor * (max + 1) > value * 64 * 100`. With `bayer8x8` (max 63) and factor 100 this is LibreSprite's `q > value`, so the results match. Other matrices scale their value to the same 0 to 64 range.
- **Ordered.** Two-color mixing. `p1` is the closest entry. For every other entry `e` the color is projected on the segment `p1 → e` with the same weights: `t = clamp(dot(c - p1, e - p1) / dot(e - p1, e - p1), 0, 1)`. The second entry `p2` is the one whose mix `p1 + t (e - p1)` leaves the smallest weighted error; ties go to the shorter segment, then to the lower index; entries with `t = 0` are skipped. The pixel takes `p2` when `t * factor / 100 > (value + 0.5) / (max + 1)`, computed exactly in integers. A flat color therefore shows `p2` on about a share `t` of the pixels, for any matrix. Transparent pixels become the transparent index.
- **Error diffusion.** Floyd-Steinberg from left to right on each row, top to bottom. Each pixel's carried error is added to R, G and B (rounded half up from 1/1600 steps and clamped to 0 to 255), the closest entry is taken, and the error `(adjusted - entry) * factor / 100` goes 7/16 right, 3/16 down left, 5/16 down and 1/16 down right. Error past the image edge is dropped. Alpha is not diffused. Transparent pixels become the transparent index and neither take nor give error. The matrix is not used.

Fit criteria (for any image converted to indexed):

- **Default.** LibreSprite's `RgbMap` (5 bits per color channel and 3 bits of alpha, which is what the API calls `rgb5a3`) with `Palette::findBestfit`. Unchanged from E10.
- **Rgb, LinearizedRgb, CieXyz, CieLab.** The entry with the smallest Euclidean distance of the exact color, ties to the lowest index. Points are sRGB 0 to 255 with alpha 0 to 255; linear RGB 0 to 1 (sRGB transfer function inverted) with alpha 0 to 1; CIE XYZ from linear sRGB with the D65 matrix and alpha 0 to 1; CIE L\*a\*b\* from that XYZ with white (0.95047, 1, 1.08883) and alpha 0 to 100. Fully transparent colors give the transparent index when there is one, like `findBestfit`.

Gray methods (for any image converted to grayscale): `Luma` is LibreSprite's `rgba_luma`, unchanged; `Hsv` is the largest channel; `Hsl` is `(max + min) / 2` rounded half up. Alpha is kept and the transparent index of indexed images stays clear.

## CLI

| Flag | Values | Effect |
| --- | --- | --- |
| `--color-mode MODE` | `rgb`, `grayscale`, `indexed` | Converts every sprite opened before it, as one undo step each, with the dithering options set so far. |
| `--dithering-algorithm ALGORITHM` | `none` (default), `ordered`, `old`, `error-diffusion` | Sets the algorithm for later `--color-mode` conversions. |
| `--dithering-matrix MATRIX` | `bayer8x8` (default), `bayer4x4`, `bayer2x2` | Sets the matrix for later `--color-mode` conversions. |

Each value also works as `--flag=value`. Other values fail with an error naming the accepted values, and a missing value fails with "requires a value". The CLI uses factor 100 and the default fit criteria and gray method.

## Matrix

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| None | Gray 64 over black and white becomes black everywhere. | `color_mode_conversion_dithering_options` | Covered |
| Ordered | `bayer8x8`, `bayer4x4` and `bayer2x2`: gray 64 is white exactly where the matrix value is below 16, 4 and 1, a quarter of the pixels each. | `color_mode_conversion_dithering_options` | Covered |
| Ordered | Factor 50 halves the share (values below 8 of 64). | `color_mode_conversion_dithering_options` | Covered |
| Ordered | A custom 3x1 matrix repeats over the image. | `color_mode_conversion_dithering_options` | Covered |
| Old | `bayer8x8` at factor 100 equals `Dithering::Ordered` (LibreSprite). | `color_mode_conversion_dithering_options` | Covered |
| Old | `bayer4x4` and `bayer2x2` scale the matrix; factor 50; a custom matrix. | `color_mode_conversion_dithering_options` | Covered |
| Error diffusion | A 2x2 image worked by hand at factor 100 and 50; the matrix has no effect. | `color_mode_conversion_dithering_options` | Covered |
| Factor | 0 equals no dithering for every algorithm. | `color_mode_conversion_dithering_options` | Covered |
| Determinism | Repeated conversions give the same pixels for each algorithm. | `color_mode_conversion_dithering_options` | Covered |
| Transparency | Ordered and error diffusion keep transparent pixels at the transparent index and never pick it for colors. | `color_mode_conversion_dithering_options` | Covered |
| Sources | Grayscale sources are not dithered. | `color_mode_conversion_dithering_options` | Covered |
| Whole sprite | `Sprite::set_color_mode_with` converts every cel with the options; the same mode is no change. | `whole_sprite_conversion_uses_the_dithering_options` | Covered |
| Options | Matrix names and sizes, invalid sizes and value counts, factor over 100, algorithm, criteria and gray names. | `dithering_option_values_are_validated` | Covered |
| Fit criteria | Each criterion picks a different entry for one color; the mask entry is skipped; grayscale sources and dithering use the criterion. | `fit_criteria_choose_the_closest_entry_in_their_space` | Covered |
| Gray methods | Luma, HSV value and HSL lightness, from RGBA and from indexed with the transparent index. | `to_gray_methods_use_luma_value_or_lightness` | Covered |
| CLI | The documented example order; every algorithm and matrix, with the defaults and `--flag=value`. Results equal the core conversion. | `cli_color_mode_and_dithering_flags` | Covered |
| CLI | Options after `--color-mode` do not change it; it converts every sprite opened before it; `grayscale` and `rgb`. | `cli_color_mode_and_dithering_flags` | Covered |
| CLI | Invalid and missing values for each flag; a sprite without a palette fails to become indexed and saves nothing; `--help` lists the flags. | `cli_color_mode_and_dithering_flags` | Covered |

## Assumptions

The running application was not observed, so these stand in for observation. The task record should note any that observation later changes.

- **What "old" is.** The docs name `old` but do not describe it. LibreSprite's ordered dithering is taken as Aseprite's "old" algorithm, since LibreSprite forked before Aseprite added its newer one. LibreSprite's results are kept unchanged under `Old` with `bayer8x8`.
- **What "ordered" computes.** The docs do not give the formula. Two-color mixing (above) is a standard method for ordered dithering with an arbitrary palette. Results will not match Aseprite's pixel for pixel.
- **Matrix orientation.** Bayer matrices keep LibreSprite's order, where the first index is x. Custom matrices are row by row from the top, so `value(x, y)` reads row `y`.
- **Matrix scaling.** Thresholds are relative to the matrix's largest value, so a custom matrix may use any range.
- **Dithering factor.** The inventory names a dithering factor without a range or formula. It is a percentage that scales the mixing share (ordered), the error ratio (old) or the diffused error (error diffusion). 0 is no dithering; 100 is full strength and the default.
- **Error diffusion details.** No serpentine scan, RGB only, error dropped at edges and at transparent pixels, and integer rounding half up.
- **CLI algorithm names.** The CLI docs list `none`, `ordered` and `old`. The CLI also accepts `error-diffusion`, the scripting API name, so Floyd-Steinberg is reachable from batch mode.
- **CLI defaults and order.** The docs give no defaults. Without the flags the algorithm is `none` and the matrix `bayer8x8`. The docs only show the dithering flags before `--color-mode`, and `--color-mode` acts on "previously opened sprites", so the flags set state for every later `--color-mode`, and a `--color-mode` uses the state set before it. They stay set for later sprites.
- **Extension matrix ids.** There is no extension registry yet ([P34](../tasks/P34.md)), so the CLI rejects any name but the three Bayer matrices. `DitheringMatrix::new` is the entry point for extension matrices.
- **Fit criteria.** The docs name the criteria without formulas. Each is a Euclidean distance in its space, with alpha as an extra coordinate scaled to the space's range; CIE L\*a\*b\* uses CIE76. `default` stays LibreSprite's `RgbMap`. The new criteria match the exact color rather than a 5-bit reduction. They use floating point, which is deterministic on one platform; ties at the last bit across platforms are possible in theory.
- **Gray methods.** `hsv` is the HSV value and `hsl` the HSL lightness, rounded half up.
- **Missing palette.** As in E10, a sprite without a palette cannot become indexed, from the CLI too. Whether Aseprite makes a palette first in batch mode is not known.

## Not covered here

- **`rgbmap`.** The API lists `octree`, `rgb5a3` and `default`. The port always uses LibreSprite's `RgbMap`, which is the 5-bit RGB and 3-bit alpha map; no octree is implemented, and no option selects one.
- **Preview and dialog.** The conversion dialog with its preview (v1.2-beta10), its algorithm, matrix, factor, criteria and gray choices, and saving them as preferences belong to the frontend. The frontend can preview with `convert_pixel_format_with` on the current frame's images and commit with `Document::set_color_mode_with`.
- **Scripting.** `app.command.ChangePixelFormat` parameters are not wired to these options.
