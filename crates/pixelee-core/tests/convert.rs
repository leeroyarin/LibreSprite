// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/render/quantization.cpp` (`convert_pixel_format`),
//! `src/app/util/create_cel_copy.cpp`, `src/doc/rgbmap.cpp`,
//! `src/doc/algorithm/rotate.cpp` and `src/doc/blend_funcs.cpp`.

use pixelee_core::convert::{IndexedPalette, to_rgba};
use pixelee_core::{Depth, Image, Layer, LayerFlag, Mask, PaletteEntry, Rect, Rgba, Sprite};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn palette(colors: &[Rgba]) -> Vec<PaletteEntry> {
    colors
        .iter()
        .map(|&color| PaletteEntry { color, name: None })
        .collect()
}

fn image(width: u16, depth: Depth, bytes: &[u8]) -> Image {
    let height = (bytes.len() / depth.channels() / usize::from(width)) as u16;
    Image::from_bytes(width, height, depth, bytes.to_vec()).unwrap()
}

fn indexed(colors: &[Rgba], transparent: u8) -> Sprite {
    let mut sprite = Sprite::blank(3, 3, Depth::Indexed).unwrap();
    sprite.palettes.insert(0, palette(colors));
    sprite.transparent = transparent;
    sprite
}

#[test]
fn to_rgba_reads_the_palette_and_the_transparent_index() {
    let colors = palette(&[BLACK, RED, BLUE]);
    let source = |background| IndexedPalette {
        palette: &colors,
        transparent: 0,
        background,
    };
    let pixels = image(3, Depth::Indexed, &[0, 1, 2]);
    assert_eq!(
        to_rgba(&pixels, source(false)).unwrap().to_bytes(),
        [CLEAR, RED, BLUE].concat()
    );
    // Background layers have no transparent index.
    assert_eq!(
        to_rgba(&pixels, source(true)).unwrap().to_bytes(),
        [BLACK, RED, BLUE].concat()
    );
    let gray = image(1, Depth::Grayscale, &[100, 200]);
    assert_eq!(
        to_rgba(&gray, source(false)).unwrap().to_bytes(),
        [100, 100, 100, 200]
    );
}

#[test]
fn pasted_images_take_the_sprite_format() {
    let none = IndexedPalette {
        palette: &[],
        transparent: 0,
        background: false,
    };
    // RGBA to grayscale uses the rounded luma: red is 54, green is 182.
    let gray = Sprite::blank(3, 3, Depth::Grayscale).unwrap();
    let pixels = image(2, Depth::Rgba, &[255, 0, 0, 255, 0, 255, 0, 128]);
    assert_eq!(
        gray.import_image(0, &pixels, none).unwrap().to_bytes(),
        [54, 255, 182, 128]
    );
    // RGBA to indexed goes through the RgbMap, which skips the transparent
    // index; transparent pixels become index 0.
    let sprite = indexed(&[BLACK, RED, BLUE], 0);
    let pixels = image(
        3,
        Depth::Rgba,
        &[250, 5, 5, 255, 0, 0, 200, 255, 9, 9, 9, 0],
    );
    assert_eq!(
        sprite.import_image(0, &pixels, none).unwrap().to_bytes(),
        [1, 2, 0]
    );
    // Indexed images with the same palette are kept, transparent index included.
    let colors = palette(&[BLACK, RED, BLUE]);
    let same = IndexedPalette {
        palette: &colors,
        transparent: 0,
        background: false,
    };
    let pixels = image(3, Depth::Indexed, &[0, 1, 2]);
    assert_eq!(sprite.import_image(0, &pixels, same).unwrap(), pixels);
    // Another palette maps each entry by color.
    let swapped = indexed(&[BLACK, BLUE, RED], 0);
    assert_eq!(
        swapped.import_image(0, &pixels, same).unwrap().to_bytes(),
        [0, 2, 1]
    );
}

#[test]
fn copied_cels_keep_their_transparency() {
    let colors = palette(&[BLACK, RED, BLUE]);
    let source = |background| IndexedPalette {
        palette: &colors,
        transparent: 0,
        background,
    };
    let pixels = image(3, Depth::Indexed, &[0, 1, 2]);
    // The destination's transparent index is 2, and its palette differs.
    let sprite = indexed(&[RED, BLUE, CLEAR, BLACK], 2);
    assert_eq!(
        sprite
            .import_cel_image(0, &pixels, source(false))
            .unwrap()
            .to_bytes(),
        [2, 0, 1]
    );
    // Pixels from a background layer have no transparent index. The RgbMap
    // never picks the transparent index while the sprite has no background
    // layer.
    assert_eq!(
        sprite
            .import_cel_image(0, &pixels, source(true))
            .unwrap()
            .to_bytes(),
        [3, 0, 1]
    );
    // With a background layer the RgbMap may pick any entry, here the
    // transparent index 2, the first black one.
    let mut flat = indexed(&[RED, BLUE, BLACK, BLACK], 2);
    let layer = flat.layer_id_at(0).unwrap();
    flat.edit_layer(layer, |info: &mut Layer| {
        info.set_flag(LayerFlag::Background, true)
    })
    .unwrap();
    assert_eq!(
        flat.import_cel_image(0, &pixels, source(true))
            .unwrap()
            .to_bytes(),
        [2, 0, 1]
    );
}

#[test]
fn paste_pixels_blend_inside_the_mask_and_the_canvas() {
    let mut sprite = Sprite::blank(3, 3, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    sprite.paint_native(0, layer, &[((0, 0), BLUE)]).unwrap();
    let half_red = [255, 0, 0, 128];
    let pixels = image(2, Depth::Rgba, &[half_red; 4].concat());
    // The mask leaves out (1, 1).
    let mask = Mask::from_spans(&[(0, 0, 1), (0, 1, 0)]);
    assert_eq!(
        sprite.paste_pixels(0, layer, &pixels, &mask),
        [
            // Sa = 128 and Ra = 255: each channel moves 128/255 of the way.
            ((0, 0), [128, 0, 127, 255]),
            ((1, 0), half_red),
            ((0, 1), half_red),
        ]
    );
    // Pixels outside the canvas are left out.
    let corner = Mask::from_rect(Rect {
        x: 2,
        y: 2,
        w: 2,
        h: 2,
    });
    assert_eq!(
        sprite.paste_pixels(0, layer, &pixels, &corner),
        [((2, 2), half_red)]
    );
    // Grayscale blends the value like RGBA.
    let mut gray = Sprite::blank(1, 1, Depth::Grayscale).unwrap();
    let layer = gray.layer_id_at(0).unwrap();
    gray.paint_native(0, layer, &[((0, 0), [100, 255, 0, 0])])
        .unwrap();
    let pixels = image(1, Depth::Grayscale, &[200, 128]);
    let all = Mask::from_rect(Rect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    });
    assert_eq!(
        gray.paste_pixels(0, layer, &pixels, &all),
        [((0, 0), [150, 255, 0, 0])]
    );
    // Indexed pixels replace the layer, except the transparent index.
    let mut sprite = indexed(&[BLACK, RED, BLUE], 0);
    let layer = sprite.layer_id_at(0).unwrap();
    sprite
        .paint_native(0, layer, &[((0, 0), [2, 0, 0, 0])])
        .unwrap();
    let pixels = image(2, Depth::Indexed, &[0, 1]);
    let row = Mask::from_rect(Rect {
        x: 0,
        y: 0,
        w: 2,
        h: 1,
    });
    assert_eq!(
        sprite.paste_pixels(0, layer, &pixels, &row),
        [((1, 0), [1, 0, 0, 0])]
    );
}
