# Script format fixtures

Expected files for the bundled `data/scripts/formats/ppm.js` and `c_array.js` formats (A14), used by `crates/pixelee-studio/tests/script_formats.rs`.

No LibreSprite build with script formats exists to capture from: the 1.3 release predates them, and the checkout's C++ source was not built. The files were written by hand from the PPM specification and from the two scripts' source, for the test sprite in `script_formats.rs`: 2×1 pixels and two frames, `[255, 0, 0, 255]`, `[0, 128, 255, 128]` and then `[10, 20, 30, 255]`, `[0, 0, 0, 0]`.

- `comment.ppm`: a P6 file with `#` comments in its header, 1×2 pixels.
- `truncated.ppm`: a P6 header for 2×2 pixels with only one pixel of data.
- `ship.c`: `c_array.js` with its default options: the RGBA profile, one array for all frames.
- `ship565.c`: `c_array.js` with the RGB565 profile, little-endian, one array per frame.
