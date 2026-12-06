# A05 CLI parity

[Task card](../tasks/A05.md) · [CLI tests](../../../crates/pixelee-studio/tests/batch.rs) · [Live fixture verifier](../../../crates/pixelee-studio/tests/fixtures/reference/verify_reference.py)

| Workflow | Evidence and release behavior |
| --- | --- |
| Batch, grouped short flags, and progress | The live verifier checks `-bv`, `--batch`, and `--debug` output files. `--debug` reports batch progress on stderr. Legacy desktop log copying is outside the Rust CLI release scope. |
| Open, ordered save, crop, scale, and shrink | Live paired outputs cover save before and after scale, repeated crop, crop after shrink, and shrink after crop. Crop is a document edit when a save runs. Later commands and sheet export see the cropped sprite. |
| Sequences and naming | Live paired outputs cover default numbering, a numeric filename suffix, explicit frame and tag-frame placeholders, and split-layer numbering. All comparisons check filenames and decoded pixels. |
| Sheet controls and metadata | The A04 fixtures cover all five layouts, packing, padding, both JSON shapes, frame and layer selectors, names, trim, and empty frames. A05 adds decoded PNG pixel comparisons with semantic JSON checks for crop and sheets whose metadata goes to stdout. |
| Version, help, invalid values, and missing input | Rust CLI tests cover branding, exit status, and a save with no preceding input. `--help`, `-?`, and `--version` retain Pixelee branding. Invalid invocations return nonzero. |
| Scripts and parameters | The scripting-enabled suite verifies `--script`, `--set`, failures, and transaction behavior. The release provides batch scripts. [A07](../tasks/A07.md), [A09](../tasks/A09.md), and [F12](../tasks/F12.md) track host API coverage. |
| `--palette` and `--shell` | Explicit unsupported startup switches. The release exposes palette codecs through A03 and batch script execution through `--script`. Startup palette integration and a script console remain future work in [U05](../tasks/U05.md) and [A09](../tasks/A09.md). |
| ASE palette differences | LibreSprite synthesizes three RGBA palette entries on the before and after scale captures. Rust keeps the palette absent. The verifier checks this exact pair of known discrepancies, rejects other metadata differences, and compares the rendered output frame by frame. [A01](../tasks/A01.md) |

Windows x86_64 with Rust 1.95.0. Workspace formatting, 22 studio tests with scripting and extensions, and all-target studio Clippy passed on exports of 6349c6cad and ed92aba8e with the exact A05 sources. All ten new live LibreSprite 1.3 CLI comparisons and the existing studio matrix passed. The two exact A01 findings remained visible in the output. Interactive CLI console and desktop logging were outside the verification run.

[C++ options](../../../src/app/app_options.cpp) · [C++ batch operations](../../../src/app/app.cpp) · [C++ sequence export](../../../src/app/file/file.cpp)
