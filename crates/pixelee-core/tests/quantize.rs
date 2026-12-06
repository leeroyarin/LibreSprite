// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/render/quantization.cpp` (`convert_pixel_format`,
//! `create_palette_from_sprite`, `PaletteOptimizer`),
//! `src/render/ordered_dither.h`, `src/render/ordered_dither_tests.cpp`,
//! `src/render/color_histogram.h`, `src/render/median_cut.h`,
//! `src/doc/rgbmap.cpp`, `Palette::findBestfit` in `src/doc/palette.cpp`
//! and `src/app/cmd/set_pixel_format.cpp`.

use pixelee_core::convert::IndexedPalette;
use pixelee_core::quantize::{
    Dithering, PaletteOptimizer, bayer_matrix, convert_pixel_format, grayscale_palette,
};
use pixelee_core::{Cel, Depth, Image, Layer, LayerFlag, LayerId, PaletteEntry, Rgba, Sprite};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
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

fn rgba(width: u16, pixels: &[Rgba]) -> Image {
    image(width, Depth::Rgba, pixels.concat().as_slice())
}

/// A sprite with one frame per entry of `frames`, each holding one image per
/// layer, from the bottom. `background` makes the bottom layer a background.
fn sprite(depth: Depth, background: bool, frames: &[&[Image]]) -> (Sprite, Vec<LayerId>) {
    let first = &frames[0][0];
    let mut sprite = Sprite::empty(first.width(), first.height(), depth).unwrap();
    let ids: Vec<_> = (0..frames[0].len())
        .map(|index| {
            let mut layer = Layer::image(format!("Layer {index}"));
            layer.set_flag(LayerFlag::Background, background && index == 0);
            sprite.add_layer(layer, 0).unwrap()
        })
        .collect();
    for (frame, images) in frames.iter().enumerate() {
        sprite.append_frame(100).unwrap();
        for (&id, image) in ids.iter().zip(images.iter()) {
            sprite
                .set_cel(frame as u16, id, Cel::image(image.clone()))
                .unwrap();
        }
    }
    (sprite, ids)
}

fn pixels(sprite: &Sprite, frame: u16, layer: LayerId) -> Vec<u8> {
    sprite.image(frame, layer).unwrap().to_bytes()
}

#[test]
fn bayer_matrices_match_libresprite() {
    assert_eq!(bayer_matrix::<2>(), [[0, 2], [3, 1]]);
    assert_eq!(
        bayer_matrix::<4>(),
        [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]
    );
    assert_eq!(
        bayer_matrix::<8>(),
        [
            [0, 32, 8, 40, 2, 34, 10, 42],
            [48, 16, 56, 24, 50, 18, 58, 26],
            [12, 44, 4, 36, 14, 46, 6, 38],
            [60, 28, 52, 20, 62, 30, 54, 22],
            [3, 35, 11, 43, 1, 33, 9, 41],
            [51, 19, 59, 27, 49, 17, 57, 25],
            [15, 47, 7, 39, 13, 45, 5, 37],
            [63, 31, 55, 23, 61, 29, 53, 21],
        ]
    );
}

#[test]
fn rgba_to_grayscale_and_back_uses_luma_and_a_grayscale_palette() {
    let half_green = [0, 255, 0, 128];
    let (mut sprite, ids) = sprite(
        Depth::Rgba,
        false,
        &[&[rgba(2, &[RED, half_green])], &[rgba(2, &[CLEAR, BLUE])]],
    );
    sprite.palettes.insert(0, palette(&[RED]));
    sprite.palettes.insert(1, palette(&[BLUE]));

    assert!(
        sprite
            .set_color_mode(Depth::Grayscale, Dithering::None)
            .unwrap()
    );
    assert_eq!(sprite.depth, Depth::Grayscale);
    // rgba_luma: (255 * 2126 + 5000) / 10000 = 54 and
    // (255 * 7152 + 5000) / 10000 = 182; blue gives 18.
    assert_eq!(pixels(&sprite, 0, ids[0]), [54, 255, 182, 128]);
    assert_eq!(pixels(&sprite, 1, ids[0]), [0, 0, 18, 255]);
    // All palettes give way to one grayscale palette at frame 0.
    assert_eq!(sprite.palettes.len(), 1);
    assert_eq!(sprite.palette(1), grayscale_palette().as_slice());
    assert_eq!(sprite.palette(0)[54].color, [54, 54, 54, 255]);

    assert!(
        sprite
            .set_color_mode(Depth::Rgba, Dithering::Ordered)
            .unwrap()
    );
    assert_eq!(
        pixels(&sprite, 0, ids[0]),
        [[54, 54, 54, 255], [182, 182, 182, 128]].concat()
    );
    assert_eq!(
        pixels(&sprite, 1, ids[0]),
        [CLEAR, [18, 18, 18, 255]].concat()
    );
    assert_eq!(sprite.palettes.len(), 1);
    assert!(!sprite.set_color_mode(Depth::Rgba, Dithering::None).unwrap());
}

