# LibreSprite Codec Reference Fixtures

This directory holds the codec reference fixture matrix and offline/live verification scripts for [A06](../../../../docs/migration/fixtures.md).

## What lives here

- `matrix.json`: Structured manifest of codec, ASE metadata, palette, and fallback-import reference cases starting from `crates/pixelee-codecs/tests/compatibility.rs` and tracked `data/` assets, plus expansion cases from `docs/migration/parity.md`.
- `verify_reference.py`: Python 3 (stdlib-only) comparator with full PNG decoding (1/2/4/8/16-bit, Adam7 interlacing, grayscale/RGB/indexed `tRNS`), full ASE metadata inspection/comparison (header, frames, layers, cels, links, tags, palettes, user data), offline CLI verification across tracked `data/` assets and `compatibility::sample` round-trips, and optional live LibreSprite C++ vs `pixelee-studio` comparison (`--libresprite <path>`).

## Capture Provenance & Status

- On the Windows host at `665a62da4`, no LibreSprite C++ binary (`libresprite` / `libresprite.exe`) is installed (`Aseprite 2.0` is present and excluded as a different codebase).
- Tracked repository pairs (`data/splash.ase` vs `data/splash.png`, `data/fonts/*.pcx`, `data/icons/*.png` + `*.ico`, `data/skins/*/sheet.png` + `palette.png`) and synthesized `compatibility::sample` ASE/PCX/FLC/WebP/Pixly round-trips are verified offline against `pixelee-studio --batch`.
- Cases requiring a live `LibreSprite 1.3-dev` C++ capture remain `pending_libresprite_capture` until generated on a host with LibreSprite C++ built or installed.
