# A01 edited ASE round-trip coverage

[Task card](../tasks/A01.md) · [LibreSprite ASE writer](../../../src/app/file/ase_format.cpp) · [Rust compatibility tests](../../../crates/pixelee-codecs/tests/compatibility.rs) · [CLI reference matrix](../../../crates/pixelee-codecs/tests/fixtures/reference/matrix.json)

| Case | Verification |
| --- | --- |
| Legacy 8-bit and 6-bit palettes, raw and compressed image cels, linked cels, layer hierarchy, tags, and sprite, layer, cel and tag notes | Synthetic fixtures in the edited ASE round-trip regression. The original bytes survive an unchanged save. After editing a frame duration, the test saves, reopens and compares the model and rendered pixels. |
| Modern palettes with names and alpha, partial frame palette updates, and RGBA layer blending | Modern palette fixture in the same edited round-trip regression. |
| Duplicate or misplaced user data | Stray user data regression. The first valid note stays attached. Unchanged bytes survive and an edited save reports the unsupported content. |
| Linked RGBA, grayscale, and indexed sprites, the tracked splash, and both edited palette fixtures | Codec CLI verifier, including scale, save and metadata inspection. |

The checked-in LibreSprite writer emits legacy and possibly modern palette chunks, layers, tags, cels and layer or cel user data. The tests also exercise historical 6-bit palettes, raw cels, and sprite and tag user data. Edited Rust saves normalize legacy palette and raw cel encodings while preserving their decoded data. Extended chunks outside this LibreSprite writer, such as tilesets, slices and color profiles, remain subject to the existing unsupported-content check.

The decoder reuses one decompression buffer across cels. Raw pixels go directly from the input slice into the tiled image. A compressed cel must reach the end of its zlib stream and produce exactly the declared pixel count.

## Verification on Windows

On Windows x86_64 with Rust 1.95.0, the export of 48530f9b7 with the four recovered A01 files passed workspace formatting, codec Clippy, 38 codec tests with one existing ignored Pixly child harness, the codec CLI fixture matrix, and browser WebAssembly compilation.

The LibreSprite 1.3 comparison passed 10 checks. The three ASE metadata comparisons reproduced the existing differences in link retention, palette names, tag repeats and note placement. In a separate edit test, Pixelee scaled three ASE files saved by LibreSprite, saved them as ASE, and reopened each one. All six frames matched the expected scaled pixels. Depth, frame timing, layers, tags and palettes matched each LibreSprite-written input.

A2 measured the same codec changes with the existing ase_decode release benchmark on Windows x86_64. It reported median large decode time of 426.177 ms, compared with its 760.827 ms baseline for the 1024 × 1024, four-layer, four-frame fixture. Splash decode was 1.435 ms compared with 1.838 ms. [A2 handoff log](../status/A2.md)

The 38 codec tests passed again on committed 5fe9e4b0a with the P23 changes. A3 also ran the release benchmark smoke on an AMD Ryzen 5 4500U. Median splash decode was 1.776 ms, and median decode and encode for the 256 × 256, two-layer, two-frame fixture were 6.137 ms and 114.503 ms.
