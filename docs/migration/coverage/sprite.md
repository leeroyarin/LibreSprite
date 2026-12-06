# Sprite command coverage

This matrix maps the [E09](../tasks/E09.md) acceptance to Rust tests. Editor tests are in `crates/pixelee-editor/tests/sprite.rs`; the resize algorithms are tested in `crates/pixelee-core/tests/resize.rs`.

## How the expected values were made

No LibreSprite binary is available for this task. Expected pixels, positions and masks were worked by hand from the C++ source:

- Canvas size follows `CanvasSizeCommand::onExecute` in `src/app/commands/cmd_canvas_size.cpp`, and crop and trim follow `cmd_crop.cpp`. All three crop through `DocumentApi::cropSprite` in `src/app/document_api.cpp`; trim finds its bounds like `DocumentApi::trimSprite` with `shrink_bounds` in `src/doc/algorithm/shrink_bounds.cpp`.
- Sprite size follows `SpriteSizeJob::onJob` in `cmd_sprite_size.cpp`, with `resize_image` and `fixup_image_transparent_colors` in `src/doc/algorithm/resize_image.cpp`, `RgbMap` in `src/doc/rgbmap.cpp` and `Palette::findBestfit` in `src/doc/palette.cpp`.
- Rotation follows `RotateJob::onJob` in `cmd_rotate.cpp` and `rotate_image` in `src/doc/primitives.cpp`.
- Flipping follows the `m_flipMask == false` branch of `FlipCommand::onExecute` in `cmd_flip.cpp`, with `cmd::FlipMask` and `cmd::SetMaskPosition`.
- Duplicating follows `cmd_duplicate_sprite.cpp`, `Document::duplicate` in `src/app/document.cpp` and `create_flatten_layer_copy` in `src/app/flatten.cpp`.
- New sprite from selection follows `cmd_new_sprite_from_selection.cpp`, `new_image_from_mask` in `src/app/util/new_image_from_mask.cpp` and `Sprite::createBasicSprite` in `src/doc/sprite.cpp`.
- Sprite properties follow the transparent color path of `cmd_sprite_properties.cpp` and `cmd::SetTransparentColor`.

## Design

`commands::sprite::SpriteCommand` holds the commands that change the document: `CanvasSize`, `Resize`, `Rotate`, `Flip`, `Crop`, `Trim` and `TransparentColor`. `Session::edit_sprite` runs one as one undo step and reports `Region::Document`. The command works on a copy of the sprite and replaces it only when it succeeds, so a failed command leaves the document alone, and a command that changes nothing returns `None`. `Document::edit_sprite` records any open gesture first.

Duplicating and new sprite from selection make a new document, so they are free functions, `duplicate_sprite` and `new_sprite_from_selection`, that return a `Sprite` for the frontend to open. `Document::duplicate_sprite` and `Document::new_sprite_from_selection` use the current frame and layer. The dialogs stay in the frontends, which pass the dialog values as command parameters. Commands that can add canvas pixels take the background color, which background layers use, like `Document::bgColor(layer)`.

`pixelee-core` gains `resize`: `ResizeMethod`, `ResizeColors`, `resize_image`, `resize_bitmap` and `fixup_image_transparent_colors`. RotSprite uses `rotate::rotsprite_image` and `rotsprite_bitmap`, and indexed bilinear colors use the existing `RgbMap`.

Each cel has its own position in Pixelee, while LibreSprite's linked cels share one. The commands move every cel and change the pixels of each linked image once, which gives the same result for linked cels at the same position.

## Resize algorithms

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Nearest neighbor | Source position `floor(x * ratio)` when growing and shrinking. | `nearest_neighbor_floors_the_source_position` | Covered |
| Bilinear | RGBA and grayscale mixes, truncated. | `bilinear_mixes_neighbors_and_truncates` | Covered |
| Bilinear indexed | Mixes palette colors and maps them through the RgbMap; the transparent index has no alpha. | `bilinear_indexed_maps_mixed_colors_through_the_rgb_map` | Covered |
| RotSprite | Same size is exact; a single pixel grows whole. | `rotsprite_resizes_whole_pixels` | Covered |
| Transparent fixup | Transparent pixels take the average of opaque neighbors and stay transparent; indexed images are unchanged. | `fixup_gives_transparent_pixels_their_neighbors_average_color` | Covered |
| Masks | Nearest copies bits; bilinear clears them; RotSprite keeps set destination bits. | `bitmaps_resize_like_libresprite_masks` | Covered |
| Errors | Mismatched depths fail. | `resizing_needs_matching_depths` | Covered |

