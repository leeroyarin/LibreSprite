// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/tools/ink_processing.h`, `src/doc/blend_funcs.cpp` and
//! `src/doc/palette.cpp`.

use pixelee_core::ink::{find_bestfit, find_exact_match};
use pixelee_core::{
    Depth, Ink, InkPaint, LayerFlag, LayerId, PaletteEntry, Rgba, Sprite, TiledMode,
};

const BLACK: Rgba = [0, 0, 0, 255];
const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const PURPLE: Rgba = [128, 0, 128, 255];

fn palette(colors: &[Rgba]) -> Vec<PaletteEntry> {
    colors
        .iter()
        .map(|&color| PaletteEntry { color, name: None })
        .collect()
}

/// A 3 by 3 sprite with the given pixels, row by row, in the sprite format.
fn make(depth: Depth, pixels: &[&[u8]]) -> (Sprite, LayerId) {
    let mut sprite = Sprite::blank(3, 3, depth).unwrap();
    sprite
        .palettes
        .insert(0, palette(&[BLACK, RED, BLUE, PURPLE]));
    let layer = sprite.layer_id_at(0).unwrap();
    let values: Vec<_> = pixels
        .iter()
        .enumerate()
        .map(|(index, pixel)| {
            let mut value = [0; 4];
            value[..pixel.len()].copy_from_slice(pixel);
            (((index % 3) as u16, (index / 3) as u16), value)
        })
        .collect();
    sprite.paint_native(0, layer, &values).unwrap();
    (sprite, layer)
}

fn ink(ink: Ink, primary: Rgba, secondary: Rgba, opacity: u8) -> InkPaint {
    InkPaint {
        ink,
        primary,
        secondary,
        opacity,
        tiled: TiledMode::default(),
    }
}

/// The new value at one point, in the sprite format, or `None` when the ink
/// leaves the pixel alone.
fn at(sprite: &Sprite, layer: LayerId, point: (u16, u16), paint: &InkPaint) -> Option<Vec<u8>> {
    let channels = sprite.depth.channels();
    sprite
        .ink_pixels(0, layer, &[point], paint)
        .first()
        .map(|(_, value)| value[..channels].to_vec())
}

#[test]
fn transparent_ink_blends_like_the_normal_blender() {
    let (sprite, layer) = make(
        Depth::Rgba,
        &[&[100, 50, 200, 255], &[100, 50, 200, 100], &[0, 0, 0, 0]],
    );
    let paint = ink(Ink::Transparent, [200, 100, 0, 128], BLACK, 255);
    // Sa = 128, Ra = 255, and each channel moves 128/255 of the way.
    assert_eq!(
        at(&sprite, layer, (0, 0), &paint),
        Some(vec![150, 75, 100, 255])
    );
    // Ra = 100 + 128 - 50 = 178; channels move 128/178 of the way, truncated.
    assert_eq!(
        at(&sprite, layer, (1, 0), &paint),
        Some(vec![171, 85, 57, 178])
    );
    // A transparent backdrop takes the color with its alpha times the opacity.
    assert_eq!(
        at(&sprite, layer, (2, 0), &paint),
        Some(vec![200, 100, 0, 128])
    );
    // Opacity multiplies the color alpha.
    let half = ink(Ink::Transparent, [200, 100, 0, 255], BLACK, 128);
    assert_eq!(
        at(&sprite, layer, (0, 0), &half),
        Some(vec![150, 75, 100, 255])
    );
}

#[test]
fn merge_ink_rounds_negative_steps_like_libresprite() {
    let (sprite, layer) = make(Depth::Rgba, &[&[100, 50, 200, 255], &[100, 50, 200, 200]]);
    // Erasing at half opacity: 255 + MUL_UN8(-255, 128) = 255 - 128.
    let erase = ink(Ink::Merge, [0; 4], [0; 4], 128);
    assert_eq!(
        at(&sprite, layer, (0, 0), &erase),
        Some(vec![100, 50, 200, 127])
    );
    // At full opacity nothing is left, and the color clears too.
    let erase = ink(Ink::Merge, [0; 4], [0; 4], 255);
    assert_eq!(at(&sprite, layer, (0, 0), &erase), Some(vec![0, 0, 0, 0]));
    // Every channel, alpha included, moves half way.
    let merge = ink(Ink::Merge, [200, 100, 0, 100], BLACK, 128);
    assert_eq!(
        at(&sprite, layer, (1, 0), &merge),
        Some(vec![150, 75, 100, 150])
    );
}

