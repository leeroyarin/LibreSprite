# A10 content-based image import

[Task card](../tasks/A10.md) · [Registry](../../../crates/pixelee-codecs/src/registry.rs) · [Codec regressions](../../../crates/pixelee-codecs/tests/registry.rs) · [CLI regressions](../../../crates/pixelee-studio/tests/batch.rs)

| Input | Release behavior and comparison |
| --- | --- |
| Registered suffix | Dispatch uses that codec. A PNG named `.ase` and an ASE named `.png` both fail. Invalid data fails with or without a suffix. Output formats continue to use their registered suffix. |
| No suffix | Recognizes PNG, JPEG, GIF, WebP, BMP, ICO, QOI, and supported PCX by content. Extensionless PNG has identical decoded RGBA to LibreSprite and keeps the embedded palette when the Rust PNG codec supports it. |
| Unknown non-empty suffix | Also recognizes ASE, FLI/FLC, and TGA. The byte and path APIs use the same codec as a registered suffix would. |
| TGA | Recognizes the v2 footer or an unpaletted v1 stream whose dimensions and exact pixel count agree. For v1 color-mapped images or unrecognized variants, use `.tga` to select the TGA codec. |
| Pixly | Keeps the explicit `.anim` plus PNG sidecar and save recovery path. The registry cannot infer the sidecar from standalone unlabelled bytes. |
| Additional legacy SDL formats | PPM was observed loading in LibreSprite. It remains unsupported in Rust and returns an unrecognized format error. Use a registered input format for the Rust release. |
| Decoder-specific differences | The tested BMP with a `.bmp` suffix opens in Rust and fails in LibreSprite's native BMP loader. LibreSprite uses a 16×16 ICO entry while Rust selects a 64×64 entry. The tested JPEG and TGA outputs also differ in rendered pixels between the legacy and Rust decoders. Rust selects the same decoder and image as its own registered suffix for each fallback case. [A02](../tasks/A02.md) tracks raster parity. |
| CLI and Windows picker | The CLI and the desktop handler that receives the chosen path both call `Project::open`. The tests send extensionless PNG, PNG under an unknown suffix, a recognized wrong suffix, and invalid bytes through those entry points. The pinned Windows chooser offers All Files. Interactive picker behavior on macOS and Linux still needs runtime verification. |

The LibreSprite 1.3 comparison checked 44 legacy input cases. 40 matched open or reject outcomes, and four differences were the three PPM suffix cases and the BMP case listed above. Of the successful imports with matching outcomes, 23 had matching RGBA pixels and eight showed differences already present with registered ICO, JPEG, or TGA suffixes. See the exact generated inputs and captured legacy outputs in the local `target/agent-A3/a10-baseline` directory.

The tests preserve declared format handling and exercise registered fallback detections through both paths and bytes. The existing Pixly interruption and sidecar tests confirm that recovery still runs for explicit `.anim` input.

[LibreSprite file loader](../../../src/app/file/file.cpp) · [Desktop picker handler](../../../crates/pixelee-studio/src/desktop.rs)

On an AMD Ryzen 5 4500U running Windows, an unoptimized build imported a generated 2048×2048, 12,615,698-byte TGA v1 and saved QOI. Across five warmed, interleaved CLI runs, median end-to-end times were 7.33 seconds with the registered suffix and 8.12 seconds with an unknown suffix. The QOI files were byte-identical. The times include decoding and encoding, and the desktop compilation was running concurrently.

On Windows x86_64 with Rust 1.95.0, 55 codec and headless studio tests and the desktop picker-handler regression passed on an export of 75302b406 plus the exact A10 Rust files. The existing Pixly child-process harness was ignored by the direct run and exercised through its parent test. Workspace formatting, all-target Clippy for codecs and headless studio, browser WebAssembly codec compilation, and graphify passed.
