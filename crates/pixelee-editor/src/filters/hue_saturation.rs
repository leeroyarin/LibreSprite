// SPDX-License-Identifier: GPL-2.0-only

//! Hue/Saturation, a clean-room filter written from Aseprite's public
//! scripting reference for `app.command.HueSaturation` and the standard
//! RGB, HSL and HSV conversions. See
//! `docs/migration/coverage/upstream-filters.md` for the formulas.

use pixelee_core::Depth;
use pixelee_core::ink::Pixel;

use super::{Channels, Context};

/// The color model the saturation and lightness sliders work in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ColorModel {
    /// Hue, saturation and lightness.
    #[default]
    Hsl,
    /// Hue, saturation and value; the lightness slider changes the value.
    Hsv,
}

/// Shifts the hue and scales the saturation, lightness and alpha.
///
/// Saturation, lightness and alpha move a share of the way toward their
/// limit: +100 reaches the maximum and -100 reaches zero. In addition mode
/// they add the amount, as a share of the full range, and clamp instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HueSaturation {
    model: ColorModel,
    hue: i16,
    saturation: i8,
    lightness: i8,
    alpha: i8,
    addition: bool,
}

impl HueSaturation {
    /// The hue is in degrees and clamps to `-180..=180`; the other amounts
    /// clamp to `-100..=100`.
    pub fn new(model: ColorModel, hue: i32, saturation: i32, lightness: i32, alpha: i32) -> Self {
        let amount = |value: i32| value.clamp(-100, 100) as i8;
        Self {
            model,
            hue: hue.clamp(-180, 180) as i16,
            saturation: amount(saturation),
            lightness: amount(lightness),
            alpha: amount(alpha),
            addition: false,
        }
    }

    /// The same settings in addition mode or in the default relative mode.
    #[must_use]
    pub fn with_addition(self, addition: bool) -> Self {
        Self { addition, ..self }
    }

    pub fn model(&self) -> ColorModel {
        self.model
    }

    pub fn hue(&self) -> i32 {
        self.hue.into()
    }

    pub fn saturation(&self) -> i32 {
        self.saturation.into()
    }

    /// The lightness, or the value in [`ColorModel::Hsv`].
    pub fn lightness(&self) -> i32 {
        self.lightness.into()
    }

    pub fn alpha(&self) -> i32 {
        self.alpha.into()
    }

    pub fn addition(&self) -> bool {
        self.addition
    }

    /// `value` in `0.0..=1.0` moved by `amount` percent.
    fn adjust(&self, value: f64, amount: i8) -> f64 {
        let amount = f64::from(amount) / 100.0;
        if self.addition {
            (value + amount).clamp(0.0, 1.0)
        } else if amount >= 0.0 {
            value + (1.0 - value) * amount
        } else {
            value * (1.0 + amount)
        }
    }

    /// The adjusted RGB color; unchanged when only alpha moves.
    fn color(&self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        if self.hue == 0 && self.saturation == 0 && self.lightness == 0 {
            return [r, g, b];
        }
        let rgb = [r, g, b].map(|value| f64::from(value) / 255.0);
        let (hue, saturation, level) = match self.model {
            ColorModel::Hsl => rgb_to_hsl(rgb),
            ColorModel::Hsv => rgb_to_hsv(rgb),
        };
        let hue = (hue + f64::from(self.hue)).rem_euclid(360.0);
        let saturation = self.adjust(saturation, self.saturation);
        let level = self.adjust(level, self.lightness);
        let rgb = match self.model {
            ColorModel::Hsl => hsl_to_rgb(hue, saturation, level),
            ColorModel::Hsv => hsv_to_rgb(hue, saturation, level),
        };
        rgb.map(to_byte)
    }

    /// A gray value has no hue or saturation, so only the lightness (or
    /// value, which is the same for grays) moves.
    fn gray(&self, value: u8) -> u8 {
        if self.lightness == 0 {
            return value;
        }
        to_byte(self.adjust(f64::from(value) / 255.0, self.lightness))
    }

    fn alpha_value(&self, value: u8) -> u8 {
        if self.alpha == 0 {
            return value;
        }
        to_byte(self.adjust(f64::from(value) / 255.0, self.alpha))
    }

