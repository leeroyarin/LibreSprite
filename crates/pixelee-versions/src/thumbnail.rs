// SPDX-License-Identifier: GPL-2.0-only

//! The small picture of a version: frame 0, fitted into 128 px.

use pixelee_codecs::{Result, encode_frame_bytes};
use pixelee_core::convert::{IndexedPalette, to_rgba};
use pixelee_core::resize::{ResizeColors, ResizeMethod, resize_image};
use pixelee_core::{Depth, Image, Sprite};

/// The longest side of a thumbnail.
pub const THUMBNAIL_SIZE: u32 = 128;

/// The thumbnail size of a `w` × `h` sprite: scaled so the longest side is 128, each side
/// rounded and at least 1. A sprite that already fits keeps its size.
pub fn thumbnail_size(w: u32, h: u32) -> (u32, u32) {
    let longest = w.max(h);
    if longest <= THUMBNAIL_SIZE {
        return (w, h);
    }
    let fit = |side: u32| {
        ((f64::from(side) * f64::from(THUMBNAIL_SIZE) / f64::from(longest)).round() as u32).max(1)
    };
    (fit(w), fit(h))
}

/// Frame 0 of `sprite` flattened to RGBA, scaled with nearest neighbour to
/// [`thumbnail_size`], as PNG bytes.
pub fn thumbnail_png(sprite: &Sprite) -> Result<Vec<u8>> {
    let flat = sprite.render(0, None, false)?;
    let palette = IndexedPalette {
        palette: sprite.palette(0),
        transparent: sprite.transparent,
        background: false,
    };
    let rgba = to_rgba(&flat, palette)?;
    let (w, h) = thumbnail_size(u32::from(rgba.width()), u32::from(rgba.height()));
    let mut scaled = Image::blank(w as u16, h as u16, Depth::Rgba, 0)?;
    resize_image(
        &rgba,
        &mut scaled,
        ResizeMethod::NearestNeighbor,
        &ResizeColors::default(),
    )?;
    encode_frame_bytes(&Sprite::from_image(scaled)?, 0, "png")
}
