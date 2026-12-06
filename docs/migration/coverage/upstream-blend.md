# Addition, Subtract and Divide blend mode coverage

This matrix maps the [P07](../tasks/P07.md) acceptance to Rust tests. The tests are in `crates/pixelee-core/tests/upstream_blend.rs` and go through `Sprite::render`. The task rows are in the [upstream acceptance matrix](import-upstream.md#p07--addition-subtract-and-divide).

## How the expected values were made

This is a clean-room implementation under the [import rules](../../../MIGRATION.md#import-rules). No Aseprite source was read, and the running application was not observed.

- The modes and their file values come from the [upstream feature list](../import-upstream.md) row "Blend modes Addition, Subtract and Divide", which cites the Aseprite 1.2 release notes and the public ASE specification: layer blend values 16 (Addition), 17 (Subtract) and 18 (Divide).
- The per-channel results use the standard formulas below, worked out by hand for each case.
- Opacity, source alpha and compositing reuse the code the existing modes share in `crates/pixelee-core/src/blend.rs`, which follows LibreSprite's `src/doc/blend_funcs.cpp` (GPL reference). Each mode computes a new source color, and then the normal blender mixes it in: `alpha = multiply(source alpha, opacity)`, `out alpha = b + alpha - multiply(b, alpha)`, and each channel `b + (r - b) * alpha / out alpha`, with `multiply(a, b) = (a * b + 127) / 255`.

## Formulas

`b` is the bottom (backdrop) channel and `s` is the top (source) channel, both 0 to 255.

| Mode | ASE value | Name | Result |
| --- | --- | --- | --- |
| Addition | 16 | `addition` | `min(b + s, 255)` |
| Subtract | 17 | `subtract` | `max(b - s, 0)` |
| Divide | 18 | `divide` | `0` when `b = 0`; `255` when `b >= s`; otherwise `(b * 255 + s / 2) / s` |

Division by zero in Divide: `s = 0` gives 255 when `b > 0` and 0 when `b = 0`. This treats black as dividing to white, as the ratio grows without bound, and keeps a black bottom black, which also matches how Color Dodge treats a black bottom. The `b >= s` branch covers every ratio of 1 or more, so the division only runs when `0 < b < s`. It rounds to the nearest value like LibreSprite's `DIV_UN8`.

## Matrix

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Formulas | Addition below and at the clamp (100+50, 200+100, 255+255, 0+0). | `blend_addition_subtract_divide_values` | Covered |
| Formulas | Subtract above and at the clamp (200-100, 50-100, 100-100, 255-0). | `blend_addition_subtract_divide_values` | Covered |
| Formulas | Divide with rounding (100/200, 60/200, 1/255), ratio of 1 or more (200/100, 128/128), black bottom (0/50), division by zero (100/0, 0/0). | `blend_addition_subtract_divide_values` | Covered |
| Formulas | Each channel is blended on its own. | `blend_addition_subtract_divide_values` | Covered |
| Names | `addition`, `subtract` and `divide`, as `BlendMode::name` reports them. | `blend_new_modes_have_names` | Covered |
| Opacity | Each mode at full opacity, with layer opacity 128, with layer and cel opacity 128, and with layer opacity 0. | `blend_new_modes_with_opacity` | Covered |
| Opacity | Cel opacity alone; source alpha 128. | `blend_new_modes_with_opacity` | Covered |
| Transparency | A transparent source pixel leaves the bottom unchanged in each mode. | `blend_new_modes_with_opacity` | Covered |
| Transparency | Each mode over a transparent bottom; over a half-transparent bottom. | `blend_new_modes_with_opacity` | Covered |
| Background | Each mode over a background layer; a background layer ignores its own mode. | `blend_new_modes_over_a_background_layer` | Covered |
| Non-RGB | Grayscale: each mode on the value, with alpha kept. | `blend_new_modes_in_grayscale_and_indexed_sprites` | Covered |
| Non-RGB | Indexed: each mode on the palette colors; the transparent index leaves the bottom unchanged. | `blend_new_modes_in_grayscale_and_indexed_sprites` | Covered |
| File | Blend values 16, 17 and 18 round-trip through the ASE codec. | `blend_new_modes_round_trip` | Awaiting the codec change: `ASE_BLEND_MODES` in `crates/pixelee-codecs/src/ase.rs` still stops at 15, so the writer rejects the new modes and the reader rejects values 16 to 18. |

## Assumptions

The running application was not observed, so these points follow the formulas and the existing Rust and LibreSprite structure. Each should be checked against Aseprite before the task is closed.

1. Divide by zero gives 255 for a non-black bottom and 0 for a black bottom, and Divide rounds to the nearest value.
2. Over a fully transparent bottom, the mode is applied against the bottom's stored color (black in a render), as all existing modes are, and the source alpha is kept. So Addition shows the source color, while Subtract and Divide give black at the source alpha. The W3C compositing model would instead show the source color unchanged.
3. Over a partly transparent bottom, the mode result is mixed with the existing normal blender, as for the existing modes.
4. Grayscale sprites apply the same per-channel formula to the gray value, because rendering widens gray to RGB before blending.
5. Indexed sprites blend the palette colors as RGB during rendering, as the existing modes do. Merging an indexed layer down copies indices and ignores every blend mode, including these.
6. The names `addition`, `subtract` and `divide` follow the lowercase spelling of the existing names, which the sprite sheet JSON exports as `blendMode`.
