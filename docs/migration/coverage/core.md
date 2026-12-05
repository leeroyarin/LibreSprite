# pixelee-core behaviour coverage

Task: [T02](../tasks/T02.md). Tests live in `crates/pixelee-core/tests/`. Region coverage comes from `cargo llvm-cov -p pixelee-core` and includes the crate's own unit tests.

## Measured coverage

Measured on the `41ecdf98f` sources (before F04) plus the T02 test files, on Windows x86_64 with Rust 1.95.0.

| File | Regions | Missed | Cover |
| --- | ---: | ---: | ---: |
| blend.rs | 214 | 1 | 99.53% |
| image.rs | 880 | 24 | 97.27% |
| lib.rs | 738 | 229 | 68.97% |
| render.rs | 272 | 8 | 97.06% |
| render/overlay.rs | 674 | 0 | 100.00% |
| tile.rs | 210 | 5 | 97.62% |
| **Total** | 2988 | 267 | **91.06%** |

The total meets the 90% target. The remaining misses in `lib.rs` are layer visibility with groups, indexed rendering, linked-cel lookup and the branches of `Sprite::paint`. F04 replaces that model with typed fields and stable layer IDs, so those tests are written against the F04 API rather than rewritten afterwards.

## Matrix

| Area | Public items | Tests | Status |
| --- | --- | --- | --- |
| Image validation | `Image::blank`, `from_bytes`, `replace_bytes`, `MAX_IMAGE_DIMENSION`, `MAX_IMAGE_BYTES`, `Depth::channels` | `image.rs`: zero sizes, the dimension limit, the inclusive byte limit at each depth, buffer length errors that leave the image unchanged | Done |
| Pixel access | `pixel`, `set_pixel`, `fill_pixel`, `to_bytes`, `byte_len`, `width`, `height`, `depth` | `image.rs`: bounds, wrong channel counts, change reporting, uniform and mixed fills, and random set-pixel sequences against a row-major model | Done |
| Tile storage | `Image` equality and `Clone` | `image.rs`: equality depends on pixels, not on how they were written; different shapes and depths are unequal; clones stay independent | Done |
| Image geometry | `blit`, `crop`, `resize`, `bounds_where`, `Rect` | `image.rs`: model comparison at random offsets across tile edges, extreme offsets, depth mismatch, fill outside the source, nearest-pixel resize, smallest bounding rectangle | Done |
| Blend modes and opacity | all 16 modes, layer and cel opacity, invalid layer opacity, background layers | `blend_modes.rs` (inherited from A4): hand-computed values for each mode and branch, alpha accumulation | Done on the F04 API. Unknown raw mode values are now mapped at the ASE boundary, so their test belongs in the codec suite (T03). |
| History | `History::new`, `record`, `undo`, `redo`, 64-step limit | `history.rs`: no-op edits, region return values, redo cleared by a new edit, dropping the oldest steps, random sequences against a state model | Done |
| Layers | add, remove, reorder, visibility, groups, `visible_layers` | — | Waiting for F04 |
| Cels and linked cels | `Sprite::image`, linked-cel lookup, cel position | — | Waiting for F04 |
| Paint | `Sprite::paint` for each depth, palette matching, transparent erase, cel growth, clipping to the canvas, locked layers | — | Waiting for F04 |
| Indexed rendering | `render_indexed`, transparent index, background layers | — | Waiting for F04 |
| Sprite transforms | `scale`, `crop`, coordinate range errors | `sprite_transforms.rs`: nearest-pixel upscaling, rounding down to at least one pixel, zero, negative and non-finite factors, the size limit, cel coordinate overflow, transparent padding, crop round trips, empty and out-of-range areas, and no change after any error | Done |
| Rendering | `render`, `render_region`, `RenderPreviews` | Crate unit tests (F09, C05) | Covered by unit tests |

## Known gaps

| Location | Reason |
| --- | --- |
| `image.rs` line 73, unequal images with different tile origins | Only grown cels have a moved origin, and only `Sprite::paint` grows a cel. Covered once the paint tests land. |
| `image.rs` lines 337–352, `blit_indices` | Crate-private, used only by `render_indexed`. Covered once the indexed rendering tests land. |
| `blend.rs` line 78, the fallback arm of the separable-mode match | Unreachable: unknown modes fall back to normal before this match. F04's typed blend mode should remove the arm. |
