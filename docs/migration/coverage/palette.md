# Palette command coverage

This matrix maps the [E11](../tasks/E11.md) acceptance to Rust tests. All tests are in `crates/pixelee-editor/tests/palette.rs`. Palette file formats and image palette imports belong to A03 and are covered in [palette-formats.md](palette-formats.md).

## How the expected values were made

No LibreSprite binary is available for this task. Expected palettes and pixels were worked by hand from the C++ source:

- Palette size follows `PaletteSizeCommand::onExecute` (`src/app/commands/cmd_palette_size.cpp`) and `Palette::resize` (`src/doc/palette.cpp`). Set Palette follows `cmd_set_palette.cpp`, `DocumentApi::setPalette` and `cmd::SetPalette` (`src/app/cmd/set_palette.cpp`), which change the palette shown at the current frame. Add Color follows `cmd_add_color.cpp`.
- Removing, dragging, copying and resizing entries follow `PaletteView::clearSelection`, `dropColors` and the resize handle in `src/app/ui/palette_view.cpp`, with `create_remap_to_move_picks` and `create_remap_to_expand_palette` in `src/doc/remap.cpp`.
- Paste, Reverse Colors, the sorts, Gradient and Remap follow `onPaletteViewPasteColors`, `onReverseColors`, `onSortBy`, `onGradient` and `onRemapButtonClick` in `src/app/ui/color_bar.cpp`. They also use `sort_palette` (`src/doc/sort_palette.cpp`), `Palette::makeGradient` and `Palette::remap`, and `create_remap_to_change_palette` with `findExactMatch` and `findBestfit`.
- The palette editor follows `setAbsolutePaletteEntryChannel` and `setRelativePaletteEntryChannel` in `src/app/commands/cmd_palette_editor.cpp`, with `gfx::Hsv` (`src/gfx/hsv.cpp`) and `gfx::Rgb` (`src/gfx/rgb.cpp`).
- Foreground and background index steps follow `ChangeColorCommand::onExecute` (`cmd_change_color.cpp`) and `app::Color::getIndex` (`src/app/color.cpp`). Setting the transparent index follows `ColorBar::setTransparentIndex`.

## Design

`commands::palette::PaletteCommand` lists the palette edits. `Session::edit_palette(frame, command)` and `Document::edit_palette(command)` run one as a single undo step. Picks are entry indices. An edit that changes nothing returns `None` and adds no undo step. A pick past the end of the palette is an error and leaves the document unchanged. An edit marks the document as changed. On an indexed sprite it reports `Region::Document`, and on other sprites `Region::Metadata`, because the palette does not affect their pixels.

As in LibreSprite, palette edits never change pixels. A frontend keeps the palette from before the first edit, as the color bar does with its Remap button. It then calls `Session::remap_palette_colors(frame, old)` or `Document::remap_palette_colors(old)`. That moves the indexed pixels of every frame, and the transparent index, in one undo step. `palette_remap` and `remap_is_for_8bit` are public, so a frontend can show LibreSprite's "more than 256 colors" question before remapping. `Session::set_transparent_index` is the palette view's middle click.

The foreground color is passed to each tool call, and the background color is set with `Document::set_background_color`. Neither is document data, so `step_color_index` returns the next or previous palette index for a color. The frontend then sets the color.

`pixelee-core` gains `Sprite::palette_frame`, `Sprite::set_palette` and `Sprite::remap_indexed_pixels` in `src/model/palette_edit.rs`. `set_palette` replaces the palette that starts at or before the frame, or starts one at frame 0. `remap_indexed_pixels` maps each image once, so linked cels are not mapped twice. It writes only the pixels that change, so undo keeps sharing unchanged tiles.