    /// Adjusts the targeted RGBA channels of a visible color.
    fn rgba(&self, context: &Context<'_, '_>, color: Pixel) -> Pixel {
        let rgb = self.color([color[0], color[1], color[2]]);
        let mut result = color;
        for (index, channel) in [Channels::RED, Channels::GREEN, Channels::BLUE]
            .into_iter()
            .enumerate()
        {
            if context.has(channel) {
                result[index] = rgb[index];
            }
        }
        if context.has(Channels::ALPHA) {
            result[3] = self.alpha_value(color[3]);
        }
        result
    }

    pub(super) fn pixel(&self, context: &mut Context<'_, '_>, source: Pixel) -> Pixel {
        if super::brightness_contrast::transparent(context, source) {
            return source;
        }
        match context.depth() {
            Depth::Rgba => self.rgba(context, source),
            Depth::Grayscale => {
                let mut result = source;
                if context.has(Channels::GRAY) {
                    result[0] = self.gray(source[0]);
                }
                if context.has(Channels::ALPHA) {
                    result[1] = self.alpha_value(source[1]);
                }
                result
            }
            // Hue has no meaning for an index, so indexed pixels always
            // change through their palette color.
            Depth::Indexed => {
                let entry = context.entry(source[0]);
                let color = self.rgba(context, entry);
                if color == entry {
                    source
                } else {
                    [context.map_color(color), 0, 0, 0]
                }
            }
        }
    }
}

fn to_byte(value: f64) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// The hue in degrees, the chroma, and the largest and smallest channel.
fn hue_chroma([r, g, b]: [f64; 3]) -> (f64, f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let chroma = max - min;
    let hue = if chroma == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / chroma + 2.0)
    } else {
        60.0 * ((r - g) / chroma + 4.0)
    };
    (hue, chroma, max, min)
}

fn rgb_to_hsl(rgb: [f64; 3]) -> (f64, f64, f64) {
    let (hue, chroma, max, min) = hue_chroma(rgb);
    let lightness = (max + min) / 2.0;
    let saturation = if chroma == 0.0 {
        0.0
    } else {
        chroma / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    (hue, saturation.min(1.0), lightness)
}

fn rgb_to_hsv(rgb: [f64; 3]) -> (f64, f64, f64) {
    let (hue, chroma, max, _) = hue_chroma(rgb);
    let saturation = if max == 0.0 { 0.0 } else { chroma / max };
    (hue, saturation, max)
}

/// RGB from a hue, a chroma and the amount added to every channel.
fn from_chroma(hue: f64, chroma: f64, add: f64) -> [f64; 3] {
    let sector = hue / 60.0;
    let x = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match sector as u8 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    [r + add, g + add, b + add]
}

fn hsl_to_rgb(hue: f64, saturation: f64, lightness: f64) -> [f64; 3] {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    from_chroma(hue, chroma, lightness - chroma / 2.0)
}

fn hsv_to_rgb(hue: f64, saturation: f64, value: f64) -> [f64; 3] {
    let chroma = value * saturation;
    from_chroma(hue, chroma, value - chroma)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every 8-bit color on a coarse grid converts to each model and back
    /// unchanged, so small adjustments are not lost to rounding.
    #[test]
    fn conversions_round_trip() {
        let values: Vec<u8> = (0..=255).step_by(5).chain([1, 127, 128, 254]).collect();
        for &r in &values {
            for &g in &values {
                for &b in &values {
                    let rgb = [r, g, b].map(|value| f64::from(value) / 255.0);
                    let (h, s, l) = rgb_to_hsl(rgb);
                    assert_eq!(hsl_to_rgb(h, s, l).map(to_byte), [r, g, b]);
                    let (h, s, v) = rgb_to_hsv(rgb);
                    assert_eq!(hsv_to_rgb(h, s, v).map(to_byte), [r, g, b]);
                }
            }
        }
    }

    #[test]
    fn primaries_have_the_standard_hue() {
        let hue = |rgb: [f64; 3]| rgb_to_hsl(rgb).0;
        assert_eq!(hue([1.0, 0.0, 0.0]), 0.0);
        assert_eq!(hue([1.0, 1.0, 0.0]), 60.0);
        assert_eq!(hue([0.0, 1.0, 0.0]), 120.0);
        assert_eq!(hue([0.0, 0.0, 1.0]), 240.0);
        assert_eq!(hue([1.0, 0.0, 1.0]), 300.0);
        assert_eq!(rgb_to_hsl([0.5, 0.5, 0.5]), (0.0, 0.0, 0.5));
        assert_eq!(rgb_to_hsv([0.5, 0.25, 0.25]), (0.0, 0.5, 0.5));
    }
}