#[test]
fn lock_alpha_keeps_each_pixel_alpha() {
    let (sprite, layer) = make(Depth::Rgba, &[&[100, 50, 200, 100], &[0, 0, 0, 0]]);
    let paint = ink(Ink::LockAlpha, [200, 100, 0, 128], BLACK, 255);
    assert_eq!(
        at(&sprite, layer, (0, 0), &paint),
        Some(vec![171, 85, 57, 100])
    );
    assert_eq!(
        at(&sprite, layer, (1, 0), &paint),
        Some(vec![200, 100, 0, 0])
    );
}

#[test]
fn copy_ink_writes_the_color_and_keeps_background_layers_opaque() {
    let (mut sprite, layer) = make(Depth::Rgba, &[&[1, 2, 3, 4]]);
    let paint = ink(Ink::Copy, [10, 20, 30, 40], BLACK, 255);
    assert_eq!(
        at(&sprite, layer, (0, 0), &paint),
        Some(vec![10, 20, 30, 40])
    );
    sprite
        .edit_layer(layer, |layer| layer.set_flag(LayerFlag::Background, true))
        .unwrap();
    assert_eq!(
        at(&sprite, layer, (0, 0), &paint),
        Some(vec![10, 20, 30, 255])
    );
}

#[test]
fn replace_ink_merges_only_matching_pixels() {
    let (sprite, layer) = make(
        Depth::Rgba,
        &[&[255, 0, 0, 10], &[255, 0, 1, 255], &[0, 0, 0, 0]],
    );
    let paint = ink(Ink::Replace, RED, BLUE, 255);
    // Any alpha above zero matches when the color channels are equal.
    assert_eq!(at(&sprite, layer, (0, 0), &paint), Some(BLUE.to_vec()));
    assert_eq!(at(&sprite, layer, (1, 0), &paint), None);
    assert_eq!(at(&sprite, layer, (2, 0), &paint), None);
    // A transparent primary color matches transparent pixels only.
    let clear = ink(Ink::Replace, [9, 9, 9, 0], BLUE, 255);
    assert_eq!(at(&sprite, layer, (2, 0), &clear), Some(BLUE.to_vec()));
    assert_eq!(at(&sprite, layer, (0, 0), &clear), None);
}

#[test]
fn blur_averages_opaque_neighbours_and_clamps_at_the_edge() {
    let clear: &[u8] = &[0, 0, 0, 0];
    let (sprite, layer) = make(
        Depth::Rgba,
        &[
            clear,
            clear,
            clear,
            clear,
            &[90, 90, 90, 255],
            clear,
            clear,
            clear,
            &[0, 180, 30, 255],
        ],
    );
    let blur = ink(Ink::Blur, BLACK, BLACK, 255);
    // Two opaque neighbours: color = sum / 2, alpha = sum / 9 = 56.
    assert_eq!(
        at(&sprite, layer, (1, 1), &blur),
        Some(vec![81, 99, 84, 255])
    );
    // At the corner the edge repeats and only the center is opaque.
    assert_eq!(
        at(&sprite, layer, (0, 0), &blur),
        Some(vec![90, 90, 90, 28])
    );
    // With no opaque neighbour the pixel stays.
    let (empty, layer) = make(Depth::Rgba, &[clear]);
    assert_eq!(at(&empty, layer, (0, 0), &blur), Some(clear.to_vec()));
}

