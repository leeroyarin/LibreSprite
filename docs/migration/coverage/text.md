# Paste text coverage

This matrix maps the [E14](../tasks/E14.md) acceptance to Rust tests. Editor tests are in `crates/pixelee-editor/tests/text.rs`; the kerning scale, blending and rasterizer cases are unit tests in `crates/pixelee-editor/src/commands/text.rs`.

## How the expected values were made

No LibreSprite binary is available for this task, and none was downloaded or run. Expected values were worked by hand from the C++ source and the font tables:

- The command follows `src/app/commands/cmd_paste_text.cpp`: the size clamp to 1–999, the text tool defaults in `data/pref.xml` (size 12, antialias off), the conversion to the sprite format in `renderTextImage`, and `Editor::pasteImage` for placement.
- Rendering follows `render_text` in `src/app/util/freetype_utils.cpp` and the FreeType wrapper in `src/ft/face.h` and `src/ft/lib.h`: `height()`, `descender()`, `forEachGlyph` (glyph lookup, kerning, `offsetY`, the advance) and `calcTextBounds`. Pixel blending follows `MUL_UN8` and `rgba_blender_normal` in `src/doc/blend_funcs.cpp`; `gfx::Rect::createUnion` and the clipping in `doc::put_pixel` decide the image bounds.
- FreeType behaviour that the wrapper depends on was taken from FreeType's documented rules: `FT_Set_Pixel_Sizes`, hinted metrics rounded to whole pixels, the bitmap box of the normal renderer, `FT_Get_Kerning` with `FT_KERNING_DEFAULT` (26.6 scaling, the reduction below 25 pixels per em, rounding), and the SFNT `ascender`, `descender` and `height` fields.
- Font numbers come from `data/fonts/font.ttf` (Noto Sans), read from its `head`, `hhea`, `OS/2`, `cmap`, `hmtx` and `glyf` tables: 1000 units per em, ascender 1069, descender -293, no line gap, no `kern` table, and no glyph instructions. For example, at 100 pixels per em the baseline is `int(136.2) - 1 + int(-29.3) = 106`, and "H" (x 97–643, y 0–714, advance 741) gives a 74 by 72 image.

Glyph pixels were not compared with FreeType. The tests check properties instead: sizes from the metrics, opaque and clear pixels at known places inside and outside the strokes, and the alpha ranges of each mode.

## Design