#[test]
fn rgba_to_indexed_maps_through_the_rgbmap() {
    let colors = [BLACK, WHITE, RED, BLUE];
    let dark = [10, 10, 10, 255];
    let translucent_blue = [0, 0, 250, 128];
    let source = rgba(4, &[RED, CLEAR, dark, translucent_blue]);

    // On transparent layers the transparent index 0 is never picked, so dark
    // gray, at 5-bit (1, 1, 1, 31), is nearest to blue:
    // white 4051800, red 813602, blue 3481 + 900 + 108900 = 113281.
    let (mut layered, ids) = sprite(Depth::Rgba, false, &[std::slice::from_ref(&source)]);
    layered.palettes.insert(0, palette(&colors));
    layered
        .set_cel(
            0,
            ids[0],
            Cel {
                opacity: 128,
                ..Cel::image(source.clone())
            },
        )
        .unwrap();
    assert!(
        layered
            .set_color_mode(Depth::Indexed, Dithering::None)
            .unwrap()
    );
    assert_eq!(layered.depth, Depth::Indexed);
    assert_eq!(pixels(&layered, 0, ids[0]), [2, 0, 3, 3]);
    // Indexed cels are fully opaque.
    assert_eq!(layered.cel(0, ids[0]).unwrap().opacity, 255);
    assert_eq!(layered.palette(0), palette(&colors).as_slice());

    // With a background layer the RgbMap has no mask, so dark gray is black.
    // Transparent pixels still become the transparent index.
    let (mut flat, ids) = sprite(Depth::Rgba, true, &[std::slice::from_ref(&source)]);
    flat.palettes.insert(0, palette(&colors));
    assert!(
        flat.set_color_mode(Depth::Indexed, Dithering::None)
            .unwrap()
    );
    assert_eq!(pixels(&flat, 0, ids[0]), [2, 0, 0, 3]);

    // Red is the transparent index 2 here, so red maps to black, the
    // nearest other entry (864900 against blue 981181).
    let (mut masked, ids) = sprite(Depth::Rgba, false, &[&[rgba(2, &[RED, CLEAR])]]);
    masked.palettes.insert(0, palette(&colors));
    masked.transparent = 2;
    assert!(
        masked
            .set_color_mode(Depth::Indexed, Dithering::None)
            .unwrap()
    );
    assert_eq!(pixels(&masked, 0, ids[0]), [0, 2]);
}

