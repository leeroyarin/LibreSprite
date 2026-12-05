# Clipboard coverage

This matrix maps the [E13](../tasks/E13.md) acceptance to Rust tests. Editor tests are in `crates/pixelee-editor/tests/clipboard.rs`; the pixel conversion and the paste blending are tested in `crates/pixelee-core/tests/convert.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected pixels were worked by hand from the C++ source:

- Copy, cut, copy merged and paste follow `src/app/util/clipboard.cpp`, and the copied pixels follow `new_image_from_mask` in `src/app/util/new_image_from_mask.cpp`. When each command is available follows `DocumentView::onCanCut`, `onCanCopy` and `onCanPaste` in `src/app/ui/document_view.cpp`.
- Cut clears like `cmd::ClearMask` (`src/app/cmd/clear_mask.cpp`), with the color from `Document::bgColor(layer)`, and trims like `cmd::TrimCel` and `shrink_bounds`.
- Paste placement follows `Editor::pasteImage` in `src/app/ui/editor/editor.cpp`. Dropping the pasted pixels follows `PixelsMovement::drawImage` and `stampImage` in `src/app/ui/editor/pixels_movement.cpp`, with the pixel delegates of `src/doc/algorithm/rotate.cpp`.
- Format conversion follows `render::convert_pixel_format` in `src/render/quantization.cpp`, `RgbMap` in `src/doc/rgbmap.cpp` and `rgb_luma` in `src/doc/color.h`. Cel copies convert like `create_cel_copy` in `src/app/util/create_cel_copy.cpp`.
- Cel ranges follow `copy_range` and the `ClipboardDocumentRange` case of `paste` in `clipboard.cpp`, with `cmd::CopyCel` (`src/app/cmd/copy_cel.cpp`) and `Sprite::setTotalFrames` for added frames.

## Design

`commands::clipboard::Clipboard` is the interface each frontend provides, with `set` and `get`. `MemoryClipboard` keeps the content in memory. The content is either a `ClipboardImage` (pixels in the source sprite's format, with its palette, transparent index, background flag and selection) or `ClipboardCels` (a range of cels). A host that can only hold images, such as a system clipboard, stores `ClipboardImage::to_rgba` and returns `ClipboardImage::from_rgba`, like LibreSprite's native clipboard functions. A host image has no mask, so it is pasted in the middle of the view.

The `Document` has `copy_to`, `copy_merged_to`, `cut_to`, `copy_cel_to`, `copy_cels_to` and `paste_from`. `set_view` gives the visible part of the canvas, which places pasted images; the default is the whole canvas. The earlier `Document::copy` and `Document::paste(image)` are unchanged, so the studio needs no change.

Cut and each paste are one undo step. As in LibreSprite, pasted images become the selection, and an RGBA or grayscale image pasted into an indexed sprite has its transparent pixels at index 0.

`pixelee-core` gains `convert::to_rgba`, `Sprite::import_image`, `Sprite::import_cel_image`, `Sprite::paste_pixels` and `Sprite::put_timeline_cel`. `copy_timeline_cel` now uses `put_timeline_cel` for unlinked copies, and the inks and the conversion share one `RgbMap`.

## Copy and cut

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Copy | Cel pixels under the selection; pixels outside the mask or the cel are transparent; the mask is kept. | `copy_takes_the_cel_pixels_under_the_selection` | Covered |
| Copy availability | Needs a shown selection and a shown layer. | `copy_takes_the_cel_pixels_under_the_selection` | Covered |
| Copy merged | Copies the frame as shown instead of the current layer. | `copy_merged_takes_the_frame_as_shown` | Covered |
| Cut | Copies, clears to transparent, trims the cel, and deselects in one undo step; cutting all content removes the cel. | `cut_clears_trims_and_deselects_in_one_step` | Covered |
| Cut on a background layer | Clears to the background color, made opaque; no trim. | `cut_fills_background_layers_with_the_background_color` | Covered |
| Cut availability | A locked layer cannot be cut. | `cut_fills_background_layers_with_the_background_color` | Covered |

## Paste

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Paste in place | Translucent pixels blend over the layer; the pasted mask is selected; one undo step. | `paste_drops_the_image_where_it_was_copied` | Covered |
| Placement | Where it was copied; moved into the canvas; in the middle of the view when the copy's middle is not shown; host images in the middle. | `paste_places_the_image_like_libresprite` | Covered |
| Paste as a new layer | The new layer is current and holds the image; one undo step. | `paste_as_a_new_layer_selects_that_layer` | Covered |
| Format conversion | RGBA to indexed through the RgbMap; transparent pixels are not dropped. | `paste_converts_the_image_to_the_sprite_format`, `pasted_images_take_the_sprite_format` | Covered |
| Host clipboard | An indexed copy becomes RGBA with transparent black, and pastes into another sprite. | `host_clipboards_exchange_rgba_images`, `to_rgba_reads_the_palette_and_the_transparent_index` | Covered |
| Dropping pixels | RGBA and grayscale blend inside the mask and the canvas; indexed pixels replace the layer except the transparent index. | `paste_pixels_blend_inside_the_mask_and_the_canvas` | Covered |

## Cels

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Cel range paste | From the current layer down and the current frame on; added frames take the last duration; empty copies clear cels; layers below the bottom are left out; one undo step. | `copied_cels_paste_from_the_current_cel_down` | Covered |
| Linked cels | Copies of linked cels stay linked on layers that prefer links, and are separate elsewhere. | `copied_cels_paste_from_the_current_cel_down` | Covered |
| Copy cel | Copies the current cel, which replaces the cel it lands on. | `copy_cel_copies_the_current_cel` | Covered |
| Cel conversion | Transparent pixels take the destination's transparent index; background pixels have none; the RgbMap mask. | `copied_cels_keep_their_transparency` | Covered |

## Known differences

- **Moving pixels.** LibreSprite pastes into moving pixels that the user can move and transform before dropping them. The port drops them at once where they are placed; moving pixels belong to [E06](../tasks/E06.md).
- **Paste as a new layer.** LibreSprite has no such command. The new layer goes on top, like the earlier `Document::paste`.
- **Cel ranges.** LibreSprite keeps a reference to the copied range and reads it when pasting, and within one document it pastes cels through the timeline range copy, which links copies on the same layer when the layer prefers links. The port copies the cels when they are copied and pastes them the same way into any document.
- **Group layers.** Copied group layers clear the cels they land on, as in LibreSprite. Pasting onto a group layer skips it; LibreSprite does not check for groups.
- **Cel conversion.** LibreSprite converts cels between formats by rendering them, except indexed to indexed; the port uses the `convert_pixel_format` rules for all formats.
- **Linked cels in a cut.** As with painting since [E02](../tasks/E02.md), clearing a linked cel gives it its own pixels. A cel whose pixels other frames share is not trimmed, because each linked cel keeps its own position in the port.
- **Added frames.** Frames that a cel paste adds give a background layer a black cel, as `Sprite::insert_frame` does, where LibreSprite uses the background color.
- **Not ported.** Pasting copied frames and layers, and palette entries on the clipboard, are not part of this task. Clipboard menu items and shortcuts are frontend work ([U02](../tasks/U02.md)).
