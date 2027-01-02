// SPDX-License-Identifier: GPL-2.0-only

use crate::{CelData, Depth, Error, Image, MAX_IMAGE_BYTES, Result, Sprite};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorProfileKind {
    Unspecified,
    Srgb,
    Icc,
}

/// Color metadata for the stored pixel values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorProfile {
    kind: ColorProfileKind,
    fixed_gamma: Option<u32>,
    icc: Option<Arc<[u8]>>,
}

impl ColorProfile {
    const GAMMA_SCALE: f64 = 65_536.0;
    pub const FIXED_GAMMA_RANGE: std::ops::RangeInclusive<f64> =
        (1.0 / Self::GAMMA_SCALE)..=(u32::MAX as f64 / Self::GAMMA_SCALE);

    pub const fn unspecified() -> Self {
        Self {
            kind: ColorProfileKind::Unspecified,
            fixed_gamma: None,
            icc: None,
        }
    }

    pub const fn srgb() -> Self {
        Self {
            kind: ColorProfileKind::Srgb,
            fixed_gamma: None,
            icc: None,
        }
    }

    pub const fn linear_srgb() -> Self {
        Self {
            kind: ColorProfileKind::Srgb,
            fixed_gamma: Some(65_536),
            icc: None,
        }
    }

    pub fn icc(bytes: impl Into<Arc<[u8]>>) -> Result<Self> {
        let bytes = bytes.into();
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Err(Error::Invalid("invalid ICC profile size"));
        }
        Ok(Self {
            kind: ColorProfileKind::Icc,
            fixed_gamma: None,
            icc: Some(bytes),
        })
    }

    pub const fn kind(&self) -> ColorProfileKind {
        self.kind
    }

    pub fn icc_bytes(&self) -> Option<&[u8]> {
        self.icc.as_deref()
    }

    pub fn fixed_gamma(&self) -> Option<f64> {
        self.fixed_gamma
            .map(|gamma| f64::from(gamma) / Self::GAMMA_SCALE)
    }

    pub fn can_convert(&self) -> bool {
        self.kind == ColorProfileKind::Srgb
    }

    pub fn with_fixed_gamma(mut self, gamma: f64) -> Result<Self> {
        let scaled = (gamma * Self::GAMMA_SCALE).round();
        if !(1.0..=f64::from(u32::MAX)).contains(&scaled) {
            return Err(Error::Invalid("fixed gamma is outside its supported range"));
        }
        self.fixed_gamma = Some(scaled as u32);
        Ok(self)
    }
}

impl Sprite {
    /// Converts stored channels within the sRGB primaries, preserving alpha and tile indices.
    pub fn convert_color_profile(&mut self, target: ColorProfile) -> Result<()> {
        let source = self
            .color_profile()
            .ok_or(Error::Invalid("Assign a source color profile first"))?;
        if source == &target {
            return Ok(());
        }
        if !source.can_convert() || !target.can_convert() {
            return Err(Error::Invalid(
                "Conversion requires sRGB or a fixed-gamma sRGB profile",
            ));
        }
        if self
            .layers()
            .iter()
            .any(|layer| layer.smart_object_data().is_some())
        {
            return Err(Error::Invalid(
                "Color profile conversion does not support smart objects",
            ));
        }
        if self.depth != Depth::Indexed
            && self
                .tilesets
                .iter()
                .any(|tileset| tileset.external().is_some())
        {
            return Err(Error::Invalid(
                "Embed external tilesets before converting the color profile",
            ));
        }
        let table = std::array::from_fn(|channel| {
            let linear = decode(channel as f64 / 255.0, source.fixed_gamma());
            (encode(linear, target.fixed_gamma()).clamp(0.0, 1.0) * 255.0).round() as u8
        });
        for palette in self.palettes.values_mut() {
            for entry in palette {
                convert_channels(&mut entry.color[..3], &table);
            }
        }
        if self.depth != Depth::Indexed {
            for frame in &mut self.frames {
                for cel in frame.cels.values_mut() {
                    if let CelData::Pixels(image) = &mut cel.data {
                        convert_image(image, &table);
                    }
                }
            }
            for tileset in &mut self.tilesets {
                for index in 1..tileset.tiles().len() {
                    if let Some(image) = tileset.tile_mut(index).and_then(crate::Tile::image_mut) {
                        convert_image(image, &table);
                    }
                }
            }
        }
        self.set_color_profile(Some(target));
        Ok(())
    }
}

fn convert_image(image: &mut Image, table: &[u8; 256]) {
    let channels = match image.depth() {
        Depth::Rgba => 4,
        Depth::Grayscale => 2,
        Depth::Indexed => return,
    };
    for y in 0..image.height() {
        for x in 0..image.width() {
            if let Some(pixel) = image.pixel(x, y) {
                let mut next = [0; 4];
                next[..channels].copy_from_slice(pixel);
                convert_channels(&mut next[..channels - 1], table);
                image.set_pixel(x, y, &next[..channels]);
            }
        }
    }
}

fn convert_channels(channels: &mut [u8], table: &[u8; 256]) {
    for channel in channels {
        *channel = table[usize::from(*channel)];
    }
}

fn decode(value: f64, gamma: Option<f64>) -> f64 {
    match gamma {
        Some(exponent) => value.powf(exponent),
        None if value <= 0.04045 => value / 12.92,
        None => ((value + 0.055) / 1.055).powf(2.4),
    }
}

fn encode(value: f64, gamma: Option<f64>) -> f64 {
    match gamma {
        Some(exponent) => value.powf(1.0 / exponent),
        None if value <= 0.003_130_8 => value * 12.92,
        None => 1.055 * value.powf(1.0 / 2.4) - 0.055,
    }
}

