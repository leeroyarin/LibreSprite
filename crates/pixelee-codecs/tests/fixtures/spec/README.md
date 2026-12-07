# ASE Specification Clean-Room Fixture Corpus

Clean-room binary fixtures generated solely from the public ASE file format specification (`https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md`) by `generate.py` using Python's standard library (`struct`, `zlib`, `json`).

No Aseprite application binaries, source files, or third-party assets are copied here.

## Files

- `generate.py` — Deterministic clean-room ASE writer. Run `python -B generate.py --check` to verify every `.aseprite` fixture and `manifest.json` match the generator byte-for-byte.
- `manifest.json` — Per-fixture inventory declaring exercised header flags, layer types, cel types, chunk IDs, malformed fault category, and current codec round-trip expectation.
- `valid/*.aseprite` — Spec-valid fixtures covering header flags `1`, `2`, `4`; color depths `8`, `16`, `32`; layer types `0`, `1`, `2`; layer flags `1`..`64`; cel types `0`, `1`, `2`, `3`; legacy chunks `0x0004`, `0x0011`; and chunks `0x2004` through `0x2023`.
- `malformed/*.aseprite` — Deterministic malformed fixtures covering truncated headers/frames/chunks, invalid chunk/frame/file sizes, bad magic, out-of-range dimensions/depth/indexes, corrupt zlib streams, invalid UTF-8, and unknown chunk sub-types.
