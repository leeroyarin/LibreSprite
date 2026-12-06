# U01 frontend foundation

[Task card](../tasks/U01.md) · [Frontend crate](../../../crates/pixelee-ui/src/lib.rs) · [Command definitions](../../../crates/pixelee-ui/src/command.rs)

| Area | Implementation and acceptance |
| --- | --- |
| Native frontend ownership | The SDL3 host, egui editor view, canvas cache, profile import, and texture upload benchmark live in `pixelee-ui`. `pixelee-studio` selects batch or desktop mode and passes its optional script callback to the desktop host. |
| Menus, shortcuts, and toolbar | One portable command table supplies identity, label, group, toolbar visibility, and default bindings. Native menu and toolbar clicks use the same dispatcher as shortcuts. Existing profile overrides affect the corresponding command IDs. |
| Shared editor behavior | Actions use `pixelee-editor` for editing and history. The desktop test covers frame insertion and undo through the dispatcher. Existing native tests cover file picker dispatch, canvas rendering, paint, undo, save, and reopen. |
| Build isolation | Shared commands and application identity are available without native adapters. The default studio dependency graph omits SDL3, OpenGL glue, native dialogs, and `pixelee-platform`. Browser WebAssembly builds the shared crate and studio library without desktop features. |
| Verification tooling | CI checks the shared frontend library for browser WebAssembly and runs the texture upload benchmark from `pixelee-ui`. The desktop release and single binary name remain `pixelee-studio`. |

U01 provides the shared frontend foundation. [U10](../tasks/U10.md) and [U11](../tasks/U11.md) cover browser and Android entry points. [U12](../tasks/U12.md) covers interactive platform acceptance.

Windows x86_64 with Rust 1.95.0, verification export of 84a0bc0b5 with the exact U01 sources. All 367 all-feature workspace tests passed with one existing ignored Pixly child harness. The studio LibreSprite 1.3 fixture verifier passed and reported the two known A01 palette differences. Formatting, UI and studio all-target Clippy, the shared command test without native features, browser WebAssembly compilation for UI and studio, and the eight desktop dependency audits passed. The Windows editor workflow ran in the automated egui harness.

On committed 348e86429, scoped formatting, all 35 UI and studio tests, and browser WebAssembly compilation passed again with the integrated editor work.
