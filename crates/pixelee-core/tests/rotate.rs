// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's `src/fixmath`,
//! `src/doc/algorithm/rotate.cpp`, `rotsprite.cpp`, `flip_image.cpp`,
//! `shift_image.cpp` and `src/doc/primitives.cpp`.

use pixelee_core::fixmath::{fixcos, fixmul, fixsin, fixtoi, ftofix, itofix};
use pixelee_core::rotate::{
    Bitmap, Flip, Turn, flip_image, flip_image_with_mask, parallelogram, rotsprite_image,
    scale_image, shift_image_with_mask, turn_image,
};
use pixelee_core::{Depth, Image, Mask, Rect, Rgba};

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];

fn rgba(width: u16, pixels: &[Rgba]) -> Image {
    let height = (pixels.len() / usize::from(width)) as u16;
    Image::from_bytes(width, height, Depth::Rgba, pixels.concat()).unwrap()
}

fn blank(width: u16, height: u16) -> Image {
    Image::blank(width, height, Depth::Rgba, 0).unwrap()
}

fn pixels(image: &Image) -> Vec<Rgba> {
    image
        .to_bytes()
        .chunks_exact(4)
        .map(|pixel| pixel.try_into().unwrap())
        .collect()
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn fixed_point_math_rounds_like_allegro() {
    assert_eq!(ftofix(1.5), 98_304);
    assert_eq!(ftofix(-1.5), -98_304);
    assert_eq!(fixmul(itofix(3), ftofix(0.5)), ftofix(1.5));
    // fixtoi rounds halves up.
    assert_eq!(fixtoi(0x8000), 1);
    assert_eq!(fixtoi(-0x8000), 0);
    assert_eq!(fixtoi(0x7fff), 0);
    // A full circle is 256.
    assert_eq!(fixcos(0), 65_536);
    assert_eq!(fixcos(itofix(64)), 0);
    assert_eq!(fixsin(itofix(64)), 65_536);
    assert_eq!(fixcos(itofix(128)), -65_536);
}

#[test]
fn the_fast_algorithm_maps_whole_pixels() {
    let source = rgba(2, &[RED, GREEN, BLUE, WHITE]);
    // The identity.
    let mut dst = blank(2, 2);
    parallelogram(&mut dst, &source, None, [(0, 0), (2, 0), (2, 2), (0, 2)], 0);
    assert_eq!(pixels(&dst), [RED, GREEN, BLUE, WHITE]);
    // A quarter turn clockwise: the top left corner goes to the top right.
    let mut dst = blank(2, 2);
    parallelogram(&mut dst, &source, None, [(2, 0), (2, 2), (0, 2), (0, 0)], 0);
    assert_eq!(pixels(&dst), [BLUE, RED, WHITE, GREEN]);
    // A mirror swaps the left and right corners.
    let mut dst = blank(2, 2);
    parallelogram(&mut dst, &source, None, [(2, 0), (0, 0), (0, 2), (2, 2)], 0);
    assert_eq!(pixels(&dst), [GREEN, RED, WHITE, BLUE]);
    // Twice the width repeats each pixel.
    let row = rgba(2, &[RED, GREEN]);
    let mut dst = blank(4, 1);
    parallelogram(&mut dst, &row, None, [(0, 0), (4, 0), (4, 1), (0, 1)], 0);
    assert_eq!(pixels(&dst), [RED, RED, GREEN, GREEN]);
}

#[test]
fn the_fast_algorithm_skips_masked_and_transparent_pixels() {
    let source = rgba(2, &[RED, [0, 255, 0, 128]]);
    let mut dst = rgba(2, &[BLUE, BLUE]);
    // Translucent pixels blend over the destination.
    parallelogram(&mut dst, &source, None, [(0, 0), (2, 0), (2, 1), (0, 1)], 0);
    assert_eq!(pixels(&dst), [RED, [0, 128, 127, 255]]);
    // Source pixels outside the mask are skipped.
    let mut mask = Bitmap::new(2, 1);
    mask.set(1, 0, true);
    let mut dst = rgba(2, &[BLUE, BLUE]);
    let solid = rgba(2, &[RED, GREEN]);
    parallelogram(
        &mut dst,
        &solid,
        Some(&mask),
        [(0, 0), (2, 0), (2, 1), (0, 1)],
        0,
    );
    assert_eq!(pixels(&dst), [BLUE, GREEN]);
    // Indexed pixels equal to the mask color are skipped; others replace.
    let indexed = Image::from_bytes(3, 1, Depth::Indexed, vec![0, 2, 3]).unwrap();
    let mut dst = Image::from_bytes(3, 1, Depth::Indexed, vec![5, 5, 5]).unwrap();
    parallelogram(
        &mut dst,
        &indexed,
        None,
        [(0, 0), (3, 0), (3, 1), (0, 1)],
        0,
    );
    assert_eq!(dst.to_bytes(), [5, 2, 3]);
    // A mask color that is not an index copies every pixel.
    let mut dst = Image::from_bytes(3, 1, Depth::Indexed, vec![5, 5, 5]).unwrap();
    parallelogram(
        &mut dst,
        &indexed,
        None,
        [(0, 0), (3, 0), (3, 1), (0, 1)],
        u32::MAX,
    );
    assert_eq!(dst.to_bytes(), [0, 2, 3]);
}

#[test]
fn rotsprite_keeps_whole_turns_exact() {
    let source = rgba(2, &[RED, GREEN, BLUE, WHITE]);
    let mut dst = blank(2, 2);
    rotsprite_image(
        &mut dst,
        &source,
        None,
        [(0, 0), (2, 0), (2, 2), (0, 2)],
        0,
        0,
    )
    .unwrap();
    assert_eq!(pixels(&dst), [RED, GREEN, BLUE, WHITE]);
    let mut dst = blank(2, 2);
    rotsprite_image(
        &mut dst,
        &source,
        None,
        [(2, 0), (2, 2), (0, 2), (0, 0)],
        0,
        0,
    )
    .unwrap();
    assert_eq!(pixels(&dst), [BLUE, RED, WHITE, GREEN]);
}

#[test]
fn scale_image_picks_the_nearest_pixel() {
    let source = rgba(2, &[RED, GREEN]);
    // dx is (2 - 1) / (5 - 1), so the fifth pixel is the first to round up
    // past the middle.
    let mut dst = blank(5, 1);
    scale_image(&mut dst, &source, rect(0, 0, 5, 1), rect(0, 0, 2, 1), 0);
    assert_eq!(pixels(&dst), [RED, RED, GREEN, GREEN, GREEN]);
    // Same sizes copy.
    let mut dst = blank(2, 1);
    scale_image(&mut dst, &source, rect(0, 0, 2, 1), rect(0, 0, 2, 1), 0);
    assert_eq!(pixels(&dst), [RED, GREEN]);
}

#[test]
fn flips_mirror_inside_the_bounds() {
    let mut image = rgba(3, &[RED, GREEN, BLUE]);
    flip_image(&mut image, rect(0, 0, 2, 1), Flip::Horizontal);
    assert_eq!(pixels(&image), [GREEN, RED, BLUE]);
    let mut image = rgba(1, &[RED, GREEN, BLUE]);
    flip_image(&mut image, rect(0, 0, 1, 3), Flip::Vertical);
    assert_eq!(pixels(&image), [BLUE, GREEN, RED]);
    // With a mask, only selected pixels move.
    let mut image = rgba(3, &[RED, GREEN, BLUE]);
    let ends = Mask::from_spans(&[(0, 0, 0), (2, 0, 2)]);
    flip_image_with_mask(&mut image, &ends, Flip::Horizontal, &CLEAR);
    assert_eq!(pixels(&image), [BLUE, GREEN, RED]);
    // A selected pixel whose mirror is not selected becomes the background.
    let mut image = rgba(2, &[RED, GREEN, BLUE, WHITE]);
    let corner = Mask::from_spans(&[(0, 0, 1), (0, 1, 0)]);
    flip_image_with_mask(&mut image, &corner, Flip::Horizontal, &[9, 9, 9, 255]);
    assert_eq!(pixels(&image), [GREEN, RED, [9, 9, 9, 255], BLUE]);
}

#[test]
fn turns_and_shifts_move_whole_pixels() {
    let row = rgba(2, &[RED, GREEN]);
    assert_eq!(
        pixels(&turn_image(&row, Turn::Clockwise).unwrap()),
        [RED, GREEN]
    );
    assert_eq!(
        pixels(&turn_image(&row, Turn::Counterclockwise).unwrap()),
        [GREEN, RED]
    );
    assert_eq!(pixels(&turn_image(&row, Turn::Half).unwrap()), [GREEN, RED]);
    assert_eq!(turn_image(&row, Turn::Clockwise).unwrap().width(), 1);
    assert_eq!(Turn::from_degrees(-90), Some(Turn::Counterclockwise));
    assert_eq!(Turn::from_degrees(45), None);
    // Shifting wraps inside the mask bounds.
    let mut image = rgba(4, &[RED, GREEN, BLUE, WHITE]);
    let first = Mask::from_rect(rect(0, 0, 3, 1));
    shift_image_with_mask(&mut image, &first, 1, 0, 0).unwrap();
    assert_eq!(pixels(&image), [BLUE, RED, GREEN, WHITE]);
    shift_image_with_mask(&mut image, &first, -1, 0, 0).unwrap();
    assert_eq!(pixels(&image), [RED, GREEN, BLUE, WHITE]);
}

#[test]
fn bitmaps_hold_mask_pixels() {
    let mask = Mask::from_spans(&[(2, 1, 3), (3, 2, 3)]);
    let (bitmap, bounds) = Bitmap::from_mask(&mask).unwrap();
    assert_eq!(bounds, rect(2, 1, 2, 2));
    assert!(bitmap.get(0, 0) && bitmap.get(1, 0) && !bitmap.get(0, 1) && bitmap.get(1, 1));
    assert_eq!(bitmap.to_mask(2, 1), mask);
}
