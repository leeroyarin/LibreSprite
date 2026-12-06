# Custom brush coverage

This matrix maps the [E15](../tasks/E15.md) acceptance to Rust tests. All tests are in `crates/pixelee-editor/tests/custom_brush.rs`. The generated brush shapes are covered by [E01](brush.md).

## How the expected values were made

No LibreSprite binary is available for this task. Expected values were worked by hand from the C++ source:

- New Brush follows `NewBrushCommand::onExecute`, `onQuickboxEnd` and `createBrush` in `src/app/commands/cmd_new_brush.cpp`, with the pixels of `new_image_from_mask` in `src/app/util/new_image_from_mask.cpp` and the clear of `cmd::ClearRect` in `src/app/cmd/clear_rect.cpp`.
- Discard Brush follows `src/app/commands/cmd_discard_brush.cpp` and `ContextBar::discardActiveBrush`. Change Brush follows `src/app/commands/cmd_change_brush.cpp` and `ContextBar::setActiveBrushBySlot`, `onBrushSizeChange` and `onBrushAngleChange` in `src/app/ui/context_bar.cpp`.
- Brush slots follow `AppBrushes::addBrushSlot`, `removeBrushSlot`, `lockBrushSlot` and `getBrushSlot` in `src/app/app_brushes.cpp`.
- The image brush follows `Brush::setImage`, `setImageColor`, `replace_image_colors` and `replace_image_colors_indexed` in `src/doc/brush.cpp`. Its shape follows `CompressedImage::update` in `src/doc/compressed_image.cpp`.
- Stamping and the pattern origin follow `BrushPointShape` in `src/app/tools/point_shapes.h`. Painting follows `BrushInkProcessing` in `src/app/tools/ink_processing.h`, the ink choice in `PaintInk::prepareInk` in `src/app/tools/inks.h`, and the opacity rule in `ToolLoopImpl` in `src/app/ui/editor/tool_loop_impl.cpp`.

## Design

`pixelee_core::Brush` gains the `BrushType::Image` type. `Brush::from_image` makes an image brush, whose shape is the image's pixels other than the mask color. `pattern`, `pattern_origin`, `set_image_color` and `ink` complete it, and `pixelee_core::brush` has `BrushPattern` and `ImageColor`. `pixelee_core::Ink::Brush` paints an image brush's colors. Painting needs it because one paint command holds one ink, and an indexed brush must write exact indices.

LibreSprite keeps one active brush in the context bar. Here each `tools::Brush` keeps its own brush settings in `shape` and a custom brush in `image_brush`, which replaces the shape while it is set. The pencil paints with the brush ink, unless the shading ink is chosen. The eraser, blur and jumble tools only use the brush's shape, as in LibreSprite.

`commands::brush` has `brush_from_mask`, `Document::new_brush`, `Document::new_brush_from_rect`, `discard_brush`, `change_brush` with `BrushChange`, `BrushSlots`, and `selects_pencil`. The frontend owns the slots and gives the new brush to its tools.

## New Brush

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Image | The cel pixels under the selection; pixels outside the mask or the cel take the mask color. | `new_brush_takes_the_selected_pixels_of_the_cel` | Covered |
| Mask and center | The shape is the non-mask pixels; the bounds start at `-w/2, -h/2`; size and angle stay 1 and 0. | `new_brush_takes_the_selected_pixels_of_the_cel` | Covered |
| Pattern origin | The mask's corner. | `new_brush_takes_the_selected_pixels_of_the_cel` | Covered |
| Slots and deselect | The brush goes to a slot, and the selection is hidden as its own undo step. Without a shown selection nothing happens. | `new_brush_takes_the_selected_pixels_of_the_cel` | Covered |
| Background layer | On an indexed background layer, pixels of the transparent index are left out of the shape. | `indexed_background_pixels_of_the_transparent_index_are_left_out` | Covered |
| Empty cases | An empty mask makes no brush; a layer without a cel makes a blank one. | `indexed_background_pixels_of_the_transparent_index_are_left_out` | Covered |
| Dragged rectangle | Makes a brush and keeps the selection. The secondary button clears the rectangle of the cel as an undo step. | `a_dragged_rectangle_makes_a_brush_and_can_clear_the_cel` | Covered |
| Pencil switch | Selection tools switch to the pencil. | `custom_slots_lock_and_put_their_brush_in_use` | Covered |