#[test]
fn jumble_picks_against_the_pointer_movement() {
    let left: &[u8] = &[10, 20, 30, 255];
    let other: &[u8] = &[200, 200, 200, 255];
    let (sprite, layer) = make(
        Depth::Rgba,
        &[left, other, other, left, other, other, left, other, other],
    );
    // A fast movement to the right reads pixels far to the left, which the
    // canvas edge clamps to the first column.
    let paint = ink(
        Ink::Jumble {
            speed: (40, 0),
            seed: 7,
        },
        BLACK,
        BLACK,
        255,
    );
    let points: Vec<_> = (0..3).flat_map(|y| (0..3).map(move |x| (x, y))).collect();
    for (_, value) in sprite.ink_pixels(0, layer, &points, &paint) {
        assert_eq!(&value[..], left);
    }
}

#[test]
fn shading_steps_through_the_palette_or_the_ramp() {
    let (sprite, layer) = make(Depth::Rgba, &[&RED, &BLACK, &[1, 2, 3, 255]]);
    let shade = |ramp: Vec<u8>, forward| ink(Ink::Shading { ramp, forward }, BLACK, BLACK, 255);
    assert_eq!(
        at(&sprite, layer, (0, 0), &shade(vec![], true)),
        Some(BLUE.to_vec())
    );
    assert_eq!(
        at(&sprite, layer, (0, 0), &shade(vec![], false)),
        Some(BLACK.to_vec())
    );
    // The first entry steps back to the last one.
    assert_eq!(
        at(&sprite, layer, (1, 0), &shade(vec![], false)),
        Some(PURPLE.to_vec())
    );
    // Colors outside the palette stay.
    assert_eq!(
        at(&sprite, layer, (2, 0), &shade(vec![], true)),
        Some(vec![1, 2, 3, 255])
    );
    // A ramp maps each listed entry to its neighbour and leaves the rest.
    let ramp = vec![3, 1, 0];
    assert_eq!(
        at(&sprite, layer, (0, 0), &shade(ramp.clone(), true)),
        Some(BLACK.to_vec())
    );
    assert_eq!(
        at(&sprite, layer, (0, 0), &shade(ramp.clone(), false)),
        Some(PURPLE.to_vec())
    );
    assert_eq!(
        at(&sprite, layer, (1, 0), &shade(ramp, true)),
        Some(BLACK.to_vec())
    );
}

#[test]
fn indexed_inks_blend_palette_entries_and_map_back() {
    // Entry 0 is the transparent index.
    let (sprite, layer) = make(Depth::Indexed, &[&[2], &[0], &[1], &[3]]);
    let half_red = ink(Ink::Transparent, RED, BLACK, 128);
    // Red over blue at half opacity is (128, 0, 127), closest to purple.
    assert_eq!(at(&sprite, layer, (0, 0), &half_red), Some(vec![3]));
    // Over the transparent index the result keeps half the alpha, and red
    // is still the closest entry that is not transparent.
    assert_eq!(at(&sprite, layer, (1, 0), &half_red), Some(vec![1]));
    // Lock alpha keeps a transparent pixel transparent.
    let lock = ink(Ink::LockAlpha, RED, BLACK, 128);
    assert_eq!(at(&sprite, layer, (1, 0), &lock), Some(vec![0]));
    // Erasing red at half opacity leaves alpha 127, which still maps to red.
    let erase = ink(Ink::Merge, [0; 4], [0; 4], 128);
    assert_eq!(at(&sprite, layer, (2, 0), &erase), Some(vec![1]));
    // At full opacity the eraser copies the transparent index.
    let erase = ink(Ink::Copy, [0; 4], [0; 4], 255);
    assert_eq!(at(&sprite, layer, (2, 0), &erase), Some(vec![0]));
    // Replace swaps indices; other pixels stay.
    let replace = ink(Ink::Replace, RED, BLUE, 255);
    assert_eq!(at(&sprite, layer, (0, 1), &replace), None);
    assert_eq!(at(&sprite, layer, (2, 0), &replace), Some(vec![2]));
    // Shading steps the index and wraps at the palette end.
    let shade = |forward| {
        ink(
            Ink::Shading {
                ramp: vec![],
                forward,
            },
            BLACK,
            BLACK,
            255,
        )
    };
    assert_eq!(at(&sprite, layer, (0, 0), &shade(true)), Some(vec![3]));
    assert_eq!(at(&sprite, layer, (0, 1), &shade(true)), Some(vec![0]));
    assert_eq!(at(&sprite, layer, (1, 0), &shade(false)), Some(vec![3]));
}

