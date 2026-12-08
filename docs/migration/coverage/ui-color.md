# U05 palette panel, palette editor, and color selector coverage

[Task card](../tasks/U05.md) · [Panel](../../../crates/pixelee-ui/src/color.rs) · [Selectors](../../../crates/pixelee-ui/src/color/selector.rs) · [Shared palette commands](../../../crates/pixelee-editor/src/commands/palette.rs)

| Feature | Verification |
| --- | --- |
| Palette and foreground/background | The panel scrolls the full palette and marks foreground, background, and the indexed transparent swatch. Primary and secondary swatch selection change tool colors, and middle click selects the transparent index. The desktop test sends a secondary canvas click and verifies it paints the background in one undo step. Swapping colors does not modify the sprite. |
| Palette editor | The draft supports range and toggle selection, entry name and RGBA edits, add, remove, and resize. Apply publishes one palette command. Cancel discards the draft. Tests cover unchanged defaults, stale frame or revision, and undo with alpha preserved. |
| Indexed remap | The panel tracks a previous palette for consecutive edits to the same palette key. Remap is explicit. The desktop rejects remaps that cross the 8-bit index range. The E11 suite covers remapped pixels and the transparent index. |
| Selector modes | Spectrum, RGB wheel, RGB, HSV, gray, and alpha controls share a selector. Tests cover hue and alpha conversion, HSV state at neutral colors, graphical coordinate mapping, and a synthetic spectrum click. |
| Palette files | Edit menu Load and Save route through the palette format registry. Load can also extract a palette from a supported sprite or raster file. Existing codec tests cover the file formats, alpha constraints, and reference fixture behavior. |

The palette editor uses one Apply/Cancel transaction. Multiple picks receive the selected RGBA value. Legacy relative-channel and per-channel adjustments across multiple picks, sort and gradient controls, presets, RYB and harmony wheels, and swatch size commands remain outside this pass. Color selection uses RGBA, so duplicate indexed colors can still resolve to the first matching entry when painting. The UI follows the shared remap safety rules and declines mappings outside the representable range. Live desktop acceptance remains with U12.

## Linux verification

On Linux x86_64 with Rust 1.95.0, the workspace suite passed 569 tests with one existing Pixly child harness ignored. The 51 desktop UI tests include ten new palette, selector, and canvas regressions. The desktop tests use SDL3's console build with Debian Wayland and libffi development metadata in the task user's scratch directory. The browser check compiles the portable libraries.

```sh
cargo test --locked --workspace --all-features --features sdl3/build-from-source-unix-console
cargo clippy --locked --workspace --all-features --all-targets --features sdl3/build-from-source-unix-console -- -D warnings
cargo fmt --all --check
cargo check --locked -p pixelee-editor -p pixelee-ui -p pixelee-studio --lib --target wasm32-unknown-unknown
```
