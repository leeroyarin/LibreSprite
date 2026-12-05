# Pixelee Studio test strategy and coverage matrix

A4 owns this document. It sets how the Rust migration is tested and records which tests cover each feature, option and branch. The [migration plan](../../MIGRATION.md) sets the claim and heartbeat rules, and the [parity inventory](parity.md), [your aseprite2 features](import-own.md) and the [upstream Aseprite features](import-upstream.md) list the features to cover.

## Goal

Every feature has tests for each of its options, and for each branch of its behaviour: the normal path, every mode and setting, edge cases such as empty, hidden, locked, linked or out-of-bounds input, error paths, and undo and redo. A feature counts as covered only when its matrix rows below name passing tests.

## Test levels

| Level | Where | Use it for |
| --- | --- | --- |
| Unit | `#[cfg(test)]` modules in the owning source file | Private helpers. Only the file's owner adds these; A4 sends a request with the cases. |
| Behaviour | `crates/<crate>/tests/*.rs` | Public API behaviour of each feature, option and branch. This is A4's main level. |
| Property | `crates/<crate>/tests/prop_*.rs` with `proptest` | Invariants over generated input: undo then redo restores the sprite, encode then decode round-trips, edits stay inside bounds. |
| Reference parity | `crates/*/tests/fixtures/reference/**` (A2, task A06) | Matching LibreSprite C++ output pixel for pixel. A4 reads these and adds matrix rows, but does not edit them. |
| UI interaction | `crates/pixelee-ui/tests/*.rs` with `egui_kittest` | Panels, dialogs and tools driven through the UI without a window. |
| Platform runtime | Task U12 and the frontend tasks | Real desktop, browser and Android runs. A4 records the evidence here. |

## Rules for tests

- Name each test `<feature>_<option or case>_<expected result>`, for example `fill_contiguous_off_fills_matching_pixels_across_gaps`.
- Keep tests deterministic: fixed seeds for property tests, no network, no clock, no shared temporary paths. Use `tempfile` directories.
- Keep fixtures small. Generate images in code where practical; commit a file only when the case needs real file bytes.
- Every bug fix gets a regression test that fails before the fix.
- Test the public behaviour, not the implementation, so that refactors such as tiled storage (F03) do not break tests that still describe correct behaviour.
- For a feature not implemented yet, write its acceptance tests first from the inventory spec and mark them `#[ignore = "awaiting <task ID>"]`. The implementing task removes the `ignore` and makes them pass.
- New test dependencies follow [RULES.md](../../RULES.md#7-licensing). `proptest` and `egui_kittest` are dual MIT or Apache-2.0. Ask A3 to add them to the crate manifest.

## Coverage measurement

- Line and region coverage on the pinned stable toolchain: `cargo llvm-cov --locked --workspace --all-features --html`. Install it once with `cargo install cargo-llvm-cov` and `rustup component add llvm-tools-preview`.
- Branch coverage needs a nightly toolchain: `cargo +nightly llvm-cov --branch --workspace --all-features`. Treat it as a report that finds untested branches, not as a CI gate.
- Use a separate build directory: `CARGO_TARGET_DIR=target/agent-A4`.
- Targets, once T01 records the baseline: region coverage of at least 90% for `pixelee-core` and `pixelee-editor`, and at least 80% for the other crates. Every uncovered region over the target needs either a test or a one-line reason in the matrix.

## Verifying finished tasks

When a task becomes `Done`, A4 checks it without claiming it:

1. Rerun the task's acceptance checks and its matrix rows on the integrated revision.
2. Compare the feature's options and branches with its tests and fill the gaps through A4's open test task.
3. Append `VERIFIED-<GUID>` with the revision and results, or send a `REQUEST-<GUID>` to the owner with the failing case and its test. A failing acceptance check reopens the task as `Assistance required`.

## Coverage matrices

Each area has its own file under [coverage/](coverage/), named in its T task, so that several agents can update different areas at once. Add a row for each option or branch. The Status is `Covered`, `Ignored (awaiting <task>)`, `Gap`, or `Not applicable` with a reason.

### Baseline (T01)

Measured on 2026-12-05 at `944deb6ea` on Windows with Rust 1.95.0 and `cargo-llvm-cov` 0.9.3, from a clean export of that commit, with `cargo llvm-cov --locked --workspace --all-features`. All 27 tests passed. The total was 56.5% of regions and 58.0% of lines.

| Crate | Regions | Lines | Functions | Weakest files (regions) |
| --- | ---: | ---: | ---: | --- |
| pixelee-core | 77.4% (1069/1382) | 79.1% | 76.7% | `blend.rs` 12.1% |
| pixelee-codecs | 74.6% (2771/3712) | 79.7% | 87.3% | `raster.rs` 38.4%, `flic.rs` 65.6%, `png_codec.rs` 72.0% |
| pixelee-scripting | 48.4% (534/1104) | 59.7% | 44.0% | `lib.rs` 48.4% |
| pixelee-studio | 38.8% (1914/4935) | 38.3% | 35.6% | `desktop.rs` 0%, `profile.rs` 0%, `batch.rs` 45.2%, `atlas.rs` 61.6% |
| pixelee-editor | — | — | — | Not yet in a commit (F02). |

Branch coverage was not measured, because it needs a nightly toolchain, which is not installed.

### Row format

| Feature | Option or branch | Test | Owning task | Status |
| --- | --- | --- | --- | --- |
| Fill | Contiguous off fills matching pixels across gaps | `pixelee-editor/tests/fill.rs::fill_contiguous_off_fills_matching_pixels_across_gaps` | E03 | Covered |
