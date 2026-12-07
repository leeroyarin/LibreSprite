# U03 timeline panel coverage

[Task card](../tasks/U03.md) · [Timeline panel](../../../crates/pixelee-ui/src/timeline.rs) · [Shared frame commands](../../../crates/pixelee-editor/src/commands/frame.rs)

| Feature | Check |
| --- | --- |
| Scrollable frame and layer grid, cel selection, and frame-header drag | An egui pointer test drags frame 1 onto frame 4, clicks a cel, and rejects a drop after the active document changes. The panel paints only cells intersecting the viewport. |
| Linked cels | The grid identifies links and their source frames. Its context menu delegates link and unlink to the existing E08 commands, whose tests cover link reanchoring, copy, move, clear and unlink. |
| Frame reorder | The frame-move test checks final index, frame durations, effective indexed palettes, linked source reanchoring, cel offsets, tag bounds and one-step undo. [LibreSprite frame movement](../../../src/app/document_api.cpp) supplies the insertion and tag adjustment reference. |
| Tag editing | The tag draft test edits a name and direction, checks preserved user data, and verifies undo. The window edits the name, bounds, direction, repeat and color. |
| Playback | Tests cover forward, reverse and both ping-pong directions, the innermost tag, the Loop fallback, a one-frame tag and per-frame timing. [LibreSprite playback](../../../src/app/ui/editor/play_state.cpp) and [direction handling](../../../src/doc/handle_anidir.cpp) supply the direction reference. |
| Onion skin | The neighbor test covers boundary clipping and distance-based opacity. Canvas tests verify the cached ghost frame survives main-frame edits and receives partial updates when linked pixels change. |

The timeline and floating preview share playback. The onion controls cover previous and next frame counts, opacity, falloff, and front or behind placement. The previous-only preset preserves the existing desktop default. The canvas keeps each visible ghost in a frame-keyed cache. Imported profiles still persist the onion-skin toggle. Richer preference persistence belongs to U08. U12 covers live desktop pointer and keyboard checks.


## Windows verification

On Windows x86_64 with Rust 1.95.0, a clean export of a5eac2281 with the U03 source files passed 544 all-feature workspace tests, with one existing Pixly child-process harness ignored. Workspace formatting, scoped all-target Clippy and the editor and UI browser library build checks passed. The run also independently checked A07 with 11 scripting API tests and P07 with the ASE blend round-trip.

The texture upload benchmark smoke ran in the dev profile at 256 × 256 on AMD Radeon graphics. The median of three synchronized OpenGL full uploads was 610.8 µs, and the 64 × 64 partial upload median was 336.7 µs. The egui staging medians were 5.195 ms and 327 µs. The smoke measures the existing texture upload path. The canvas tests check ghost-cache reuse and partial updates.

On committed 2c35d1c6d, 37 editor unit tests, 10 frame command tests, 34 desktop UI tests, and browser WebAssembly library checks passed.
