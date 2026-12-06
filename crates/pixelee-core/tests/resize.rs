// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/doc/algorithm/resize_image.cpp`, `src/doc/rgbmap.cpp` and
//! `Palette::findBestfit` in `src/doc/palette.cpp`.

use pixelee_core::resize::{
    ResizeColors, ResizeMethod, fixup_image_transparent_colors, resize_bitmap, resize_image,
};
use pixelee_core::rotate::Bitmap;
use pixelee_core::{Depth, Image, PaletteEntry, Rgba};

const CLEAR: Rgba = [0, 0, 0, 0];
const BLACK: Rgba = [0, 0, 0, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn rgba(width: u16, pixels: &[Rgba]) -> Image {
    let height = (pixels.len() / usize::from(width)) as u16;
    Image::from_bytes(width, height, Depth::Rgba, pixels.concat()).unwrap()
}

fn pixels(image: &Image) -> Vec<Rgba> {
    image
        .to_bytes()
        .chunks_exact(4)
        .map(|pixel| pixel.try_into().unwrap())
        .collect()
}

fn resized(src: &Image, w: u16, h: u16, method: ResizeMethod, colors: &ResizeColors) -> Image {
    let mut dst = Image::blank(w, h, src.depth(), 0).unwrap();
    resize_image(src, &mut dst, method, colors).unwrap();
    dst
}

fn entry(color: Rgba) -> PaletteEntry {
    PaletteEntry { color, name: None }
}

fn bits(bitmap: &Bitmap) -> Vec<bool> {
    (0..bitmap.height())
        .flat_map(|y| (0..bitmap.width()).map(move |x| (x, y)))
        .map(|(x, y)| bitmap.get(x, y))
        .collect()
}

#[test]
fn nearest_neighbor_floors_the_source_position() {
    let colors = ResizeColors::default();
    let method = ResizeMethod::NearestNeighbor;
    // x_ratio 0.5: destination columns 0..4 read 0, 0, 1, 1.
    let up = resized(&rgba(2, &[RED, GREEN]), 4, 2, method, &colors);
    assert_eq!(pixels(&up), [RED, RED, GREEN, GREEN].repeat(2));
    // x_ratio 1.5: columns 0 and 1 read floor(0) and floor(1.5).
    let down = resized(&rgba(3, &[RED, GREEN, BLUE]), 2, 1, method, &colors);
    assert_eq!(pixels(&down), [RED, GREEN]);
}

#[test]
fn bilinear_mixes_neighbors_and_truncates() {
    let colors = ResizeColors::default();
    // du = (2 - 1) / (3 - 1) = 0.5, so the middle pixel is 255 * 0.5.
    let image = resized(
        &rgba(2, &[BLACK, WHITE]),
        3,
        1,
        ResizeMethod::Bilinear,
        &colors,
    );
    assert_eq!(pixels(&image), [BLACK, [127, 127, 127, 255], WHITE]);

    let gray = Image::from_bytes(2, 1, Depth::Grayscale, vec![0, 255, 200, 255]).unwrap();
    let image = resized(&gray, 3, 1, ResizeMethod::Bilinear, &colors);
    assert_eq!(image.to_bytes(), [0, 255, 100, 255, 200, 255]);
}

#[test]
fn bilinear_indexed_maps_mixed_colors_through_the_rgb_map() {
    let palette = [
        entry(BLACK),
        entry(WHITE),
        entry([128, 128, 128, 255]),
        entry([10, 20, 30, 255]),
    ];
    let colors = ResizeColors {
        palette: &palette,
        transparent: 3,
        background: false,
        map_mask: Some(3),
    };
    // The middle mix (127, 127, 127, 255) maps to 5-bit (15, 15, 15),
    // nearest to entry 2 at (16, 16, 16).
    let image = Image::from_bytes(2, 1, Depth::Indexed, vec![0, 1]).unwrap();
    let image = resized(&image, 3, 1, ResizeMethod::Bilinear, &colors);
    assert_eq!(image.to_bytes(), [0, 2, 1]);

    // The transparent index reads with no alpha: the first pixel maps to
    // the mask, and the middle (132, 137, 142, 127) is nearest to entry 2.
    let image = Image::from_bytes(2, 1, Depth::Indexed, vec![3, 1]).unwrap();
    let image = resized(&image, 3, 1, ResizeMethod::Bilinear, &colors);
    assert_eq!(image.to_bytes(), [3, 2, 1]);
}

#[test]
fn rotsprite_resizes_whole_pixels() {
    let colors = ResizeColors::default();
    let image = rgba(2, &[RED, GREEN, BLUE, WHITE]);
    let same = resized(&image, 2, 2, ResizeMethod::RotSprite, &colors);
    assert_eq!(pixels(&same), pixels(&image));
    let up = resized(&rgba(1, &[RED]), 2, 2, ResizeMethod::RotSprite, &colors);
    assert_eq!(pixels(&up), [RED; 4]);
}

#[test]
fn resizing_needs_matching_depths() {
    let src = rgba(1, &[RED]);
    let mut dst = Image::blank(1, 1, Depth::Indexed, 0).unwrap();
    assert!(
        resize_image(
            &src,
            &mut dst,
            ResizeMethod::NearestNeighbor,
            &ResizeColors::default()
        )
        .is_err()
    );
}

#[test]
fn fixup_gives_transparent_pixels_their_neighbors_average_color() {
    let mut image = rgba(3, &[RED, CLEAR, BLUE]);
    fixup_image_transparent_colors(&mut image);
    assert_eq!(pixels(&image), [RED, [127, 0, 127, 0], BLUE]);

    // Fixed pixels stay transparent, so they never count as neighbors.
    let mut image = rgba(3, &[CLEAR, CLEAR, RED]);
    fixup_image_transparent_colors(&mut image);
    assert_eq!(pixels(&image), [CLEAR, [255, 0, 0, 0], RED]);

    let mut gray = Image::from_bytes(2, 1, Depth::Grayscale, vec![9, 0, 90, 255]).unwrap();
    fixup_image_transparent_colors(&mut gray);
    assert_eq!(gray.to_bytes(), [90, 0, 90, 255]);

    let mut indexed = Image::from_bytes(2, 1, Depth::Indexed, vec![0, 5]).unwrap();
    fixup_image_transparent_colors(&mut indexed);
    assert_eq!(indexed.to_bytes(), [0, 5]);
}

#[test]
fn bitmaps_resize_like_libresprite_masks() {
    let mut src = Bitmap::new(2, 1);
    src.set(0, 0, true);

    let mut dst = Bitmap::new(4, 1);
    resize_bitmap(&src, &mut dst, ResizeMethod::NearestNeighbor).unwrap();
    assert_eq!(bits(&dst), [true, true, false, false]);

    // `resize_image` has no bitmap case for bilinear, so it writes zeros.
    let mut dst = Bitmap::new(4, 1);
    dst.set(3, 0, true);
    resize_bitmap(&src, &mut dst, ResizeMethod::Bilinear).unwrap();
    assert_eq!(bits(&dst), [false; 4]);

    // RotSprite only copies set pixels, so set destination pixels stay.
    let mut dst = Bitmap::new(4, 1);
    for x in 0..4 {
        dst.set(x, 0, true);
    }
    resize_bitmap(&src, &mut dst, ResizeMethod::RotSprite).unwrap();
    assert_eq!(bits(&dst), [true; 4]);
}
