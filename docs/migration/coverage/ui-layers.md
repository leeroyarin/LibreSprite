# U04 Layers panel coverage

[Task card](../tasks/U04.md) · [Panel](../../../crates/pixelee-ui/src/layers.rs) · [Shared layer commands](../../../crates/pixelee-editor/src/commands/layer.rs)

| Feature | Verification |
| --- | --- |
| Group creation, hierarchy and collapse | Both creation buttons use the existing New command. The nested row test checks draw order, imported collapse flags, independent state for each document, and cleanup on close. |
| Visibility and lock | The desktop command test toggles visibility and undoes it. The editor lock regression checks paint rejection, preservation of unrelated flags, no-op revisions, and undo/redo. |
| Drag reorder and group moves | A synthetic pointer drag moves a layer into a group. Additional tests check stable layer IDs, above/below and inside placement, invalid descendant and background destinations, and rejection of stale document or revision payloads. The layer command tests preserve linked cel pixels through group moves. |
| Layer properties | Tests check the staged name, opacity and blend mode, a single undo step after confirmation, and dismissal on Escape or document changes. Groups and backgrounds retain their existing opacity and blend values. |
| Layer navigation and shortcuts | The desktop command test checks wrapping in both directions and opens properties through the shared command table. Shortcut names are exercised by the command mapping test. |

Group collapse is local to the Layers panel for each open document. It initializes from the saved collapse flag and does not mark the sprite dirty. Lock changes the layer's editability flag, independently of its movement lock. The properties dialog uses Apply and Cancel. Ordinary image layers support all 19 blend modes already implemented by the engine.

The native LibreSprite timeline, layer properties command and layer navigation commands supplied the behavior reference. U04 covers document changes and egui interactions. U12 owns live desktop input. The parity inventory records the remaining reference canvas flash, status feedback, properties user data, live preview and named creation dialog.

## Linux verification

The final U04 sources passed 552 workspace tests with one existing ignored Pixly child harness on Linux x86_64 with Rust 1.95.0. This included 41 UI tests and seven layer-command tests. Workspace Clippy with warnings denied and formatting passed. The editor, UI and studio browser libraries compiled for `wasm32-unknown-unknown`.

The desktop tests used SDL3's console build option because the Cloud host lacks the full native window build dependencies. Wayland and libffi development metadata came from Debian packages extracted into the task user's scratch directory.

```sh
cargo test --locked --workspace --all-features --features sdl3/build-from-source-unix-console
cargo clippy --locked --workspace --all-features --all-targets --features sdl3/build-from-source-unix-console -- -D warnings
cargo fmt --all --check
cargo check --locked -p pixelee-editor -p pixelee-ui -p pixelee-studio --lib --target wasm32-unknown-unknown
```