## Discard Brush and Change Brush

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Discard | Drops the custom brush, so the tool's brush paints again. Disabled without a custom brush. | `discard_restores_the_tool_brush` | Covered |
| Size steps | Stay in 1 to 256. | `change_brush_steps_size_and_angle_within_limits` | Covered |
| Angle steps | Stay in 0 to 180. | `change_brush_steps_size_and_angle_within_limits` | Covered |
| Steps with a custom brush | Change the tool's settings and keep the custom brush. | `change_brush_steps_size_and_angle_within_limits` | Covered |
| Custom slot | Locks the slot and puts its brush in use; a generated brush becomes the tool's brush. An empty slot does nothing. | `custom_slots_lock_and_put_their_brush_in_use` | Covered |
| Slots | An unlocked slot is reused; removing drops empty slots at the end. | `custom_slots_lock_and_put_their_brush_in_use` | Covered |
| Parameters | `change` and `slot` parse like LibreSprite, with its friendly names. | `custom_slots_lock_and_put_their_brush_in_use` | Covered |

## Painting with an image brush

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Aligned to source | Colors follow the canvas position from the origin. | `image_brushes_paint_their_colors_in_rgba` | Covered |
| Aligned to destination | The first stamp's corner becomes the origin. | `image_brushes_paint_their_colors_in_rgba` | Covered |
| Paint brush | Each stamp's corner becomes the origin, and later stamps win. | `image_brushes_paint_their_colors_in_rgba` | Covered |
| Opacity | The tool opacity applies even with the simple ink. | `image_brushes_paint_their_colors_in_rgba` | Covered |
| Indexed | Brush indices are written exactly, even when two entries have the same color. | `image_brushes_paint_exact_indices_in_indexed_sprites` | Covered |
| Format conversion | RGBA to grayscale uses `r + g + b / 3`; RGBA to indexed uses the best fit without index 0; indexed to RGBA reads the palette. | `the_brush_ink_converts_colors_like_libresprite` | Covered |
| Other tools | The eraser uses only the shape. | `other_tools_use_only_the_image_shape` | Covered |
| Selection | Limits image brushes like other brushes. | `the_selection_limits_image_brushes` | Covered |
| Brush colors | Opaque brushes replace the background and main colors; with transparency every pixel takes the main color and keeps its alpha; indexed brushes keep their mask color. Each change starts from the original pixels. | `image_colors_replace_the_brush_colors` | Covered |

## Known differences

- **One active brush.** LibreSprite shares one active brush among the painting tools. Here each `tools::Brush` holds its own, so the frontend sets the custom brush on each tool that should use it. Line, rectangle, ellipse, curve, spray and paint bucket tools do not use image brushes yet; their brush code is outside this task.
- **Slot contents.** Slots keep only a brush. LibreSprite slots can also store colors, ink, opacity, shade and pixel-perfect settings, and are saved in the user's profile. Saving slots and the brush popup are frontend work.
- **Brush colors.** `set_image_color` takes a color in the image's format. LibreSprite converts the foreground or background color with `color_for_image` when it changes; the frontend must do the same and call it.
- **Grayscale brushes on RGBA sprites.** LibreSprite reads a palette entry at the packed gray value, past the palette. Here the gray value is used as an RGB gray. This needs a grayscale sprite converted to RGBA while its brush is kept.
- **Clearing a locked layer.** LibreSprite's right-button quick box clears the cel even on a locked layer. Here the clear is skipped, because the edit path refuses locked layers.
- **Bitmap brush images.** LibreSprite can paint 1-bit brush images in the foreground and background colors. Brushes made from sprites are never 1-bit, so this is not ported.
