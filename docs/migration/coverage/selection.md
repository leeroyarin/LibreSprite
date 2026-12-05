# Selection coverage

This matrix maps the [E05](../tasks/E05.md) acceptance to Rust tests. Core tests are in `crates/pixelee-core/tests/mask.rs`, codec tests in `crates/pixelee-codecs/tests/msk.rs`, and editor tests in `crates/pixelee-editor/tests/select.rs` and `crates/pixelee-editor/tests/fill.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected selections were worked by hand from the C++ source:

- The mask model follows `src/doc/mask.cpp`.
- Selection tools follow `SelectionInk` in `src/app/tools/inks.h`, the tool loop in `src/app/ui/editor/tool_loop_impl.cpp`, and the click handling in `src/app/ui/editor/drawing_state.cpp`.
- Commands follow `cmd_mask_all.cpp`, `cmd_deselect_mask.cpp`, `cmd_reselect_mask.cpp`, `cmd_invert_mask.cpp`, `cmd_mask_by_color.cpp`, `cmd_mask_content.cpp` and `cmd_modify_selection.cpp` in `src/app/commands`.
- Mask files follow `src/app/util/msk_file.cpp` and `src/app/util/pic_file.cpp`.
- Tool IDs, shortcuts and the Shift and Shift+Alt selection keys come from `data/gui.xml`.

## Design

The selection is stored on the sprite as a mask and a visible flag, like LibreSprite's document mask. Undo and redo restore it with the pixels. Selection changes report `Region::Metadata`, because they change no rendered pixels. They are undo steps, but they do not mark the document as changed, like LibreSprite's `DoesntModifyDocument` transactions. Masks share their bitmap between clones, so undo steps that keep the selection do not copy it. Combining masks works on 64-bit words; in a release build a union of a 4096 by 4096 selection takes about 5 ms.

`Document::selection()` still returns the selection bounds, and `Document::set_selection` still takes a rectangle, so frontends that use them keep working.

## Mask model

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Rectangles | Bounds, contains, empty rectangles. | `rectangles_select_their_pixels` | Covered |
| Shrink | Masks fit their pixels, so equal pixels compare equal; masks wider than one word. | `masks_shrink_to_their_pixels_and_compare_by_pixels` | Covered |
| Combine | Union, subtract, intersect, and the replace, add and subtract modes. | `union_subtract_and_intersect_combine_pixels`, `word_operations_match_a_pixel_set` | Covered |
| Invert | Within the canvas; nothing selected inverts to everything. | `inverting_selects_the_rest_of_the_canvas` | Covered |
| Clip and move | Intersect with a rectangle, move the origin. | `clipping_and_moving_keep_the_pixels` | Covered |
| By color | Every RGBA channel including alpha; index ranges; gray value and alpha. | `by_color_compares_every_channel_including_alpha`, `by_color_compares_indices_and_gray_values` | Covered |
| Modify | Border, expand and contract with circle and square kernels; clipped to the canvas; radius limited to 1 through 100. | `modify_expands_contracts_and_borders_with_the_brush`, `modify_clips_to_the_canvas_and_limits_the_radius` | Covered |

## Selection tools

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Tools | IDs, keys, registration, one undo step per gesture, magic wand defaults. | `selection_tools_match_libresprite_ids_and_keys` | Covered |
| Rectangular marquee | Drag selects; a new drag replaces; undo; the document stays clean. | `a_marquee_drag_selects_and_is_one_undo_step_that_keeps_the_file_clean`, `undoing_a_selection_keeps_a_saved_document_clean` | Covered |
| Click | A click without moving deselects in the replace mode and keeps the selection in the add mode. | `a_click_without_moving_deselects_in_the_replace_mode` | Covered |
| Modes | Shift adds, Shift+Alt or the secondary button subtracts and wins, or the tool's own mode. A hidden selection starts from nothing. | `add_and_subtract_come_from_keys_or_the_tool_mode`, `adding_to_a_hidden_selection_starts_from_nothing` | Covered |
| Elliptical marquee | Ellipse fill; square aspect; from-center; clipped to the canvas. | `marquees_follow_the_shape_modifiers_and_stay_on_the_canvas` | Covered |
| Lasso | Fills the freehand outline with the polygon rule; a click deselects. | `the_lasso_selects_inside_its_outline` | Covered |
| Polygonal lasso | Several clicks in one undo step, moves between clicks, a first click without moving deselects. | `the_polygonal_lasso_takes_several_clicks_in_one_step` | Covered |
| Magic wand | Contiguous and not, subtract, and the current selection does not limit it. | `the_magic_wand_selects_matching_pixels_and_ignores_the_selection` | Covered |

## Commands

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Select all, deselect, reselect, invert | Each is an undo step; deselect hides the mask for reselect; commands that change nothing record nothing. | `select_all_deselect_reselect_and_invert` | Covered |
| Select by color | Current cel at its position, with tolerance. | `select_by_color_uses_the_current_cel_and_its_position` | Covered |
| Select content | Bounds of the cel pixels; background layers compare with the top-left composite color; an empty cel selects the whole cel. | `select_content_frames_the_cel_pixels`, `select_content_of_an_empty_cel_selects_the_whole_cel` | Covered |
| Modify | Border, expand and contract on the shown selection; nothing without one. | `modify_changes_the_shown_selection` | Covered |
| Load and save | One-bit PIC layout, old 320 by 200 Animator masks, round trips, damaged and eight-bit files rejected, a failed load keeps the selection. | `masks_save_as_one_bit_pic_files`, `wide_masks_round_trip`, `old_animator_masks_cover_320_by_200`, `other_files_are_rejected`, `masks_save_and_load_as_msk_files` | Covered |

## Every tool respects the selection

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Painting | The document drops painted points outside the mask, so every painting tool stays inside any selection shape. | `painting_tools_stay_inside_any_selection_shape`, `painting_stays_inside_the_selection` | Covered |
| Paint bucket | The fill stops at the selection edge, and a press outside the selection fills nothing. | `the_fill_stops_at_the_selection_edge`, `selected_parts_joined_outside_the_selection_fill_separately` | Covered |
| Copy | Copies the selection bounds with unselected pixels transparent. | `copying_clears_pixels_outside_the_selection` | Covered |

## Known differences

- **Preview.** LibreSprite draws a selection gesture as an XOR outline and changes the mask on release. The port changes the selection on every move, so frontends show the result while dragging. The final selection is the same.
- **Shift shortcuts.** LibreSprite uses Shift+M for the elliptical marquee and Shift+Q for the polygonal lasso. A tool key is one character, so they share M and Q with the tool listed before them.
- **Mask offsets.** LibreSprite writes negative mask offsets as 16-bit words and reads them back unsigned. The port does the same, so a mask saved partly left of or above the canvas loads at a large positive offset.
- **Select by color dialog.** The command takes a color and a tolerance; the preview dialog belongs to the frontend.
- **Moving and transforming selected pixels.** These belong to [E06](../tasks/E06.md).
- **Marching ants.** Drawing the selection edge is frontend work; `Mask::spans` gives the rows to draw.
