# Pixelee Studio Rust migration handoff

This handoff records the Rust migration on the `work` branch through F05 format registration and byte-based Pixly. The Rust CLI and desktop development build are usable today. The overall migration is **partial**. The C++ application remains the compatibility reference, and the shipping browser and Android builds still use the legacy pipeline.

All Rust work follows [RULES.md](RULES.md). The [architecture review](#architecture-review) lists where the current code breaks those rules and the order in which to fix it.

For parallel migration work, use the [four-agent plan and task queue](MIGRATION.md) to claim work, post progress, and coordinate integration.

The [C++ parity inventory](docs/migration/parity.md) maps the registered commands, tools, codecs, filters, script API and CLI options at `1e88802b4` to Rust source status and follow-up tasks. The [A06 reference matrix](docs/migration/fixtures.md#libresprite-13-capture-on-windows) records the Windows LibreSprite 1.3 captures. Tested pixels and normalized sheet JSON matched. ASE metadata differences remain tracked in A01 and A05. F12 reproduced the same five comparisons.

## Plan and implementation status

| Area | Planned outcome | Implemented scope | Status and remaining work |
| --- | --- | --- | --- |
| Product identity | Ship as **Pixelee Studio** | Rust executable `pixelee-studio`, application ID `io.github.leeroyarin.pixeleestudio`, branded desktop window, Linux launch and thumbnail metadata, and supported LibreSprite profile import | **Partial.** Legacy platform packages, workflows, and assets still carry LibreSprite identifiers. Preserve upstream credits and license notices. |
| Rust workspace | Share one editor engine across platforms and entry points | Rust 2024 Cargo workspace. `pixelee-core` owns sprites, layers, frames, cels, rendering, and edit history. Codecs and Boa scripting depend on core independently. The studio crate consumes those libraries and isolates desktop, scripting, and archive features. | **Partial.** F02 and F12 route desktop gestures, ordered batch edits, and script commits through the shared `pixelee-editor` session. Desktop paint gestures, undo, and redo report a revision and affected region. F03 shares unchanged pixel tiles across undo states. F04 added stable layer IDs and typed layer and tag metadata. |
| Headless workflows | Match LibreSprite batch and sprite-sheet workflows | Ordered batch operations, frame filtering, image and sheet export, trim, padding, packing, JSON metadata, and thumbnails | **Partial parity.** PNG pixels and normalized JSON matched LibreSprite 1.3 on the tested indexed, tagged RGBA, and numbered export fixtures. Expand the reference fixture matrix before switching defaults. |
| File formats | Preserve editable projects and cover raster and animation interchange | ASE/ASEPRITE with all three depths, linked cels, palettes, tags, and byte preservation for unchanged inputs. PNG, GIF, BMP, ICO, JPEG, QOI, TGA, WebP, PCX, FLI/FLC, and Pixly ANIM/PNG support through one codec registry. Pixly reads and writes metadata and its PNG sheet as separate byte payloads. | **Partial parity.** Edited ASE saves fail explicitly for unsupported chunks. WebP export is still-image only, FLI/FLC export requires indexed input, and Pixly export requires RGBA with ungrouped layers. |
| Native desktop | Provide a Rust editor using egui, eframe, and wgpu | Canvas, pencil, eraser, picker, selection, palette, clipboard, layers, timeline, playback, onion skin, undo/redo, and supported profile import | **Partial.** Linux editing was smoke-tested. Full tools and legacy workflow parity, installer cutover, and native Windows/macOS runtime verification remain open. |
| Scripting and extensions | Replace the legacy script engine and archive tooling | Optional Boa host for pixel, layer, and cel edits, synchronous transactions, and batch storage. Optional ZIP, TAR, and RAR extraction, with 7z behind a separate feature. | **Partial.** Dialogs, network and filesystem APIs, custom codec registration, and the full LibreSprite command API remain unported. |
| Browser and Android | Reuse the editing workflow in both applications | Portable studio session accepts bytes, tracks saved state and history, and writes ASE through a writer. The session can also open Pixly metadata with a PNG sidecar and return both encoded files as bytes. The native desktop uses this session. The open → edit → save → reopen example ran on Linux and WASI. | **Partial.** Studio library checks pass for browser WebAssembly. The example checks on Android. Browser and Android UI entry points, host file access, and on-device checks remain to be implemented. |
| Packaging and cutover | Replace the CMake application and ship compatible Rust packages | The Rust CI workflow tests development profiles and audits the headless CLI release build. Linux desktop metadata is present. The legacy app remains available for fixture comparisons. | **Partial.** F07 limits the Rust release profile to the headless CLI. Additional features need a compatible, verified distribution graph before release. U14 covers installers, platform workflows, parity, and the CMake fallback. |

## Scope of the architecture fixes

| Review finding | Change in `3194e98ec` | Evidence and follow-up |
| --- | --- | --- |
| Brush updates copied the whole active cel | Existing pixel cels with unchanged bounds are edited in place. The history snapshot retains the old buffer, and successive edits reuse the writable buffer. | Regression test checks buffer reuse and undo/redo. On a 2048 × 2048 cel, repeated single-pixel edits went from about 1.424 ms to under 1 µs per call in a local Linux release probe. Full CPU compositing still measured about 55 ms there. Profile compositing and GPU upload separately before changing the render path. |
| Pixly could publish a new PNG alongside old metadata on error | Stage the PNG and metadata first. Restore the old sheet, or remove the new sheet for a first save, if metadata replacement returns an error. | An injected replacement failure preserved the old PNG and reopened the prior project. Process termination between the two replacements remains a recovery gap. A durable recovery mechanism would need a restart test for that gap. |
| Desktop and scripting duplicated layer edits | Both call `Sprite::add_image_layer`. The studio `Session` owns the open project, history, and saved state. Desktop handles dialogs and updates selection separately. | Desktop build checks and scripting integration tests passed. Move other mutations into shared operations as additional frontends adopt them. |
| Cross-platform checks stopped at codecs | Added the `document_smoke` example and updated CI to exercise the session on native hosts and WASI, check the browser-target library, and check the example on Android. | Linux and WASI ran the example successfully. Browser WebAssembly and Android were compile checks. Native UI, browser UI, and Android UI each need their own runtime acceptance check. |

## Architecture review

A review on 2026-12-05 compared the code at `b5377966c` with the goal of a shared, modular, and efficient editor. The review read the code but did not build or run it, because the reviewing machine had no Rust toolchain. Each finding names the [RULES.md](RULES.md) section it breaks. Remove a row when its fix lands with evidence.

F05 closed finding 5 by routing format selection and capabilities through one registry. F11 still owns recovery if the process stops while saving the Pixly file pair.

### Work order

1. Session edit API and editor library. Move commands and tools out of `desktop.rs` and introduce the tool interface. The later steps depend on this single edit path.
2. Tiled pixel storage and region-based undo.
3. Dirty-region rendering, partial texture upload, a revision counter for saved state, and benchmarks in CI.
4. Stable layer IDs and typed model fields, then the format registry.
5. Pixly recovery after process termination, then browser and Android frontends on the shared editor library.

F07 addressed the distribution policy for finding 7 through an audited headless profile. The desktop graph still needs compatible replacements before the desktop cutover.

The task board in [MIGRATION.md](MIGRATION.md) breaks these steps and the rest of the migration into claimable tasks. F12 closed finding 1, F03 closed finding 2, F09 closed finding 3, and F04 closed the layer identity and metadata issues in finding 4. F07 resolved the current distribution scope for finding 7. F11 is next in the work order.

## Where to start

| Need | Entry point |
| --- | --- |
| Architecture rules and current violations | [Rules](RULES.md) and [architecture review](#architecture-review) |
| Multi-agent plan, task board, and status logs | [Migration plan](MIGRATION.md) and [status logs](docs/migration/status/) |
| Sprite data, paint, and undo | [Core](crates/pixelee-core/src/lib.rs) and [pixel buffers](crates/pixelee-core/src/image.rs) |
| Open/save, native format, and two-file recovery | [Codecs](crates/pixelee-codecs/src/lib.rs), [format registry](crates/pixelee-codecs/src/registry.rs), [ASE](crates/pixelee-codecs/src/ase.rs), and [Pixly](crates/pixelee-codecs/src/pixly.rs) |
| Shared editor session and desktop canvas | [Session](crates/pixelee-editor/src/session.rs), [editor document](crates/pixelee-editor/src/document.rs) and [desktop](crates/pixelee-studio/src/desktop.rs) |
| CLI, sprite sheets, and scripting | [Batch](crates/pixelee-studio/src/batch.rs), [atlas](crates/pixelee-studio/src/atlas.rs), and [Boa host](crates/pixelee-scripting/src/lib.rs) |
| Portable workflow and CI | [Document smoke example](crates/pixelee-studio/examples/document_smoke.rs) and [Rust workflow](.github/workflows/pixelee-rust.yml) |
| Existing compatibility checks | [Codec fixtures](crates/pixelee-codecs/tests/compatibility.rs), [batch integration tests](crates/pixelee-studio/tests/batch.rs), and [legacy build instructions](INSTALL.md) |

## Verification and continuation

F05 registers 12 formats in one table and wires Project open, save and frame export, CLI sequence dispatch, and desktop file picker filters to the registry. The [registry tests](crates/pixelee-codecs/tests/registry.rs) cover unique format and extension registration, round trips through bytes, capability checks, unsupported data, Pixly sidecars, and failure paths that preserve existing files. Pixly path saves retain rollback when metadata replacement returns an error. F11 covers process termination between publishing the two files.

On Windows x86_64 with Rust 1.95.0, A3 reran formatting, Clippy on all targets and features, all 143 all-feature workspace tests, native and WASI document smoke, browser WebAssembly library checks, Android example compilation, and both offline fixture suites. Live LibreSprite 1.3 comparisons matched rendered pixels and normalized sheet JSON and reproduced the five known ASE metadata differences tracked in A01 and A05. Interactive desktop file dialogs and browser and Android UI runtime remain unverified.

T11 maps the upstream feature list to 108 planned acceptance rows across P01–P37 and related tasks. The [upstream matrix](docs/migration/coverage/import-upstream.md) has 19 rows marked Observe first. A3 verified that all 37 upstream task IDs are represented and all 22 local file links resolve.

T02 integrates the image, blend, transform and history suites from A1 and A4 and adds the remaining layer, linked-cel, paint, and indexed-render tests against F04. The [core coverage matrix](docs/migration/coverage/core.md) records each tested behavior and the remaining region gaps. On Windows x86_64 with Rust 1.95.0, formatting, all-feature and all-target Clippy, and all 133 all-feature workspace tests passed. The 85 core tests measured 97.97% region coverage. Branch coverage requires the nightly report and was outside this run.

F04 stores cels under sprite-local layer IDs. Moving a layer or removing another layer preserves those IDs and linked pixel data. Layers and tags expose typed metadata, and the ASE codec translates between the model and file ordinals. The model retains opaque layer flag bits for round trips. Existing signed 16-bit cel coordinate checks remain in editing and transformations so crop, scale, and Pixly keep their current limits. Review those limits alongside cel placement in E08 before widening them.

On Windows x86_64 with Rust 1.95.0, all 63 tracked all-feature tests passed, including reordered and linked cels in RGBA, grayscale, and indexed ASE and byte-for-byte copies of unchanged files. Workspace formatting, Clippy on F04 targets, native and WASI document smoke, browser WASM compilation, Android example compilation, and both offline fixture suites passed. The first workspace-wide check reached A1's in-progress T02 tests before their migration. Workspace-wide Clippy and tests passed after integrating T02. Live LibreSprite 1.3 captures matched the prior rendered pixels and sheet output and reproduced the five known ASE metadata differences. Interactive UI testing remains open.

The sequential optimized benchmarks on a Ryzen 5 4500U measured medians of 113.5 ns for a pixel on a writable tile, 236.21 ms for a full 2048 × 2048 four-layer RGBA composite, and 206.11 µs for a 64 × 64 region on the same canvas. The four-layer, four-frame benchmark decoded a generated 55.03 MiB ASE at a median of 315.23 ms. A01 tracks the remaining large ASE decode investigation.

C05 adds transient cel previews to the shared renderer. Layer and frame previews retain the existing draw order, blend, opacity, and visibility rules. Frame-specific Smart Object previews stay on the selected frame and out of onion skin. Raster previews use shared linked-cel data. C04, C06, and O11 own the gesture and handle integration.

On Windows x86_64 with Rust 1.95.0, all seven C05 cases passed and the [acceptance matrix](docs/migration/coverage/import-objects.md#c05--render-preview-and-onion-isolation) records them as Covered. All-feature workspace tests passed (60 tracked tests and 20 in-progress T02 blend tests), as did Clippy on all targets, native document smoke, and browser WASM checks for core, editor, and studio. C05 files passed rustfmt. Workspace rustfmt reported formatting differences in the in-progress T02 blend test file. Offline LibreSprite fixture suites passed. The live comparison matched the prior rendered pixels and sheet output and reproduced the five known ASE metadata differences.

The optimized core benchmark on a Ryzen 5 4500U measured a 198.81 µs median to composite a 64 × 64 rectangle with two prepared previews on a 2048 × 2048 four-layer RGBA sprite. The ordinary regional composite measured 242.21 µs in the same run with different layer images. These are separate compositor cases. The release and benchmark smoke commands passed locally.

T08 maps the Smart Object and multi-cel inventory to [165 planned Rust acceptance cases across 23 tasks](docs/migration/coverage/import-objects.md). Each row names its owning task and begins in the awaiting status. C05 can now use its renderer cases for implementation and verification.

F07 restricts the Rust release build to the headless CLI profile. The [release build script](packaging/pixelee/build-cli.ps1) checks the exact Cargo selection before compiling. It audits runtime and build-only packages separately and retains the dependency report in the build log. The [F07 target matrix](docs/migration/tasks/F07.md#resolved-release-profile) records development graph exclusions and the Windows native CLI smoke results. The hosted Linux and macOS builds, installer validation, and a compatible desktop distribution remain open.

F09 composites and uploads the changed rectangle after localized desktop edits. The current and onion frames retain their rendered pixels and texture handles. Edits to a single frame leave the other cache intact, and linked edits use the conservative region reported by F03. Eyedropper reads use the current rendered frame. Saved state uses history revisions, so undo/redo can return to a saved state and a new branch after undo remains dirty.

On Windows x86_64 with Rust 1.95.0, scoped formatting, all-feature Clippy, 53 tracked workspace tests plus 20 in-progress T02 blend tests, browser WASM checks for core, editor and studio, and the native document smoke run passed. Region renders matched full-render crops across all three depths. The egui tests checked actual texture deltas and cached pixels for strokes, linked undo/redo, and onion toggles. Both offline fixture suites passed. The live LibreSprite 1.3 runs matched the prior pixels and sheet outputs and reproduced the five known ASE metadata differences. Interactive desktop and browser UI checks remain open.

The release rerun on a Ryzen 5 4500U measured medians of 139.5 ns for one pixel on a writable tile and 1.50 µs for the first pixel after a snapshot. On a 2048 × 2048 four-layer RGBA fixture, CPU compositing took 233.63 ms for the full image and 0.201 ms for a 64 × 64 rectangle. Radeon Vulkan upload and synchronization took 4.66 ms for the full image and 0.355 ms for the rectangle. The separate core and texture benches isolate these steps. Both smoke commands passed locally. Hosted runs remain open.

A1 confirmed that growing a linked source cel up or left can shift the contents of frames linked to that source. Verify placement as part of the [E08 cel and frame commands](docs/migration/tasks/E08.md). Recheck F03’s large ASE decode slowdown during [A01’s ASE codec work](docs/migration/tasks/A01.md).

F03 stores cel pixels in 32 × 32 copy-on-write tiles. A 2048 × 2048 RGBA regression test found 4,096 bytes of separate pixel payload for a one-pixel undo step, compared with the 16,777,216-byte contiguous buffer. Branch metadata and sprite metadata are separate from that measurement. Cel growth keeps untouched tile addresses stable. The session reports the union of each stroke's affected area on undo and redo, including shifted linked cels. All 46 tracked workspace tests and 20 in-progress T02 blend tests passed on Windows x86_64. Scoped formatting, all-feature Clippy, native document smoke, and browser WASM checks for core, editor, and studio passed. Both offline fixture matrices passed, and the LibreSprite 1.3 comparison matched the prior pixel and sheet outputs and reproduced the same five ASE metadata differences.

Sequential optimized core benchmarks on Windows x86_64 with Rust 1.95.0 and a Ryzen 5 4500U measured a median 1.50 µs for the first pixel after a snapshot, down from 3.61 ms on the F08 executable. Four growth events on a dense 2048 × 2048 cel took a median 1.10 µs combined. The four-layer RGBA composite measured 249.79 ms versus 262.23 ms, and the indexed composite measured 21.26 ms versus 9.72 ms. F09 uses regional compositing for localized desktop updates. The 55.03 MiB ASE decode measured 344.88 ms on the same host, with a prior F08 run of 255.84 ms. All three benchmark smoke commands passed, including desktop GPU uploads on Vulkan. Hosted benchmark and browser UI runtime checks remain open.

F12 moved batch, atlas, and the scripting adapter into the studio library. Batch visibility, scaling, and crop edits use the shared document. Save-as preserves unchanged ASE source bytes and keeps the open sprite intact. The scripting adapter publishes one undo step on success while a failed script leaves the session intact. Scoped formatting, all-feature Clippy, 41 all-feature tests, 4 default CLI tests, a native document smoke run, and browser WASM checks passed on Windows x86_64. Both offline fixture harnesses passed. The live LibreSprite 1.3 runs reproduced the same five ASE metadata differences and the same matching render and sheet outputs as A06. Desktop scripting was verified through the shared adapter test and desktop builds.

F08 added release benchmarks for painting, compositing, ASE decoding and texture upload and an Ubuntu smoke job. On Windows x86_64 with Rust 1.95.0 and a Ryzen 5 4500U, the release rerun measured median 126 ns for one pixel on a writable cel, 4.28 ms for the first edit after a 2048 × 2048 snapshot, 232.38 ms for four-layer RGBA compositing at that size, and 255.84 ms to decode the generated 55.03 MiB ASE. Full and 64 × 64 Vulkan uploads with device synchronization measured 5.50 ms and 0.20 ms. All three exact CI commands passed locally. Hosted benchmark execution remains unverified. See the [F08 record](docs/migration/tasks/F08.md) for the full baseline and method.

F02 was verified on Windows x86_64 with Rust 1.95.0 in the debug profile. Formatting and Clippy passed for the editor and studio crates. The workspace unit and existing integration suites passed 39 tests, including gesture undo, paste redo, duration grouping, and picker parity. `document_smoke` ran natively and under WASI. The editor and studio libraries compiled for browser WASM, and the smoke example compiled for Android. The desktop UI was not exercised. In a Windows debug probe on a Ryzen 5 4500U before the hidden-link correction, 500 picker drag samples and five full renders returned the same pixel for an opaque single-layer sprite. At 2048 × 2048, they averaged 0.081 ms per sample and 1161 ms per full render under concurrent builds. The probe measures CPU work only.

F01 was verified on Windows 10 x86_64 with Rust 1.95.0 against its commit: `cargo fmt --all --check`, Clippy with `-D warnings` on all features and targets, and all 27 workspace tests with all features passed. `document_smoke` ran natively and under WASI through Node, the studio library checked for `wasm32-unknown-unknown`, and the example checked for `aarch64-linux-android`. The desktop editor was compiled and linted but not run, so stroke, paste, and duration-drag grouping are verified only through `Session` unit tests. Earlier, all 15 workspace tests passed with all features enabled at `3194e98ec`. Formatting and Clippy passed locally. The F06 workflow is configured for formatting, workspace tests with scripting and extensions, Clippy on all features and targets, workspace tests with all features, and native document smoke on Linux, Windows, and macOS. It retains the Linux WASI smoke run and the browser WebAssembly and Android compile checks. F06 verified the workflow structure and executed all seven native license report profiles on Windows x86_64. The same profiles resolved when selecting the Linux x86_64 and macOS ARM64 targets from Windows. Hosted runs on the three platforms remain open. A separate, non-gating Ubuntu coverage job runs all-feature workspace tests, prints the coverage summary, and uploads the LCOV report. Its commands passed locally on Windows x86_64 and generated 26 LCOV source records. The hosted coverage run remains unverified. An earlier Linux desktop smoke check verified drawing, undo, and redo with an imported profile. The branch has no cross-application performance comparison against LibreSprite. The brush timings measure a core operation in isolation.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-features --all-targets -- -D warnings
cargo test --locked --workspace --all-features
cargo run --locked -p pixelee-studio --example document_smoke
rustup target add wasm32-unknown-unknown aarch64-linux-android
cargo check --locked -p pixelee-editor -p pixelee-studio --lib --target wasm32-unknown-unknown
cargo check --locked -p pixelee-studio --example document_smoke --target aarch64-linux-android
```

Use the [Rust workflow](.github/workflows/pixelee-rust.yml) for the WASI runner command. On a fresh checkout, follow [Graphify setup](README.md#code-discovery) and use `graphify query` to find related code. The local index is generated and ignored by Git.

For the next implementation pass, follow the [work order](#work-order) and the rules in [RULES.md](RULES.md). For each new frontend, verify open → edit → save → reopen through the real platform file picker or storage API. Keep the legacy build available until format, workflow, platform, and packaging checks cover the intended Rust release. Update the status and evidence tables as those checks land.