`commands::text` has `TextOptions` (text, size, antialias, color; `Default` gives LibreSprite's preferences), `render_text` and `Document::paste_text`.

`render_text(font: &[u8], options)` returns an RGBA `Image`. The font comes in as bytes, so the editor reads no files and still builds for `wasm32-unknown-unknown`. `skrifa` 0.49 (MIT OR Apache-2.0, with only its `std` feature) reads the character map, the metrics and unhinted glyph outlines; the first face of a collection is used, like FreeType's face index 0. The module rasterizes the outlines itself:

- Outline points are rounded to 1/64 pixel, like FreeType's 26.6 coordinates. Curves are flattened to lines within about 1/40 pixel.
- The bitmap box is the control box grown to whole pixels. The bearings and the rounded advance place it, as with FreeType's hinted metrics.
- With antialias on, each pixel's alpha is its covered area with nonzero winding, from signed areas accumulated along each row.
- With antialias off, a pixel is on when its center is inside the outline. Where a part thinner than a pixel passes between centers, along a row or a column, the pixel nearest its middle is turned on, like FreeType's smart dropout control.
- Legacy `kern` format 0 pairs are applied like `FT_Get_Kerning`; `GPOS` kerning is not, as in LibreSprite.

`Document::paste_text` renders first, so a failure changes nothing, then pastes through `Document::paste_from` with a `MemoryClipboard` holding `ClipboardImage::from_rgba`. The text therefore takes the sprite's format with `Sprite::import_image`, goes in the middle of the view, becomes the selection and is one undo step, exactly like a host image paste.

## Rendering

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Image bounds | Width from the bearing of the first glyph to the advance of the last; height from the highest top to the lowest bottom; repeated glyphs; descenders | `the_image_follows_the_font_metrics` | Covered |
| Glyphs without pixels | Leading and trailing spaces are trimmed; overhangs past the last advance are cut off | `spaces_and_overhangs_do_not_widen_the_image` | Covered |
| Errors | Empty or blank text ("there is no text"); bytes that are not a font and a truncated font ("error loading font face") | `empty_text_and_unreadable_fonts_fail` | Covered |
| Antialias off | Only the color or transparent black; opaque and clear pixels inside and outside the strokes | `antialias_off_gives_only_opaque_or_transparent_pixels`, `antialias_on_gives_partial_alpha` | Covered |
| Antialias on | Partial alpha at edges (a 30% covered column, a 40% covered row); full alpha inside strokes | `antialias_on_gives_partial_alpha` | Covered |
| Color | The color alpha scales glyph alpha with `MUL_UN8` | `the_color_alpha_scales_the_glyph_alpha` | Covered |
| Size | Clamped to 1–999; larger sizes give larger images | `sizes_are_clamped_like_libresprite` | Covered |
| Missing characters | Draw the font's missing glyph | `missing_characters_draw_the_missing_glyph` | Covered |
| Kerning | 26.6 scale, reduction below 25 pixels per em, rounding | `kerning_scales_like_freetype` (unit) | Covered |
| Blending | `MUL_UN8` and `rgba_blender_normal` | `blending_matches_libresprite` (unit) | Covered |
| Rasterizer | Exact coverage of pixel-aligned shapes and half pixels; center sampling; dropout control | `coverage_fills_pixel_aligned_shapes_exactly`, `monochrome_samples_pixel_centers_with_dropout_control` (unit) | Covered |
| Kerning pairs from a font | A font with a `kern` table | — | Not covered: the repository font has none |

## Pasting

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Placement | The middle of the canvas, or of the view set with `set_view`; the text becomes the selection | `paste_text_is_one_undo_step_in_the_middle_of_the_view` | Covered |
| Undo | One undo step that advances the revision; undo restores the layer and the selection | `paste_text_is_one_undo_step_in_the_middle_of_the_view` | Covered |
| Failures | A bad font or blank text returns an error without an undo step or a revision change | `failed_text_changes_nothing` | Covered |
| Indexed sprites | The color maps to its palette index; clear pixels become the transparent index and are not dropped | `text_takes_the_indexed_format` | Covered |
| Grayscale sprites | Opaque and partly covered pixels keep their alpha | `text_takes_the_grayscale_format` | Covered |

## Known differences

- **Glyph pixels.** The port rasterizes outlines itself, so antialiased alpha can differ from FreeType's by small amounts, and monochrome pixels can differ where an edge passes close to a pixel center. Dropout control is simplified: stubs are not excluded, and the font's `SCANCTRL` and `SCANTYPE` settings are not read.
- **Hinting.** Outlines are drawn unhinted. FreeType runs the TrueType bytecode interpreter or the autohinter. The repository font has no glyph instructions, so FreeType leaves its outlines unchanged; fonts with instructions can look different, mostly at small sizes.
- **Monochrome placement.** FreeType 2.10 and later round the monochrome bitmap box to pixel centers, while LibreSprite places every bitmap by the floor and ceiling metrics. With that FreeType, some monochrome glyphs in LibreSprite sit one pixel left of or above the port's. The port uses the same box in both modes.
- **Embedded bitmaps and color fonts.** FreeType draws embedded bitmap strikes when one matches the size. The port draws only outlines, so a font with bitmaps only reports "there is no text". Variable fonts use their default instance in both.
- **Headless stamping.** With `text` and `font` parameters, LibreSprite's `stampText` copies the image into the active cel at `(width - image width) / 2`, replacing pixels and leaving the selection alone. The port has only the paste path, which centers at `width / 2 - image width / 2`, blends, and selects the text. A CLI or script frontend that needs stamping must add it.
- **Moving pixels.** LibreSprite pastes into moving pixels. Paste still drops the image at once, as described in [clipboard.md](clipboard.md).
- **Frontend work.** The Insert Text dialog, the font file picker and system font list (`list_system_fonts`, `FontPopup`), loading `data/fonts/font.ttf` (OFL-1.1, read from disk, not compiled in), remembering the last text, saving the text tool preferences, and showing render errors belong to the frontend.
