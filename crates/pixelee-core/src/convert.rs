// SPDX-License-Identifier: GPL-2.0-only

//! Pixel format conversion without dithering, ported from
//! `render::convert_pixel_format` in LibreSprite's
//! `src/render/quantization.cpp`.

use crate::ink::RgbMap;
use crate::{Depth, Image, PaletteEntry, Result, Rgba, Sprite};

/// The palette that the pixels of an indexed image refer to.
#[derive(Clone, Copy, Debug)]
pub struct IndexedPalette<'a> {
    pub palette: &'a [PaletteEntry],
    /// The index of transparent pixels.
    pub transparent: u8,
    /// Images from background layers have no transparent index.
    pub background: bool,
}

/// `image` as RGBA, for host clipboards and other image exchange.
/// `palette` is used for indexed images.
pub fn to_rgba(image: &Image, palette: IndexedPalette) -> Result<Image> {
    convert(image, palette, Depth::Rgba, None, 0)
}

impl Sprite {
    /// `image` in this sprite's format, as LibreSprite converts a pasted
    /// image. Indexed results use the palette of `frame`, and transparent
    /// pixels become index 0. Images in the same format are kept as they
    /// are, except indexed images with a different palette.
    pub fn import_image(&self, frame: u16, image: &Image, source: IndexedPalette) -> Result<Image> {
        let source = IndexedPalette {
            background: false,
            ..source
        };
        self.import(frame, image, source, 0)
    }

    /// The pixels of a cel from another sprite in this sprite's format, like
    /// LibreSprite's `create_cel_copy`. Transparent pixels become this
    /// sprite's transparent index.
    pub fn import_cel_image(
        &self,
        frame: u16,
        image: &Image,
        source: IndexedPalette,
    ) -> Result<Image> {
        self.import(frame, image, source, self.transparent)
    }

    fn import(
        &self,
        frame: u16,
        image: &Image,
        source: IndexedPalette,
        new_mask: u8,
    ) -> Result<Image> {
        let palette = self.palette(frame);
        let same_palette = source.palette.len() == palette.len()
            && source
                .palette
                .iter()
                .zip(palette)
                .all(|(a, b)| a.color == b.color);
        if image.depth() == self.depth && (self.depth != Depth::Indexed || same_palette) {
            return Ok(image.clone());
        }
        // Like `Sprite::rgbMap`, which has no mask once there is a
        // background layer.
        let has_background = self.layers().iter().any(crate::Layer::background);
        let mask = (!has_background).then_some(self.transparent);
        let mut rgbmap = RgbMap::new(palette, mask);
        convert(image, source, self.depth, Some(&mut rgbmap), new_mask)
    }
}

/// LibreSprite's `rgba_luma`.
fn luma([r, g, b, _]: Rgba) -> u8 {
    ((u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000) / 10000) as u8
}

pub(crate) fn convert(
    image: &Image,
    source: IndexedPalette,
    depth: Depth,
    mut rgbmap: Option<&mut RgbMap>,
    new_mask: u8,
) -> Result<Image> {
    let entry = |index: u8| {
        source
            .palette
            .get(usize::from(index))
            .map_or([0; 4], |entry| entry.color)
    };
    let transparent = |index: u8| !source.background && index == source.transparent;
    let mut map = |color: Rgba| match rgbmap.as_deref_mut() {
        Some(rgbmap) => rgbmap.map_color(color),
        None => unreachable!("conversions to indexed have an RgbMap"),
    };
    let mut bytes = Vec::with_capacity(
        usize::from(image.width()) * usize::from(image.height()) * depth.channels(),
    );
    for y in 0..image.height() {
        for x in 0..image.width() {
            let pixel = image.pixel(x, y).expect("inside the image");
            let rgba: Rgba = match image.depth() {
                Depth::Rgba => pixel.try_into().expect("four channels"),
                Depth::Grayscale => [pixel[0], pixel[0], pixel[0], pixel[1]],
                Depth::Indexed => entry(pixel[0]),
            };
            match (image.depth(), depth) {
                (Depth::Indexed, _) if transparent(pixel[0]) => match depth {
                    Depth::Rgba => bytes.extend([0; 4]),
                    Depth::Grayscale => bytes.extend([0; 2]),
                    Depth::Indexed => bytes.push(new_mask),
                },
                (Depth::Indexed, Depth::Indexed) => bytes.push(map(rgba)),
                (from, to) if from == to => bytes.extend_from_slice(pixel),
                (_, Depth::Rgba) => bytes.extend(rgba),
                (_, Depth::Grayscale) => bytes.extend([luma(rgba), rgba[3]]),
                (_, Depth::Indexed) if rgba[3] == 0 => bytes.push(new_mask),
                (_, Depth::Indexed) => bytes.push(map(rgba)),
            }
        }
    }
    Image::from_bytes(image.width(), image.height(), depth, bytes)
}
