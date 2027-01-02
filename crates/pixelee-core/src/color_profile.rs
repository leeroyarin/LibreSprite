// SPDX-License-Identifier: GPL-2.0-only

use crate::{CelData, Depth, Error, Image, MAX_IMAGE_BYTES, Result, Sprite};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorProfileKind {
    Unspecified,
    Srgb,
    Icc,
}

/// How colours outside the destination gamut are mapped by an ICC conversion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderingIntent {
    #[default]
    Perceptual,
    RelativeColorimetric,
    Saturation,
    AbsoluteColorimetric,
}

impl RenderingIntent {
    pub const ALL: [Self; 4] = [
        Self::Perceptual,
        Self::RelativeColorimetric,
        Self::Saturation,
        Self::AbsoluteColorimetric,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Perceptual => "Perceptual",
            Self::RelativeColorimetric => "Relative colorimetric",
            Self::Saturation => "Saturation",
            Self::AbsoluteColorimetric => "Absolute colorimetric",
        }
    }

    fn cms(self) -> moxcms::RenderingIntent {
        match self {
            Self::Perceptual => moxcms::RenderingIntent::Perceptual,
            Self::RelativeColorimetric => moxcms::RenderingIntent::RelativeColorimetric,
            Self::Saturation => moxcms::RenderingIntent::Saturation,
            Self::AbsoluteColorimetric => moxcms::RenderingIntent::AbsoluteColorimetric,
        }
    }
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

    /// Whether colours can be converted from or to this profile: sRGB, fixed-gamma sRGB, or
    /// an ICC profile that parses as RGB.
    pub fn can_convert(&self) -> bool {
        self.kind == ColorProfileKind::Srgb || self.cms().is_some()
    }

    fn cms(&self) -> Option<moxcms::ColorProfile> {
        match self.kind {
            ColorProfileKind::Unspecified => None,
            ColorProfileKind::Srgb => {
                let mut profile = moxcms::ColorProfile::new_srgb();
                if let Some(gamma) = self.fixed_gamma() {
                    let curve = moxcms::ToneReprCurve::Parametric(vec![gamma as f32]);
                    profile.red_trc = Some(curve.clone());
                    profile.green_trc = Some(curve.clone());
                    profile.blue_trc = Some(curve);
                    profile.cicp = None;
                }
                Some(profile)
            }
            ColorProfileKind::Icc => moxcms::ColorProfile::new_from_slice(self.icc_bytes()?)
                .ok()
                .filter(|profile| profile.color_space == moxcms::DataColorSpace::Rgb),
        }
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
    /// Converts stored colours with the default rendering intent.
    pub fn convert_color_profile(&mut self, target: ColorProfile) -> Result<()> {
        self.convert_color_profile_with(target, RenderingIntent::default())
    }

    /// Converts stored colours to `target`, preserving alpha and palette indices. Conversions
    /// between sRGB curves use an exact table; conversions with an ICC profile use `intent`.
    pub fn convert_color_profile_with(
        &mut self,
        target: ColorProfile,
        intent: RenderingIntent,
    ) -> Result<()> {
        let source = self
            .color_profile()
            .ok_or(Error::Invalid("Assign a source color profile first"))?;
        if source == &target {
            return Ok(());
        }
        if !source.can_convert() || !target.can_convert() {
            return Err(Error::Invalid(
                "Conversion requires sRGB, fixed-gamma sRGB or an RGB ICC profile",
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
        let converter =
            if source.kind() == ColorProfileKind::Srgb && target.kind() == ColorProfileKind::Srgb {
                Converter::Table(Box::new(std::array::from_fn(|channel| {
                    let linear = decode(channel as f64 / 255.0, source.fixed_gamma());
                    (encode(linear, target.fixed_gamma()).clamp(0.0, 1.0) * 255.0).round() as u8
                })))
            } else {
                if self.depth == Depth::Grayscale {
                    return Err(Error::Invalid(
                        "Convert grayscale sprites between sRGB profiles only",
                    ));
                }
                let (Some(from), Some(to)) = (source.cms(), target.cms()) else {
                    return Err(Error::Invalid("The color profile could not be read"));
                };
                let options = moxcms::TransformOptions {
                    rendering_intent: intent.cms(),
                    allow_use_cicp_transfer: false,
                    ..Default::default()
                };
                let transform = from
                    .create_transform_8bit(moxcms::Layout::Rgba, &to, moxcms::Layout::Rgba, options)
                    .map_err(|_| Error::Invalid("The color profiles cannot be converted"))?;
                Converter::Cms(transform)
            };
        for palette in self.palettes.values_mut() {
            let mut pixels: Vec<u8> = palette.iter().flat_map(|entry| entry.color).collect();
            converter.rgba(&mut pixels)?;
            for (entry, pixel) in palette.iter_mut().zip(pixels.chunks_exact(4)) {
                entry.color[..3].copy_from_slice(&pixel[..3]);
            }
        }
        if self.depth != Depth::Indexed {
            for frame in &mut self.frames {
                for cel in frame.cels.values_mut() {
                    if let CelData::Pixels(image) = &mut cel.data {
                        convert_image(image, &converter)?;
                    }
                }
            }
            for tileset in &mut self.tilesets {
                for index in 1..tileset.tiles().len() {
                    if let Some(image) = tileset.tile_mut(index).and_then(crate::Tile::image_mut) {
                        convert_image(image, &converter)?;
                    }
                }
            }
        }
        self.set_color_profile(Some(target));
        Ok(())
    }
}

enum Converter {
    /// Maps each colour channel on its own, for conversions between sRGB curves.
    Table(Box<[u8; 256]>),
    Cms(Arc<moxcms::Transform8BitExecutor>),
}

impl Converter {
    /// Converts RGBA pixels in place and keeps their alpha.
    fn rgba(&self, pixels: &mut [u8]) -> Result<()> {
        match self {
            Self::Table(table) => {
                for pixel in pixels.chunks_exact_mut(4) {
                    convert_channels(&mut pixel[..3], table);
                }
            }
            Self::Cms(transform) => {
                let mut out = vec![0; pixels.len()];
                transform
                    .transform(pixels, &mut out)
                    .map_err(|_| Error::Invalid("The color profiles cannot be converted"))?;
                for (pixel, converted) in pixels.chunks_exact_mut(4).zip(out.chunks_exact(4)) {
                    pixel[..3].copy_from_slice(&converted[..3]);
                }
            }
        }
        Ok(())
    }
}

fn convert_image(image: &mut Image, converter: &Converter) -> Result<()> {
    match (image.depth(), converter) {
        (Depth::Rgba, _) => {
            let mut row = Vec::with_capacity(usize::from(image.width()) * 4);
            for y in 0..image.height() {
                row.clear();
                for x in 0..image.width() {
                    row.extend_from_slice(image.pixel(x, y).unwrap_or(&[0; 4]));
                }
                converter.rgba(&mut row)?;
                for (x, pixel) in (0..image.width()).zip(row.chunks_exact(4)) {
                    image.set_pixel(x, y, pixel);
                }
            }
        }
        (Depth::Grayscale, Converter::Table(table)) => {
            for y in 0..image.height() {
                for x in 0..image.width() {
                    if let Some(&[value, alpha]) = image.pixel(x, y) {
                        image.set_pixel(x, y, &[table[usize::from(value)], alpha]);
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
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

#[cfg(test)]
#[test]
fn icc_conversion_uses_the_profiles_and_the_rendering_intent() {
    use crate::{Cel, PaletteEntry};

    let p3 = ColorProfile::icc(moxcms::ColorProfile::new_display_p3().encode().unwrap()).unwrap();
    assert!(p3.can_convert());
    let gray = moxcms::ColorProfile::new_gray_with_gamma(2.2)
        .encode()
        .unwrap();
    assert!(
        !ColorProfile::icc(gray).unwrap().can_convert(),
        "only RGB ICC profiles convert"
    );

    let close = |actual: &[u8], expected: [u8; 4]| {
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(&a, e)| a.abs_diff(e) <= 2),
            "{actual:?} is not close to {expected:?}"
        );
    };
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let layer = sprite.layers()[0].id();
    let mut image = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    assert!(image.set_pixel(0, 0, &[255, 0, 0, 128]));
    sprite.set_cel(0, layer, Cel::image(image)).unwrap();
    sprite.palettes.insert(
        0,
        vec![PaletteEntry {
            color: [0, 255, 0, 7],
            name: None,
        }],
    );
    sprite.set_color_profile(Some(ColorProfile::srgb()));

    // Every intent converts; sRGB red is about (234, 51, 35) in Display P3, and alpha stays.
    for intent in RenderingIntent::ALL {
        let mut copy = sprite.clone();
        copy.convert_color_profile_with(p3.clone(), intent).unwrap();
        assert_eq!(copy.color_profile(), Some(&p3));
        close(
            copy.image(0, layer).unwrap().pixel(0, 0).unwrap(),
            [234, 51, 35, 128],
        );
        close(&copy.palette(0)[0].color, [117, 252, 76, 7]);
    }
    sprite
        .convert_color_profile_with(p3.clone(), RenderingIntent::RelativeColorimetric)
        .unwrap();
    sprite.convert_color_profile(ColorProfile::srgb()).unwrap();
    close(
        sprite.image(0, layer).unwrap().pixel(0, 0).unwrap(),
        [255, 0, 0, 128],
    );

    // A fixed-gamma source goes through the ICC engine with its own curve.
    let mut linear = Sprite::blank(1, 1, Depth::Indexed).unwrap();
    linear.palettes.insert(
        0,
        vec![PaletteEntry {
            color: [55, 0, 0, 255],
            name: None,
        }],
    );
    linear.set_color_profile(Some(ColorProfile::linear_srgb()));
    let srgb_icc = ColorProfile::icc(moxcms::ColorProfile::new_srgb().encode().unwrap()).unwrap();
    linear.convert_color_profile(srgb_icc).unwrap();
    close(&linear.palette(0)[0].color, [128, 0, 0, 255]);

    // Grayscale sprites convert only between sRGB curves.
    let mut gray = Sprite::blank(1, 1, Depth::Grayscale).unwrap();
    gray.set_color_profile(Some(ColorProfile::srgb()));
    assert!(gray.convert_color_profile(p3).is_err());
    assert_eq!(gray.color_profile(), Some(&ColorProfile::srgb()));
}
