# pixelee-core behaviour coverage

Task: [T02](../tasks/T02.md). Tests live in `crates/pixelee-core/tests/`. Region coverage comes from `cargo llvm-cov -p pixelee-core` and includes the crate's own unit tests.

## Measured coverage

Measured on the F04 model with the integrated T02 suites, on Windows x86_64 with Rust 1.95.0. The command was `cargo llvm-cov --locked -p pixelee-core --show-missing-lines`.

| File | Regions | Missed | Cover |
| --- | ---: | ---: | ---: |
| blend.rs | 209 | 1 | 99.52% |
| image.rs | 880 | 5 | 99.43% |
| lib.rs | 1255 | 57 | 95.46% |
| model.rs | 188 | 0 | 100.00% |
| render.rs | 284 | 7 | 97.54% |
| render/overlay.rs | 721 | 1 | 99.86% |
| tile.rs | 210 | 5 | 97.62% |
| **Total** | **3747** | **76** | **97.97%** |

All 70 integration cases and 15 core unit tests passed. Windows workspace verification passed 133 tests with all features. Region coverage of 97.97% exceeds the 90% target.

## Matrix

| Area | Public items | Tests | Status |
| --- | --- | --- | --- |
| Image validation | `Image::blank`, `from_bytes`, `replace_bytes`, `MAX_IMAGE_DIMENSION`, `MAX_IMAGE_BYTES`, `Depth::channels` | `image.rs`: zero sizes, the dimension limit, the inclusive byte limit at each depth, buffer length errors that leave the image unchanged | Covered |
| Pixel access | `pixel`, `set_pixel`, `fill_pixel`, `to_bytes`, `byte_len`, `width`, `height`, `depth` | `image.rs`: bounds, wrong channel counts, change reporting, uniform and mixed fills, and random set-pixel sequences against a row-major model | Covered |
| Tile storage | `Image` equality and `Clone` | `image.rs`: equality depends on pixels, not on how they were written; different shapes and depths are unequal; clones stay independent | Covered |
| Image geometry | `blit`, `crop`, `resize`, `bounds_where`, `Rect` | `image.rs`: model comparison at random offsets across tile edges, extreme offsets, depth mismatch, fill outside the source, nearest-pixel resize, smallest bounding rectangle | Covered |
| Blend modes and opacity | all 16 modes, layer and cel opacity, invalid layer opacity, background layers | `blend_modes.rs` checks each mode, alpha accumulation, and opacity rules. `blend_and_tag_names_keep_the_existing_export_spellings` covers exported mode names. | Covered |
| History | `History::new`, `record`, `undo`, `redo`, 64-step limit | `history.rs`: no-op edits, region return values, redo cleared by a new edit, dropping the oldest steps, random sequences against a state model | Covered |
| Layers | add, remove, reorder, flags, visibility, groups, `visible_layers` | `layer_edits_reject_invalid_hierarchy_and_preserve_group_subtrees`, `group_visibility_and_layer_selection_follow_the_hierarchy`, `layer_metadata_edits_keep_identity_and_uninterpreted_flags` | Covered |
| Frames and tags | duration changes, frame count, tag intervals, direction names, repeat and metadata | `frame_durations_tags_and_data_are_validated`, `frame_count_limit_preserves_existing_frames`, `blend_and_tag_names_keep_the_existing_export_spellings` | Covered |
| Cels and linked cels | cel lookup, validation, linked pixel edits, and metadata | `linked_image_edits_publish_only_successful_changes`, `painting_a_link_creates_independent_pixels_and_keeps_cel_metadata`, and the F04 unit tests | Covered |
| Paint | `Sprite::paint` for each depth, palette matching, transparent erase, cel growth, clipping, locked and missing layers | `paint_converts_native_pixels_at_all_depths`, `indexed_paint_uses_the_latest_palette_and_the_transparent_index`, `paint_rejects_locked_group_and_missing_targets_without_changes`, `growing_a_cel_preserves_its_pixels_and_no_op_erase_preserves_bounds` | Covered |
| Indexed rendering | `render_indexed`, clipping, selection, transparent index, background layers, invalid frame or depth | `indexed_render_clips_cels_and_respects_background_and_selection` | Covered |
| Sprite transforms | `scale`, `crop`, coordinate range errors | `sprite_transforms.rs`: nearest-pixel upscaling, rounding down to at least one pixel, zero, negative and non-finite factors, the size limit, cel coordinate overflow, transparent padding, crop round trips, empty and out-of-range areas, and no change after any error | Covered |
| Rendering | `render`, `render_region`, `RenderPreviews` | Crate unit tests (F09, C05) | Covered by unit tests |

## Remaining region gaps

| Location | Reason |
| --- | --- |
| `blend.rs` fallback and `lib.rs` link lookup guards | The blend dispatcher handles normal and HSL modes before the separable-mode function. The model validates link frames and pixel sources when a cel is attached. |
| `lib.rs` editing, crop and paint boundary paths | The coverage run misses some failure branches for overflow and oversized buffers and defensive paths for a missing linked source. The tests exercise rejected crop, scale, cel and target operations and verify that a rejected edit leaves the original state intact. |
| `image.rs` alternate tile origins and `tile.rs` storage bookkeeping | Pixel, tile, crop and growth proofs cover the observable behavior. The remaining cases are internal alternate-origin comparison and sparse tile storage paths. |
| `render.rs` indexed RGBA transparency and `render/overlay.rs` preview identity | A conditional branch for indexed transparency and the empty or mismatched preview lookup path remain uncovered by the crate-only measurement. |