## Palette entries

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Palette size | Grows with opaque black; sizes below 1 give 1; the same size changes nothing; sizes 1 and 256; too large is an error with no undo step. | `palette_size_pads_with_black_and_keeps_one_entry` | Covered |
| Set palette | Replaces the palette; an equal palette changes nothing; an empty palette is an error. | `set_add_and_entry_colors` | Covered |
| Add color | Appends only a color that the palette lacks. | `set_add_and_entry_colors` | Covered |
| Set entries | Colors the picked entries, keeps names, and ignores duplicate picks; out-of-range picks are errors; RGB sprites report metadata. | `set_add_and_entry_colors` | Covered |
| Palette frames | Edits change the palette shown at the frame, which may start earlier; a sprite without a palette gets one at frame 0, and undo removes it. | `edits_change_the_palette_shown_at_the_frame`, `sprites_without_a_palette_get_one_at_frame_zero` | Covered |
| Remove | Closes the gap; removing every entry keeps the first entry. | `remove_closes_the_gap_and_keeps_one_entry` | Covered |
| Drag and drop | Moves before an index; drops past the end grow the palette first; copies insert entries; a move that changes nothing adds no step. | `drag_and_drop_moves_and_copies_entries`, `large_palettes_move_their_last_entries` | Covered |
| Paste | Writes over the targets, then the entries after the last target, then appends past the end, including past 256 entries. | `paste_writes_over_the_targets_and_appends`, `large_palettes_move_their_last_entries` | Covered |

## Palette editing

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Reverse colors | Reverses the picked entries, or the whole palette with fewer than two picks. | `reverse_and_sort_move_the_picked_entries` | Covered |
| Sort | Luma, hue, red, lightness and saturation, in both directions; equal keys keep their order; only picked entries move. | `reverse_and_sort_move_the_picked_entries` | Covered |
| Gradient | Integer ramp that truncates toward zero; the picks must be an unbroken range of at least three entries. | `gradient_ramps_an_unbroken_range` | Covered |
| Palette editor | Absolute RGB, alpha, hue, saturation and value with HSV rounding; relative RGB clamps; relative hue wraps; a channel outside the model is an error. | `palette_editor_channels` | Covered |

## Remap, transparency and colors

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Remap after a move | Pixels and the transparent index follow their colors in one undo step; nothing to do adds no step. | `remap_moves_pixels_and_the_transparent_index_in_one_step` | Covered |
| Remap after removal | Missing colors take the best fit, skipping the mask; transparent colors take the mask; indices past the old palette map to 0. | `remap_uses_the_best_fit_for_removed_colors` | Covered |
| Every frame | All frames are remapped and linked cels once; a transparent index past the remap stays. | `remaps_reach_every_frame_and_map_linked_cels_once` | Covered |
| Transparent index | Only indexed sprites; the same index adds no step; undo restores it. | `remaps_and_transparent_indices_need_an_indexed_sprite` | Covered |
| 8-bit remaps | Indices that cross 255 are reported. | `eight_bit_remaps` | Covered |
| Foreground and background index | Next and previous stop at the ends; colors outside the palette start from their best fit, which avoids index 0. | `change_color_steps_through_the_palette` | Covered |

## Known differences

- **Remap of large indices.** When a remap sends an 8-bit pixel to an index above 255, the pixel keeps the low byte, as LibreSprite's 8-bit store does. A transparent index that would move above 255 stays, because the sprite stores it in one byte.
- **Palette size limit.** Commands refuse palettes over 65,536 entries, which bounds memory and matches the ASE limit. LibreSprite allows sizes up to `INT_MAX`.
- **Entry names.** LibreSprite palettes have no names. Here names move with their entries. Color edits keep the name, and new entries have none.
- **Index colors.** LibreSprite's foreground and background can be index colors. Here they are RGBA, so `step_color_index` starts from the first entry with that exact color. With duplicate colors, that can differ from the index the user picked.
- **Palette editor.** With one pick, LibreSprite's absolute sliders set the whole slider color. Frontends do this with `SetEntries`. `SetChannel` is the several-picks case. LibreSprite merges slider changes into one step while dragging, and here a frontend commits on release, as RULES.md requires.
- **Drop positions.** The palette view's adjustment of the drop index when moving entries after the first pick (`kMouseUpMessage`) is hit testing and stays in the frontend.
- **Not ported.** Dialogs, the palette view, the color bar, palette presets and the clipboard storage of palette entries are frontend work ([U05](../tasks/U05.md)). Color quantization is a separate command.