#[cfg(test)]
#[test]
fn profile_conversion_keeps_indices_and_changes_palette_entries() {
    use crate::{Cel, PaletteEntry};

    let mut sprite = Sprite::blank(1, 1, Depth::Indexed).unwrap();
    let layer = sprite.layers()[0].id();
    let mut image = Image::blank(1, 1, Depth::Indexed, 0).unwrap();
    assert!(image.set_pixel(0, 0, &[1]));
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    sprite.palettes.insert(
        0,
        vec![
            PaletteEntry {
                color: [0; 4],
                name: None,
            },
            PaletteEntry {
                color: [64, 128, 188, 175],
                name: Some("Sample".into()),
            },
        ],
    );
    sprite.set_color_profile(Some(ColorProfile::srgb()));

    let icc = ColorProfile::icc(vec![1]).unwrap();
    assert!(sprite.convert_color_profile(icc).is_err());
    assert_eq!(sprite.color_profile(), Some(&ColorProfile::srgb()));
    assert_eq!(sprite.palette(0)[1].color, [64, 128, 188, 175]);

    sprite
        .convert_color_profile(ColorProfile::linear_srgb())
        .unwrap();
    assert_eq!(
        sprite.image(0, layer).unwrap().pixel(0, 0),
        Some([1].as_slice())
    );
    assert_eq!(sprite.palette(0)[1].color, [13, 55, 128, 175]);
    assert_eq!(sprite.palette(0)[1].name.as_deref(), Some("Sample"));
}

#[cfg(test)]
#[test]
fn profile_conversion_follows_the_curves_and_refuses_what_it_cannot_convert() {
    use crate::{Layer, PaletteEntry, SmartObject, Tileset, tileset::ExternalTileset};

    assert_eq!(ColorProfile::linear_srgb().fixed_gamma(), Some(1.0));
    assert!(ColorProfile::srgb().can_convert() && ColorProfile::linear_srgb().can_convert());
    assert!(!ColorProfile::unspecified().can_convert());
    let icc = ColorProfile::icc(vec![1]).unwrap();
    assert!(!icc.can_convert());
    let palette = |sprite: &mut Sprite, colors: &[[u8; 4]]| {
        sprite.palettes.insert(
            0,
            colors
                .iter()
                .map(|&color| PaletteEntry { color, name: None })
                .collect(),
        );
    };

    // No source, or an ICC source, refuses; the same ICC profile again changes nothing.
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    assert!(sprite.convert_color_profile(ColorProfile::srgb()).is_err());
    sprite.set_color_profile(Some(icc.clone()));
    assert!(sprite.convert_color_profile(ColorProfile::srgb()).is_err());
    sprite.convert_color_profile(icc.clone()).unwrap();
    assert_eq!(sprite.color_profile(), Some(&icc));

    // Dark sRGB channels use the linear segment of the curve.
    let mut sprite = Sprite::blank(1, 1, Depth::Indexed).unwrap();
    palette(&mut sprite, &[[5, 10, 20, 255], [200, 0, 0, 9]]);
    sprite.set_color_profile(Some(ColorProfile::srgb()));
    sprite
        .convert_color_profile(ColorProfile::linear_srgb())
        .unwrap();
    assert_eq!(sprite.palette(0)[0].color, [0, 1, 2, 255]);
    assert_eq!(sprite.palette(0)[1].color, [147, 0, 0, 9]);
    let mut sprite = Sprite::blank(1, 1, Depth::Indexed).unwrap();
    palette(&mut sprite, &[[5, 10, 0, 255]]);
    sprite.set_color_profile(Some(ColorProfile::srgb()));
    let gamma = ColorProfile::srgb().with_fixed_gamma(2.2).unwrap();
    sprite.convert_color_profile(gamma).unwrap();
    assert_eq!(sprite.palette(0)[0].color, [13, 18, 0, 255]);

    // Very dark linear values are encoded on the linear segment too.
    let mut sprite = Sprite::blank(1, 1, Depth::Indexed).unwrap();
    palette(&mut sprite, &[[5, 128, 0, 255]]);
    let gamma = ColorProfile::srgb().with_fixed_gamma(2.2).unwrap();
    sprite.set_color_profile(Some(gamma));
    sprite.convert_color_profile(ColorProfile::srgb()).unwrap();
    assert_eq!(sprite.palette(0)[0].color, [1, 129, 0, 255]);

    // RGBA tiles are converted; Smart Objects and external RGBA tilesets refuse.
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let mut tileset = Tileset::new(0, "Tiles", 1, 1, Depth::Rgba).unwrap();
    let mut tile = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    assert!(tile.set_pixel(0, 0, &[200, 0, 0, 255]));
    tileset.push_tile(tile).unwrap();
    let index = sprite.add_tileset(tileset).unwrap();
    sprite.set_color_profile(Some(ColorProfile::srgb()));
    let mut external = sprite.clone();
    external.tilesets[index].set_external(Some(ExternalTileset {
        file_id: 1,
        tileset_id: 0,
    }));
    assert!(
        external
            .convert_color_profile(ColorProfile::linear_srgb())
            .is_err()
    );
    let mut smart = sprite.clone();
    smart
        .add_layer(
            Layer::smart_object("Linked", SmartObject::new("linked.ase")),
            0,
        )
        .unwrap();
    assert!(
        smart
            .convert_color_profile(ColorProfile::linear_srgb())
            .is_err()
    );
    assert_eq!(smart.color_profile(), Some(&ColorProfile::srgb()));
    sprite
        .convert_color_profile(ColorProfile::linear_srgb())
        .unwrap();
    let tile = sprite.tileset(index).unwrap().tile(1).unwrap();
    assert_eq!(
        tile.image().unwrap().pixel(0, 0),
        Some(&[147, 0, 0, 255][..])
    );
}