#[test]
fn grayscale_inks_use_the_hsv_value() {
    let (sprite, layer) = make(Depth::Grayscale, &[&[100, 255], &[0, 0]]);
    // The color's gray is its largest channel, 200.
    let paint = ink(Ink::Transparent, [200, 50, 10, 128], BLACK, 255);
    assert_eq!(at(&sprite, layer, (0, 0), &paint), Some(vec![150, 255]));
    assert_eq!(at(&sprite, layer, (1, 0), &paint), Some(vec![200, 128]));
    let copy = ink(Ink::Copy, [10, 90, 40, 255], BLACK, 255);
    assert_eq!(at(&sprite, layer, (1, 0), &copy), Some(vec![90, 255]));
}

#[test]
fn palette_search_follows_libresprite() {
    let entries = palette(&[BLACK, RED, BLUE, PURPLE, RED]);
    assert_eq!(find_exact_match(&entries, RED, None), Some(1));
    assert_eq!(find_exact_match(&entries, RED, Some(1)), Some(4));
    assert_eq!(find_exact_match(&entries, [1, 2, 3, 4], None), None);
    // Without alpha the mask index wins; otherwise the mask is skipped.
    assert_eq!(find_bestfit(&entries, [255, 0, 0, 0], Some(2)), 2);
    assert_eq!(find_bestfit(&entries, [250, 3, 0, 255], None), 1);
    assert_eq!(find_bestfit(&entries, [250, 3, 0, 255], Some(1)), 4);
    // Green differences cost the most.
    let grays = palette(&[[0, 40, 0, 255], [40, 0, 0, 255]]);
    assert_eq!(find_bestfit(&grays, [0, 0, 0, 255], None), 1);
}

#[test]
fn paint_native_writes_values_and_grows_the_cel() {
    let (mut sprite, layer) = make(Depth::Rgba, &[&RED]);
    assert!(
        sprite
            .paint_native(0, layer, &[((2, 2), BLUE), ((0, 0), RED)])
            .unwrap()
    );
    let image = sprite.image(0, layer).unwrap();
    assert_eq!((image.width(), image.height()), (3, 3));
    assert_eq!(image.pixel(2, 2), Some(BLUE.as_slice()));
    // Writing the same values again changes nothing.
    assert!(!sprite.paint_native(0, layer, &[((2, 2), BLUE)]).unwrap());
    // Transparent values outside the cel do not grow it.
    let (mut sprite, layer) = make(Depth::Rgba, &[&RED]);
    assert!(!sprite.paint_native(0, layer, &[((2, 2), [0; 4])]).unwrap());
    assert_eq!(sprite.image(0, layer).unwrap().width(), 1);
}

#[test]
fn tiled_blur_reads_across_the_edges() {
    let clear: &[u8] = &[0, 0, 0, 0];
    let (sprite, layer) = make(
        Depth::Rgba,
        &[
            clear,
            clear,
            clear,
            clear,
            clear,
            clear,
            clear,
            clear,
            &[90, 90, 90, 255],
        ],
    );
    let mut blur = ink(Ink::Blur, BLACK, BLACK, 255);
    // Without tiling the corner repeats itself and sees nothing opaque.
    assert_eq!(at(&sprite, layer, (0, 0), &blur), Some(clear.to_vec()));
    // Tiled on both axes, (-1, -1) is the opposite corner.
    blur.tiled = TiledMode { x: true, y: true };
    assert_eq!(
        at(&sprite, layer, (0, 0), &blur),
        Some(vec![90, 90, 90, 28])
    );
    // Tiled on one axis, the other still clamps.
    blur.tiled = TiledMode { x: true, y: false };
    assert_eq!(at(&sprite, layer, (0, 0), &blur), Some(clear.to_vec()));
}