#[test]
fn ordered_dithering_follows_the_bayer_matrix() {
    // Gray 128 is nearest to white; the mirrored error (1, 1, 1) is black.
    // d = 64 * (127² * 99) / (255² * 99) = 15, so a pixel is black where the
    // matrix value at (x % 8, y % 8) is below 15.
    let gray = [128, 128, 128, 255];
    let source = rgba(10, &[gray; 80]);
    let (mut dithered, ids) = sprite(Depth::Rgba, true, &[std::slice::from_ref(&source)]);
    dithered.palettes.insert(0, palette(&[BLACK, WHITE]));
    assert!(
        dithered
            .set_color_mode(Depth::Indexed, Dithering::Ordered)
            .unwrap()
    );
    let matrix = bayer_matrix::<8>();
    let expected: Vec<u8> = (0..8)
        .flat_map(|y| (0..10).map(move |x| (x, y)))
        .map(|(x, y): (usize, usize)| u8::from(matrix[x % 8][y % 8] >= 15))
        .collect();
    assert_eq!(pixels(&dithered, 0, ids[0]), expected);
    // The same pattern, written out: x is the matrix row, so (6, 0) is white
    // but (0, 6) is black.
    let black: Vec<(usize, usize)> = expected
        .iter()
        .enumerate()
        .filter(|&(_, &index)| index == 0)
        .map(|(i, _)| (i % 10, i / 10))
        .filter(|&(x, _)| x < 8)
        .collect();
    let mut want: Vec<(usize, usize)> = [0, 2, 4, 6]
        .into_iter()
        .flat_map(|y| [0, 2, 4, 6].into_iter().map(move |x| (x, y)))
        .filter(|&point| point != (6, 0))
        .collect();
    want.sort_by_key(|&(x, y)| (y, x));
    assert_eq!(black, want);
    assert_eq!(expected[8], expected[0]);
    assert_eq!(expected[9], expected[1]);

    // Without dithering every pixel is white.
    let (mut plain, ids) = sprite(Depth::Rgba, true, &[&[source]]);
    plain.palettes.insert(0, palette(&[BLACK, WHITE]));
    assert!(
        plain
            .set_color_mode(Depth::Indexed, Dithering::None)
            .unwrap()
    );
    assert_eq!(pixels(&plain, 0, ids[0]), [1; 80]);

    // Dithering only applies to RGBA sources.
    let gray_image = image(10, Depth::Grayscale, &[128, 255].repeat(80));
    let (mut grayscale, ids) = sprite(Depth::Grayscale, true, &[&[gray_image]]);
    grayscale.palettes.insert(0, palette(&[BLACK, WHITE]));
    assert!(
        grayscale
            .set_color_mode(Depth::Indexed, Dithering::Ordered)
            .unwrap()
    );
    assert_eq!(pixels(&grayscale, 0, ids[0]), [1; 80]);
}

#[test]
fn indexed_conversions_keep_transparency_on_transparent_layers() {
    let half_blue = [0, 0, 255, 128];
    let colors = palette(&[BLACK, RED, half_blue]);
    let make = || {
        let (mut sprite, ids) = sprite(
            Depth::Indexed,
            true,
            &[&[
                image(2, Depth::Indexed, &[0, 1]),
                image(2, Depth::Indexed, &[0, 2]),
            ]],
        );
        sprite.palettes.insert(0, colors.clone());
        (sprite, ids)
    };

    // Index 0 is a color on the background layer and transparent above it.
    let (mut to_rgba, ids) = make();
    assert!(
        to_rgba
            .set_color_mode(Depth::Rgba, Dithering::None)
            .unwrap()
    );
    assert_eq!(pixels(&to_rgba, 0, ids[0]), [BLACK, RED].concat());
    assert_eq!(pixels(&to_rgba, 0, ids[1]), [CLEAR, half_blue].concat());
    assert_eq!(to_rgba.palette(0), colors.as_slice());

    let (mut to_gray, ids) = make();
    assert!(
        to_gray
            .set_color_mode(Depth::Grayscale, Dithering::None)
            .unwrap()
    );
    assert_eq!(pixels(&to_gray, 0, ids[0]), [0, 255, 54, 255]);
    assert_eq!(pixels(&to_gray, 0, ids[1]), [0, 0, 18, 128]);

    // The low-level conversion with an explicit palette.
    let source = IndexedPalette {
        palette: &colors,
        transparent: 1,
        background: false,
    };
    let converted = convert_pixel_format(
        &image(3, Depth::Indexed, &[0, 1, 2]),
        source,
        Depth::Rgba,
        Dithering::Ordered,
        None,
        0,
    )
    .unwrap();
    assert_eq!(converted.to_bytes(), [BLACK, CLEAR, half_blue].concat());
}

#[test]
fn indexed_conversion_needs_a_palette() {
    let (mut sprite, _) = sprite(Depth::Rgba, false, &[&[rgba(1, &[RED])]]);
    let before = sprite.clone();
    assert!(
        sprite
            .set_color_mode(Depth::Indexed, Dithering::None)
            .is_err()
    );
    assert_eq!(sprite, before);
}

