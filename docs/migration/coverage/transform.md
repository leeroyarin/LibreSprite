# Move and transform coverage

This matrix maps the [E06](../tasks/E06.md) acceptance to Rust tests. Editor tests are in `crates/pixelee-editor/tests/transform.rs`; the algorithms are tested in `crates/pixelee-core/tests/rotate.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected values were worked by hand from the C++ source:

- Fixed-point math follows `src/fixmath/fixmath.cpp` and Allegro's `fixmul`, `fixcos` and `fixsin`, with the cosine table copied from that file.
- Scaling and the fast algorithm follow `image_scale_tpl`, `_parallelogram_map` (with `sub_pixel_accuracy` off) and the pixel delegates in `src/doc/algorithm/rotate.cpp`. RotSprite follows `src/doc/algorithm/rotsprite.cpp`, flips follow `flip_image.cpp`, shifts follow `shift_image.cpp`, and quarter turns follow `rotate_image` in `src/doc/primitives.cpp`.
- Corners, the pivot and the drawn bounds follow `Transformation` in `src/app/transformation.cpp`.
- Moving pixels follow `PixelsMovement` in `src/app/ui/editor/pixels_movement.cpp`: `moveImage` for the handles, `dropImageTemporarily` for the pivot, `drawImage`, `drawMask` and `drawParallelogram` for drawing, `stampImage`, `getDraggedImageCopy`, `flipImage` and `rotate`. When a press moves pixels follows `StandbyState::onMouseDown`, `transformSelection` and `Editor::isInsideSelection`; what happens while they float follows `MovingPixelsState` (`onMouseDown`, `onKeyDown`, `onBeforeCommandExecution`, `translate`).
- The Move tool follows `MovingCelState` in `src/app/ui/editor/moving_cel_state.cpp`.
- Flip, rotate and move selection follow `cmd_flip.cpp`, `cmd_rotate.cpp` (`RotateJob`) and `cmd_move_mask.cpp`, with `cmd::FlipMask`, `cmd::FlipMaskedCel`, `cmd::ShiftMaskedCel` and `ExpandCelCanvas`.

## Design

`pixelee-core` has `fixmath` and `rotate`. `rotate` works on images and on a mask `Bitmap`, so pixels and their selection go through the same mapper, as in LibreSprite.

`commands::transform` has `Transformation`, `Handle`, `Anchor` and `RotationAlgorithm`, the moving pixels, and `Session::move_cel`, `flip_cel`, `turn_cel`, `move_selection` and `shift_cel`. Moving pixels are a document gesture: lifting them opens a session gesture, and each change draws them again from the document as it was after the lift. The document therefore always shows the result of dropping them, and dropping only closes the gesture. The whole movement is one undo step.

The `Document` starts moving pixels when a selection tool (`Tool::selects`) is pressed inside the shown selection with the primary button and no selection keys, and through `catch_pixels` for the scale, rotate and pivot handles that the frontend hit-tests. `drag_pixels`, `release_pixels` and `drop_pixels` continue it; `transformation` gives the frontend the handles' place. Any other command, a press outside the selection, `finish` or undo drops the pixels first. While they float, `flip_selection`, `rotate_selection` and `move_selection_content` change them, `copy_to` copies them, and `cut_to` copies and removes them. `Modifiers` gained the keys of LibreSprite's selection key contexts: `copy_selection`, `lock_axis`, `maintain_aspect`, `scale_from_pivot` and `angle_snap`.

The Move tool (`tools::MoveTool`, id `move`, key `v`) emits `Command::MoveCel` with the offset from the press, which the session applies to the cels as they were when the gesture began.

## Algorithms

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Fixed-point math | Rounding, products, the cosine table at whole quarters | `fixed_point_math_rounds_like_allegro` | Covered |
| Fast algorithm | Identity, quarter turn, mirror, doubled width | `the_fast_algorithm_maps_whole_pixels` | Covered |
| Pixel delegates | RGBA blends over the layer; pixels outside the mask are skipped; indexed mask color skipped, or every pixel copied when opaque | `the_fast_algorithm_skips_masked_and_transparent_pixels` | Covered |
| RotSprite | Whole turns stay exact | `rotsprite_keeps_whole_turns_exact` | Covered |
| Scaling | Nearest pixel with LibreSprite's rounding | `scale_image_picks_the_nearest_pixel` | Covered |
| Flips | Inside bounds; with a mask; exposed pixels take the background | `flips_mirror_inside_the_bounds` | Covered |
| Turns and shifts | Quarter and half turns; wrapping shifts | `turns_and_shifts_move_whole_pixels` | Covered |
| Mask bitmaps | Masks to bitmaps and back | `bitmaps_hold_mask_pixels` | Covered |

## Moving pixels

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Transformation | Pivot in the middle, turned corners, bounds one pixel larger, pivot moves keep corners | `transformations_turn_corners_with_fixed_point_math` | Covered |
| Lift and move | A selection tool press inside the selection cuts and drags the pixels; they float after the release; dropping is one undo step that marks the document changed | `a_selection_tool_press_inside_the_selection_moves_its_pixels` | Covered |
| When a press moves pixels | Selection keys select instead; a press outside drops the pixels and selects | `selection_keys_and_presses_outside_do_not_move_pixels` | Covered |
| Copy key | Lifting copies instead of cutting; catching floating pixels stamps a copy | `the_copy_key_leaves_the_pixels_behind` | Covered |
| Scale handles | A side handle scales from the opposite side | `scale_handles_stretch_from_the_opposite_side` | Covered |
| Rotate handles | The angle between the catch and the pointer around the pivot; angle snap picks LibreSprite's key angles | `rotate_handles_turn_around_the_pivot_and_snap` | Covered |
| Quarter turns | Exact with the fast algorithm and with RotSprite, which a whole turn at the original size forces to fast | `quarter_turns_keep_pixels_exact_with_either_algorithm` | Covered |
| Commands while floating | Flip, move content, and undo dropping first | `floating_pixels_flip_turn_and_move_in_place` | Covered |
| Copy and cut while floating | Copy takes the transformed pixels and mask; cut also removes them and hides the selection, in one step with the lift | `copy_and_cut_take_the_floating_pixels` | Covered |

## Cels and selection commands

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Move tool | Moves the cel and the shown selection as one undo step; lock axis keeps the longer direction; registered as `move` | `the_move_tool_moves_the_cel_and_the_selection` | Covered |
| Move tool refusals | Background layers report LibreSprite's message and do not move | `the_move_tool_refuses_cels_that_cannot_move` | Covered |
| Flip | Rectangular and other selections inside the cel; the whole cel without a selection; selections larger than the cel on the expanded canvas, trimmed | `flip_mirrors_the_selection_or_the_whole_cel` | Covered |
| Rotate | Without a selection the cel turns on the canvas like `RotateJob` | `rotate_without_a_selection_turns_the_cel_on_the_canvas` | Covered |
| Rotate a selection | The selected pixels float, turned | `quarter_turns_keep_pixels_exact_with_either_algorithm` | Covered |
| Move selection | Moves the selection only, without marking the document changed | `moving_the_selection_or_wrapping_its_content` | Covered |
| Move content | Wrapping shifts inside the selection bounds at once; otherwise the pixels float | `moving_the_selection_or_wrapping_its_content`, `floating_pixels_flip_turn_and_move_in_place` | Covered |

## Known differences

- **Pasting.** LibreSprite pastes into moving pixels. Paste still drops the image at once, as described in [clipboard.md](clipboard.md).
- **Linked cels.** In LibreSprite linked cels share one position, so the Move tool, flip and rotate move every linked cel. The port moves each cel of the link group, because each linked cel keeps its own position. Flipping a linked cel on an expanded canvas gives it its own pixels.
- **Timeline ranges.** LibreSprite flips, rotates and moves every cel of a selected timeline range. The port works on the current cel; ranges belong to [C01](../tasks/C01.md) and [C04](../tasks/C04.md).
- **Preferences not ported.** The pivot position preference (the pivot is always the middle), snap to grid, the transparent color preference for floating pixels, and automatic layer selection with the Move tool. The opacity of floating pixels is automatic unless `set_pixels_opaque` sets it.
- **Hidden layers.** LibreSprite lets a hidden layer's pixels float and then draws nothing over them. The port refuses, like copying from a hidden layer.
- **Wrapped moves while floating.** LibreSprite shifts the cel under floating pixels; the port drops them first.
- **Frontend work.** Hit-testing the handles at the zoom level, the cursor and status bar, Enter and Esc keys, and selecting the marquee tool after rotating belong to the frontend ([U02](../tasks/U02.md)). The studio calls `finish` after each release, so there each drag of floating pixels is dropped at once.