## Commands

| Feature | Case | Test | Status |
| --- | --- | --- | --- |
| Canvas size | Borders move cels and the mask; background cels are cropped and filled with the opaque background color; one undo step. | `canvas_size_moves_cels_and_fills_background_borders` | Covered |
| Canvas size limits | The canvas keeps at least one pixel. | `canvas_size_keeps_at_least_one_pixel` | Covered |
| Sprite size | Positions and images scale with `x * new / old`; linked cels stay linked; the shown mask is resized with a one pixel border; one undo step. | `sprite_size_scales_positions_images_and_the_shown_mask` | Covered |
| Sprite size bilinear | Pixels mix; the mask becomes empty. | `bilinear_sprite_size_mixes_pixels_and_clears_the_mask` | Covered |
| Sprite size RotSprite | Pixels grow whole; the mask becomes its scaled bordered rectangle. | `rotsprite_sprite_size_turns_the_mask_into_its_bordered_bounds` | Covered |
| Sprite size limits | A hidden mask is unchanged; a zero size fails. | `sprite_size_leaves_a_hidden_mask_alone` | Covered |
| Rotate | 90, -90 and 180 degrees turn cel positions, images, the shown mask and the canvas size; one undo step. | `rotating_turns_cels_the_mask_and_the_canvas` | Covered |
| Rotate with a hidden mask | The hidden mask is unchanged. | `rotating_leaves_a_hidden_mask_alone` | Covered |
| Flip | Horizontal and vertical mirror cel positions, images and the mask, shown or hidden; one undo step. | `flipping_mirrors_cels_and_the_hidden_mask` | Covered |
| Crop | Crops to the shown selection bounds; moves cels and the mask; fails without a shown selection. | `crop_uses_the_shown_selection_bounds` | Covered |
| Trim | Crops to the union of every frame's content; does nothing without content. | `trim_crops_to_the_content_of_every_frame` | Covered |
| Trim reference | Content is what differs from the top left pixel, which may be opaque. | `trim_compares_with_the_top_left_pixel` | Covered |
| Transparent color | Sets the index of indexed sprites in one undo step; other sprites and the same index do nothing. | `transparent_color_changes_only_indexed_sprites` | Covered |
| Duplicate | An exact copy; flattening renders shown layers into one layer, skips frames without shown cels, keeps durations, tags and the mask, and makes a background layer when the sprite has one. | `duplicating_copies_or_flattens_the_shown_layers` | Covered |
| New sprite from selection | Cel pixels under the shown selection, transparent elsewhere; layer flags; no selection gives `None`. | `new_sprite_from_selection_copies_the_selected_cel_pixels` | Covered |
| New indexed sprite from selection | Keeps the frame palette and transparent index; background layers are named Background. | `new_indexed_sprite_from_selection_keeps_the_palette_and_transparent_index` | Covered |
| Document wrappers | `edit_sprite` records the open control gesture first; `duplicate_sprite` copies the document. | `document_sprite_commands_close_the_open_gesture_first` | Covered |

## Known differences

- **Transparent index of new sprites.** LibreSprite's duplicate and new sprite from selection create a sprite with transparent index 0, so an indexed sprite with another transparent index shows its transparent pixels as opaque. The port keeps the source index. Duplicating also keeps the pixel ratio, grid and user data, which LibreSprite's duplicate does not copy.
- **Background fill of indexed sprites.** LibreSprite picks the palette entry closest to the background color, including the transparent index. The port uses `Sprite::native_color`, which skips the transparent index, like cut.
- **Flattened duplicates.** LibreSprite renders indexed layers into an image cleared to index 0; the port clears to the transparent index, like `Sprite::render_indexed`.
- **Kept LibreSprite behavior.** Bilinear sprite size clears the selection, because `resize_image` has no bitmap case for bilinear. RotSprite sprite size turns the selection into its scaled bounding rectangle with the one pixel border, because `Mask::replace` sets every pixel of the new mask and RotSprite only copies set pixels. Sprite size changes the color of transparent pixels through `fixup_image_transparent_colors` before every method.
- **Cel positions.** Cel coordinates stay `i16` in the model, so a command that moves a cel outside that range fails and leaves the document unchanged.
- **Integration.** The frontend dialogs and menu entries are not part of this task. The `Document` wrappers take the background color as a command parameter because the document's background color has no public getter.