#[test]
fn palette_optimizer_keeps_up_to_256_exact_colors() {
    let half_green = [0, 255, 0, 128];
    let feed = |with_alpha| {
        let mut optimizer = PaletteOptimizer::new();
        optimizer.feed_image(&rgba(5, &[RED, RED, CLEAR, BLUE, half_green]), with_alpha);
        optimizer
    };
    let opaque = feed(false);
    // The mask entry is opaque black and the rest move up past it.
    assert_eq!(opaque.calculate(4, Some(0)), [BLACK, RED, BLUE, GREEN]);
    assert_eq!(opaque.calculate(4, None), [RED, BLUE, GREEN]);
    assert_eq!(opaque.calculate(4, Some(9)), [RED, BLUE, GREEN]);
    // LibreSprite's remap leaves its unmapped last entry at 0, which drops the
    // first color when the mask index is not 0.
    assert_eq!(opaque.calculate(4, Some(1)), [BLACK, BLACK, BLUE, GREEN]);
    assert_eq!(feed(true).calculate(4, None), [RED, BLUE, half_green]);

    let mut grayscale = PaletteOptimizer::new();
    grayscale.feed_image(&image(2, Depth::Grayscale, &[100, 50, 7, 0]), true);
    assert_eq!(grayscale.calculate(2, None), [[100, 100, 100, 50]]);

    let empty = PaletteOptimizer::new();
    assert_eq!(empty.calculate(4, Some(0)), [BLACK]);
    assert_eq!(empty.calculate(4, None), [BLACK]);

    // 256 different colors, all in histogram cell (0, 0, 0, 31).
    let mut optimizer = PaletteOptimizer::new();
    let colors: Vec<Rgba> = (0..8)
        .flat_map(|r| (0..4).flat_map(move |g| (0..8).map(move |b| [r, g, b, 255])))
        .collect();
    for &color in &colors {
        optimizer.feed_color(color);
    }
    assert_eq!(optimizer.calculate(256, None), colors);
    // A 257th color switches to the median cut, which has a single cell.
    optimizer.feed_color([0, 0, 0, 254]);
    assert_eq!(optimizer.calculate(256, None), [BLACK]);
}

#[test]
fn median_cut_splits_where_the_points_balance() {
    // Black twice, red and blue. The first box shrinks to r 0..31, g 0,
    // b 0..31, a 31 and splits along red after the r = 0 plane (3 points
    // against 1). The larger box (volume 992) gives red; the other gives
    // b = 31 / 3 = 10 cells, 255 * 10 / 31 = 82.
    let mut optimizer = PaletteOptimizer::new();
    for color in [BLACK, RED, BLACK, BLUE] {
        optimizer.feed_color(color);
    }
    let blueish = [0, 0, 82, 255];
    assert_eq!(optimizer.calculate(2, None), [RED, blueish]);
    assert_eq!(optimizer.calculate(3, Some(0)), [BLACK, RED, blueish]);
    // One box is the mean of every sample: 31 / 4 = 7 cells, 57.
    assert_eq!(optimizer.calculate(1, None), [[57, 0, 57, 255]]);
}

#[test]
fn create_palette_renders_every_frame() {
    let hidden = rgba(2, &[GREEN, GREEN]);
    let frames: [&[Image]; 2] = [
        &[rgba(2, &[BLACK, RED]), hidden.clone()],
        &[rgba(2, &[BLACK, BLUE]), hidden],
    ];
    let blueish = [0, 0, 82, 255];

    let (mut layered, ids) = sprite(Depth::Rgba, false, &frames);
    layered.set_layer_visible(ids[1], false).unwrap();
    // The transparent index 0 is kept as black.
    assert_eq!(
        layered.create_palette(0..=1, 3, false).unwrap(),
        [BLACK, RED, blueish]
    );
    assert_eq!(
        layered.create_palette(0..=0, 3, false).unwrap(),
        [BLACK, BLACK, RED]
    );

    // A background layer with another layer still needs the transparent
    // index; a lone background layer does not.
    let (mut flat, ids) = sprite(Depth::Rgba, true, &frames);
    flat.set_layer_visible(ids[1], false).unwrap();
    assert_eq!(
        flat.create_palette(0..=1, 3, false).unwrap(),
        [BLACK, RED, blueish]
    );
    flat.remove_layer(ids[1]).unwrap();
    assert_eq!(
        flat.create_palette(0..=1, 2, false).unwrap(),
        [RED, blueish]
    );
}
