// SPDX-License-Identifier: GPL-2.0-only

//! Brightness/Contrast, a clean-room filter written from Aseprite's public
//! scripting reference for `app.command.BrightnessContrast` and the common
//! brightness and contrast curve. See
//! `docs/migration/coverage/upstream-filters.md` for the formula.

use std::f64::consts::FRAC_PI_4;

use pixelee_core::Depth;
use pixelee_core::ink::Pixel;

use super::{Context, color_curve};

/// Brightness and contrast, each in `-100..=100`.
///
/// Each targeted channel value `v` in `0.0..=1.0` first moves toward white
/// (`v + (1 - v) * b`) or black (`v * (1 + b)`) by the brightness `b`, then
/// stretches around the middle: `(v - 0.5) * tan((c + 1) * PI / 4) + 0.5`
/// for the contrast `c`, with both as shares of 100. The result clamps to
/// the channel range. Minimum contrast makes every value middle gray and
/// maximum contrast is a threshold at the middle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BrightnessContrast {
    brightness: i8,
    contrast: i8,
}

impl BrightnessContrast {
    /// Both amounts clamp to `-100..=100`.
    pub fn new(brightness: i32, contrast: i32) -> Self {
        Self {
            brightness: brightness.clamp(-100, 100) as i8,
            contrast: contrast.clamp(-100, 100) as i8,
        }
    }

    pub fn brightness(&self) -> i32 {
        self.brightness.into()
    }

    pub fn contrast(&self) -> i32 {
        self.contrast.into()
    }

    /// The new value of every channel value.
    pub fn map(&self) -> [u8; 256] {
        let brightness = f64::from(self.brightness) / 100.0;
        let contrast = f64::from(self.contrast) / 100.0;
        // `tan(PI / 4)` is not exactly 1 in floating point.
        let slant = if self.contrast == 0 {
            1.0
        } else {
            ((contrast + 1.0) * FRAC_PI_4).tan()
        };
        let mut map = [0; 256];
        for (value, slot) in map.iter_mut().enumerate() {
            let mut value = value as f64 / 255.0;
            value = if brightness < 0.0 {
                value * (1.0 + brightness)
            } else {
                value + (1.0 - value) * brightness
            };
            value = (value - 0.5) * slant + 0.5;
            *slot = (value * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        map
    }

    pub(super) fn pixel(
        &self,
        context: &mut Context<'_, '_>,
        map: &[u8; 256],
        source: Pixel,
    ) -> Pixel {
        if *self == Self::default() || transparent(context, source) {
            return source;
        }
        color_curve::pixel(context, map, source)
    }
}

/// Whether a pixel is fully clear. Color adjustments leave clear pixels
/// alone, so they do not grow the cel over the clear canvas around it.
pub(super) fn transparent(context: &Context<'_, '_>, pixel: Pixel) -> bool {
    match context.depth() {
        Depth::Rgba => pixel[3] == 0,
        Depth::Grayscale => pixel[1] == 0,
        Depth::Indexed => context.entry(pixel[0])[3] == 0,
    }
}
