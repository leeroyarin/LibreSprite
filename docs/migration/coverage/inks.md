# Ink coverage

This matrix maps the [E02](../tasks/E02.md) acceptance to Rust tests. Core tests are in `crates/pixelee-core/tests/ink.rs` and editor tests in `crates/pixelee-editor/tests/ink.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected pixels were worked by hand from the C++ source:

- Per-pixel inks follow `src/app/tools/ink_processing.h`, and their setup follows `src/app/tools/inks.h`.
- Blenders follow `rgba_blender_normal`, `rgba_blender_merge` and the grayscale versions in `src/doc/blend_funcs.cpp`, with `MUL_UN8` from `src/doc/blend_internals.h`. `MUL_UN8` uses shifts, so negative steps round down; the tests check this.
- Indexed results go through `RgbMap` (`src/doc/rgbmap.cpp`) and `Palette::findBestfit` and `findExactMatch` (`src/doc/palette.cpp`).
- The choice of ink for each ink option and button follows `ActiveToolManager::activeInk` in `src/app/tools/active_tool.cpp`, the opacity rule in `src/app/ui/editor/tool_loop_impl.cpp`, and the shade remap in `src/app/ui/context_bar.cpp`.
- Colors become the layer format like `color_utils::color_for_target_mask`: grayscale uses the HSV value, and indexed uses the first exact palette match or else the best fit.
- Tool IDs, keys, brush sizes and trace policies come from `data/gui.xml`; the default colors and opacity come from `data/pref.xml`.

## Design

`pixelee_core::ink` computes the new value of each painted pixel. `Sprite::ink_pixels` reads a sprite and returns the values, and `Sprite::paint_native` writes them; `Sprite::paint` now shares the same writer.

Tools send `Command::Paint` with an `InkPaint` and an `InkSource`. The session reads the source pixels from the gesture start (`InkSource::Start`) or from the current sprite (`InkSource::Current`). This matches LibreSprite's trace policies: the accumulate and last policies read the gesture start, so a stroke does not build up over itself, and the overlap policy reads the last step.

| Tool | Policy | Source |
| --- | --- | --- |
| Pencil, eraser, blur, contour, paint bucket | Accumulate | Gesture start |
| Line, curve, rectangles, ellipses, polygon | Last | Gesture start |
| Spray, jumble | Overlap | Current |

Painting tools have `ink()` and `set_ink()` with an `InkOptions` (ink option and opacity; LibreSprite's defaults are the simple ink at 255). The document has `set_background_color`, `set_button` and `set_shade`. The background color starts black, as in `data/pref.xml`.

## Ink option to ink

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Simple | Opaque colors are copied; translucent colors blend at full opacity; a fully transparent color is copied; the tool opacity is ignored. | `the_simple_ink_copies_opaque_colors_and_blends_others` | Covered |
| Alpha compositing | Blends with the tool opacity; an opaque color at 255 is copied. | `opacity_applies_to_alpha_compositing_and_lock_alpha_only` | Covered |
| Copy color and alpha | Writes the color with its alpha whatever the opacity. | `opacity_applies_to_alpha_compositing_and_lock_alpha_only` | Covered |
| Lock alpha | Blends and keeps the pixel alpha. | `opacity_applies_to_alpha_compositing_and_lock_alpha_only` | Covered |
| Shading | The primary button steps back and the secondary button forward, through the palette or the shade; once per stroke. | `the_shading_ink_steps_along_the_shade` | Covered |
| Buttons | The secondary button swaps the foreground and background colors. | `the_secondary_button_paints_the_background_color` | Covered |
| Trace policies | A stroke does not build up over itself; shapes redraw from the gesture start; the spray builds up. | `a_stroke_does_not_build_up_over_itself`, `shapes_and_the_bucket_paint_with_their_ink`, `the_spray_builds_up_over_itself` | Covered |

## Pixel inks

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Copy | Background layers stay opaque. | `copy_ink_writes_the_color_and_keeps_background_layers_opaque` | Covered |
| Transparent | Opaque, translucent and transparent backdrops; opacity times alpha. | `transparent_ink_blends_like_the_normal_blender` | Covered |
| Merge | Half and full erase; every channel moves; negative rounding. | `merge_ink_rounds_negative_steps_like_libresprite` | Covered |
| Lock alpha | Keeps alpha, including zero. | `lock_alpha_keeps_each_pixel_alpha` | Covered |
| Replace | Equal color channels with any alpha match; a transparent color matches transparent pixels; other pixels are left alone. | `replace_ink_merges_only_matching_pixels` | Covered |
| Blur | Averages opaque neighbours, alpha over nine; the edge repeats; no opaque neighbour keeps the pixel. | `blur_averages_opaque_neighbours_and_clamps_at_the_edge` | Covered |
| Jumble | Reads against the pointer movement, clamped to the canvas. | `jumble_picks_against_the_pointer_movement` | Covered |
| Shading | Palette steps and wrap, ramp steps, colors outside the palette. | `shading_steps_through_the_palette_or_the_ramp` | Covered |
| Indexed | Blends palette entries and maps back; the transparent index; lock alpha; erase; replace; shading wrap. | `indexed_inks_blend_palette_entries_and_map_back` | Covered |
| Grayscale | HSV value of the color; blends. | `grayscale_inks_use_the_hsv_value` | Covered |
| Palette search | Exact match skips the mask; best fit weights and the mask. | `palette_search_follows_libresprite` | Covered |
| Writing values | Grows the cel; unchanged values and transparent values outside the cel do nothing. | `paint_native_writes_values_and_grows_the_cel` | Covered |

## Eraser, blur and jumble tools

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Erase | Clears transparent layers; merges below full opacity. | `the_eraser_clears_transparent_layers` | Covered |
| Erase a background | Paints the background color, made opaque; blends below full opacity. | `the_eraser_paints_the_background_color_on_background_layers` | Covered |
| Replace foreground with background | The eraser's secondary button, as in LibreSprite. | `the_eraser_secondary_button_replaces_foreground_with_background` | Covered |
| Replace background with foreground | `Brush::set_replace`; merges below full opacity. | `the_eraser_can_replace_background_with_foreground` | Covered |
| Blur and jumble tools | IDs, the R key, 16-pixel brushes, toolbox order. | `blur_and_jumble_are_effect_tools` | Covered |
| Blur tool | Reads the gesture start. | `the_blur_tool_averages_the_pixels_at_the_gesture_start` | Covered |
| Jumble tool | Moves pixels against the pointer; a uniform canvas does not change. | `the_jumble_tool_moves_pixels_against_the_pointer` | Covered |

## Known differences

- **Random numbers.** The jumble ink uses a seeded generator instead of C's `rand`, so its choices differ from LibreSprite's while following the same rule.
- **Transparent indexed colors.** On transparent layers a color without alpha becomes the transparent index directly. LibreSprite first looks for an exact palette match, which only differs for palettes with transparent entries.
- **Grayscale shading.** Without a shade, LibreSprite wraps grayscale shading at 255 and reads past the palette end; the port reads such entries as transparent black.
- **Color conversion outside inks.** Painting tools now convert colors like LibreSprite: the HSV value for grayscale, and the exact match or best fit for indexed. `Sprite::paint`, which other code still uses, keeps its earlier rules: luma for grayscale and the nearest opaque entry for indexed.
- **Image brushes and tiled mode.** The image-brush ink belongs to [E15](../tasks/E15.md), and wrapping at the canvas edge belongs to [E04](../tasks/E04.md).
- **Context bar.** Ink, opacity and shade controls are frontend work ([U02](../tasks/U02.md)).
