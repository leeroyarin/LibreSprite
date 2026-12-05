# Pixelee Studio Rust migration handoff

This handoff records the Rust migration on the `work` branch through implementation commit `3194e98ec`. The Rust CLI and desktop development build are usable today. The overall migration is **partial**. The C++ application remains the compatibility reference, and the shipping browser and Android builds still use the legacy pipeline.

## Plan and implementation status

| Area | Planned outcome | Implemented scope | Status and remaining work |
| --- | --- | --- | --- |
| Product identity | Ship as **Pixelee Studio** | Rust executable `pixelee-studio`, application ID `io.github.leeroyarin.pixeleestudio`, branded desktop window, Linux launch and thumbnail metadata, and supported LibreSprite profile import | **Partial.** Legacy platform packages, workflows, and assets still carry LibreSprite identifiers. Preserve upstream credits and license notices. |
| Rust workspace | Share one editor engine across platforms and entry points | Rust 2024 Cargo workspace. `pixelee-core` owns sprites, layers, frames, cels, rendering, and edit history. Codecs and Boa scripting depend on core independently. The studio crate consumes those libraries and isolates desktop, scripting, and archive features. | **Implemented for the current Rust scope.** Further desktop and scripting commands still need shared editing operations as they are ported. |
| Headless workflows | Match LibreSprite batch and sprite-sheet workflows | Ordered batch operations, frame filtering, image and sheet export, trim, padding, packing, JSON metadata, and thumbnails | **Partial parity.** PNG pixels and normalized JSON matched LibreSprite 1.3 on the tested indexed, tagged RGBA, and numbered export fixtures. Expand the reference fixture matrix before switching defaults. |
| File formats | Preserve editable projects and cover raster and animation interchange | ASE/ASEPRITE with all three depths, linked cels, palettes, tags, and byte preservation for unchanged inputs. PNG, GIF, BMP, ICO, JPEG, QOI, TGA, WebP, PCX, FLI/FLC, and Pixly ANIM/PNG support. | **Partial parity.** Edited ASE saves fail explicitly for unsupported chunks. WebP export is still-image only, FLI/FLC export requires indexed input, and Pixly export requires RGBA with ungrouped layers. |
| Native desktop | Provide a Rust editor using egui, eframe, and wgpu | Canvas, pencil, eraser, picker, selection, palette, clipboard, layers, timeline, playback, onion skin, undo/redo, and supported profile import | **Partial.** Linux editing was smoke-tested. Full tools and legacy workflow parity, installer cutover, and native Windows/macOS runtime verification remain open. |
| Scripting and extensions | Replace the legacy script engine and archive tooling | Optional Boa host for pixel, layer, and cel edits, synchronous transactions, and batch storage. Optional ZIP, TAR, and RAR extraction, with 7z behind a separate feature. | **Partial.** Dialogs, network and filesystem APIs, custom codec registration, and the full LibreSprite command API remain unported. |
| Browser and Android | Reuse the editing workflow in both applications | Portable studio session accepts bytes, tracks saved state and history, and writes ASE through a writer. The native desktop uses this session. The open → edit → save → reopen example ran on Linux and WASI. | **Partial.** Studio library checks pass for browser WebAssembly. The example checks on Android. Browser and Android UI entry points, host file access, and on-device checks remain to be implemented. |
| Packaging and cutover | Replace the CMake application and ship compatible Rust packages | Rust CI covers the workspace and target checks. Linux metadata is present. The legacy app remains available for fixture comparisons. | **Partial.** Resolve Apache-2.0-only dependencies in the desktop and 7z feature graphs before distributing those builds under GPL-2.0-only. Verify installers, platform workflows, and parity before retiring CMake. |

## Scope of the architecture fixes

| Review finding | Change in `3194e98ec` | Evidence and follow-up |
| --- | --- | --- |
| Brush updates copied the whole active cel | Existing pixel cels with unchanged bounds are edited in place. The history snapshot retains the old buffer, and successive edits reuse the writable buffer. | Regression test checks buffer reuse and undo/redo. On a 2048 × 2048 cel, repeated single-pixel edits went from about 1.424 ms to under 1 µs per call in a local Linux release probe. Full CPU compositing still measured about 55 ms there. Profile compositing and GPU upload separately before changing the render path. |
| Pixly could publish a new PNG alongside old metadata on error | Stage the PNG and metadata first. Restore the old sheet, or remove the new sheet for a first save, if metadata replacement returns an error. | An injected replacement failure preserved the old PNG and reopened the prior project. Process termination between the two replacements remains a recovery gap. A durable recovery mechanism would need a restart test for that gap. |
| Desktop and scripting duplicated layer edits | Both call `Sprite::add_image_layer`. The studio `Session` owns the open project, history, and saved state. Desktop handles dialogs and updates selection separately. | Desktop build checks and scripting integration tests passed. Move other mutations into shared operations as additional frontends adopt them. |
| Cross-platform checks stopped at codecs | Added the `document_smoke` example and updated CI to exercise the session on native hosts and WASI, check the browser-target library, and check the example on Android. | Linux and WASI ran the example successfully. Browser WebAssembly and Android were compile checks. Native UI, browser UI, and Android UI each need their own runtime acceptance check. |

## Where to start

| Need | Entry point |
| --- | --- |
| Sprite data, paint, and undo | [Core](crates/pixelee-core/src/lib.rs) and [pixel buffers](crates/pixelee-core/src/image.rs) |
| Open/save, native format, and two-file recovery | [Codecs](crates/pixelee-codecs/src/lib.rs), [ASE](crates/pixelee-codecs/src/ase.rs), and [Pixly](crates/pixelee-codecs/src/pixly.rs) |
| Shared editor session and desktop canvas | [Session](crates/pixelee-studio/src/lib.rs) and [desktop](crates/pixelee-studio/src/desktop.rs) |
| CLI, sprite sheets, and scripting | [Batch](crates/pixelee-studio/src/batch.rs), [atlas](crates/pixelee-studio/src/atlas.rs), and [Boa host](crates/pixelee-scripting/src/lib.rs) |
| Portable workflow and CI | [Document smoke example](crates/pixelee-studio/examples/document_smoke.rs) and [Rust workflow](.github/workflows/pixelee-rust.yml) |
| Existing compatibility checks | [Codec fixtures](crates/pixelee-codecs/tests/compatibility.rs), [batch integration tests](crates/pixelee-studio/tests/batch.rs), and [legacy build instructions](INSTALL.md) |

## Verification and continuation

All 15 workspace tests passed with all features enabled at `3194e98ec`. Formatting and Clippy passed. An earlier Linux desktop smoke check verified drawing, undo, and redo with an imported profile. The branch has no cross-application performance comparison against LibreSprite. The brush timings measure a core operation in isolation.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo run --locked -p pixelee-studio --example document_smoke
rustup target add wasm32-unknown-unknown aarch64-linux-android
cargo check --locked -p pixelee-studio --lib --target wasm32-unknown-unknown
cargo check --locked -p pixelee-studio --example document_smoke --target aarch64-linux-android
```

Use the [Rust workflow](.github/workflows/pixelee-rust.yml) for the WASI runner command. On a fresh checkout, follow [Graphify setup](README.md#code-discovery) and use `graphify query` to find related code. The local index is generated and ignored by Git.

For the next implementation pass, start with measurable canvas refresh performance and Pixly recovery after process termination. For each new frontend, verify open → edit → save → reopen through the real platform file picker or storage API. Keep the legacy build available until format, workflow, platform, and packaging checks cover the intended Rust release. Update the status and evidence tables as those checks land.
