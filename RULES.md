# Pixelee Studio architecture rules

These rules apply to all Rust work under `crates/`. They keep every contributor and agent building toward the same architecture: one shared editor engine that is modular, fast, and reusable by the desktop, CLI, browser, and Android frontends.

Current violations and the agreed order for removing them are tracked in the [architecture review](HANDOFF.md#architecture-review) in HANDOFF.md. Do not add new violations. Before extending code that violates a rule, move it toward the rule or record in HANDOFF.md why that was not possible. If a request conflicts with a rule, raise the conflict with the user before implementing it.

## 1. Crate layering

- Dependencies point one way: `pixelee-core` → `pixelee-codecs` and `pixelee-scripting` → editor library → frontends (desktop, CLI, browser, Android).
- `pixelee-core` has no file system, UI, platform, or threading dependencies, and it must build for `wasm32-unknown-unknown`.
- Editing behavior belongs in a library crate, never in a binary target or a frontend module. The binary only parses arguments and starts a frontend.
- Frontends translate input into editor commands and display editor state. They do not change sprite data directly.
- Optional capabilities stay behind Cargo features. A default build does not pull in desktop, scripting, or archive dependencies.

## 2. One edit path

- Every document change goes through one session edit API that records undo, advances the document revision, and reports the changed region. Frontends do not mutate `history.sprite` directly or call `History::record` themselves.
- One user gesture is one undo step: a stroke, a drag, or a confirmed dialog. Continuous controls such as sliders and drag values commit on release.
- A scripted action (one script run or one script dialog handler call) is one undo entry made of the steps the script marks with `app.beginStep`, or of one step if it marks none. Undo and Redo move one step; Undo Whole Script Action and Redo Whole Script Action move what is left of the action. A slider drag in a script dialog is one action of one step. An action never includes manual edits or another action's edits.
- Desktop, CLI batch, scripting, browser, and Android use the same edit API. Add an operation there once, not in each frontend.
- Tools implement a shared tool interface (press, drag, release → commands). Adding a tool must not require editing a central match over every tool.

## 3. Data model

- Use enums and named flag types for blend modes, layer flags, tag directions, and similar values. Raw file-format numbers stay inside the codec that reads them.
- Refer to layers by stable IDs, not list positions, so layers can be inserted, deleted, and reordered without renumbering cels or links.
- Keep invariants inside the type. New fields are private and change through methods that validate them.
- Enforce file-format limits, such as the `i16` cel coordinates in ASE, when saving to that format. Do not build them into the editor model unless HANDOFF.md records a reason.

## 4. Performance

- No work proportional to the whole canvas on pointer moves or UI frames. That rules out full compositing, full buffer copies, full texture uploads, and full sprite comparisons.
- Rendering updates only the changed region and uploads only that region to the GPU. Cache whatever the current edit cannot change, such as onion-skin frames and layers other than the edited one.
- Undo memory grows with the edited area, not with the cel size. Pixel storage is moving to tiles with per-tile copy-on-write, so new pixel code must not assume one contiguous buffer per cel.
- Detect unsaved changes and invalidate caches with revision counters, not deep equality.
- Changes to hot paths (painting, compositing, texture upload, and codecs on large files) include a benchmark, or a recorded measurement that states the method, machine, and build profile.

## 5. File formats

- Register each format once, with its extensions, capabilities, and byte-based read and write. Open, save, export, the CLI, and file pickers all take formats from that registry.
- Every format works from bytes so browser and Android hosts can use it. Path-only code is a recorded exception, not a pattern.
- Saves stay atomic. A format that writes more than one file documents its recovery behavior and has a failure test.
- Unsupported data fails with a clear error. Never drop data silently on save.

## 6. Verification and documentation

- Every behavior change has a test that would fail without it. Compatibility changes add a fixture compared against LibreSprite output.
- CI runs every check that HANDOFF.md claims passes. Record a check as passing only when CI or a recorded local run shows it.
- Status entries in HANDOFF.md say what was verified, how, and on which platform, and what was not verified. Do not mark an area as implemented while frontends still duplicate its logic.
- Update HANDOFF.md in the same change that alters a status or adds or closes a known gap.

## 7. Licensing

- The project is GPL-2.0-only. Every new dependency, including transitive ones, needs a compatible license: MIT, BSD, ISC, Zlib, Unicode-3.0, BSL-1.0, GPL-2.0-only, or a boolean combination (`OR` / `AND`) where every required component offers one of these. Crates licensed only under Apache-2.0 or `Ubuntu-font-1.0` are not compatible, and OFL-1.1 assets (`data/fonts/font.ttf` alongside `data/fonts/OFL.txt`) are loaded from disk rather than compiled into the executable.
- Check the dependency graph of every feature combination a change touches before adding a crate.
- Keep the upstream LibreSprite and Aseprite credits and license notices.
