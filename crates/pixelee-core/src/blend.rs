// SPDX-License-Identifier: GPL-2.0-only
// Blend formulas follow the Aseprite document library (MIT), copyright 2001-2015 David Capello.
// Addition, Subtract and Divide use the standard formulas, written without upstream source.

use crate::{BlendMode, Rgba};
use BlendMode::*;

pub(crate) fn multiply(a: i32, b: i32) -> i32 {
    (a * b + 127) / 255
}

pub(crate) fn rgba(dst: Rgba, mut src: Rgba, opacity: u8, mode: BlendMode) -> Rgba {
    if src[3] == 0 || opacity == 0 {
        return dst;
    }
    match mode {
        Normal => {}
        Hue | Saturation | Color | Luminosity => {
            let d = [dst[0], dst[1], dst[2]].map(|value| f64::from(value) / 255.0);
            let s = [src[0], src[1], src[2]].map(|value| f64::from(value) / 255.0);
            let color = match mode {
                Hue => set_luma(set_saturation(s, saturation(d)), luma(d)),
                Saturation => set_luma(set_saturation(d, saturation(s)), luma(d)),
                Color => set_luma(s, luma(d)),
                _ => set_luma(d, luma(s)),
            };
            for channel in 0..3 {
                src[channel] = (255.0 * color[channel]) as u8;
            }
        }
        _ => {
            for channel in 0..3 {
                src[channel] = component(dst[channel].into(), src[channel].into(), mode) as u8;
            }
        }
    }
    let alpha = multiply(src[3].into(), opacity.into());
    if dst[3] == 0 {
        return [src[0], src[1], src[2], alpha as u8];
    }
    let out_alpha = i32::from(dst[3]) + alpha - multiply(dst[3].into(), alpha);
    let interpolate = |channel: usize| {
        let d = i32::from(dst[channel]);
        let s = i32::from(src[channel]);
        (d + (s - d) * alpha / out_alpha) as u8
    };
    [
        interpolate(0),
        interpolate(1),
        interpolate(2),
        out_alpha as u8,
    ]
}

fn component(d: i32, s: i32, mode: BlendMode) -> i32 {
    let screen = |d, s| d + s - multiply(d, s);
    let hard_light = |d, s| {
        if s < 128 {
            multiply(d, 2 * s)
        } else {
            screen(d, 2 * s - 255)
        }
    };
    match mode {
        Multiply => multiply(d, s),
        Screen => screen(d, s),
        Overlay => hard_light(s, d),
        Darken => d.min(s),
        Lighten => d.max(s),
        ColorDodge if d == 0 => 0,
        ColorDodge if d + s >= 255 => 255,
        ColorDodge => (d * 255 + (255 - s) / 2) / (255 - s),
        ColorBurn if d == 255 => 255,
        ColorBurn if d + s <= 255 => 0,
        ColorBurn => 255 - ((255 - d) * 255 + s / 2) / s,
        HardLight => hard_light(d, s),
        SoftLight => {
            let b = f64::from(d) / 255.0;
            let s = f64::from(s) / 255.0;
            ((b - (1.0 - 2.0 * s) * b * (1.0 - b)) * 255.0).round() as i32
        }
        Difference => (d - s).abs(),
        Exclusion => d + s - 2 * multiply(d, s),
        Addition => (d + s).min(255),
        Subtract => (d - s).max(0),
        // Black stays black, and dividing by black or a darker top saturates to white.
        Divide if d == 0 => 0,
        Divide if d >= s => 255,
        Divide => (d * 255 + s / 2) / s,
        _ => s,
    }
}

fn luma([r, g, b]: [f64; 3]) -> f64 {
    0.3 * r + 0.59 * g + 0.11 * b
}

fn saturation([r, g, b]: [f64; 3]) -> f64 {
    r.max(g).max(b) - r.min(g).min(b)
}

fn set_saturation(color: [f64; 3], target: f64) -> [f64; 3] {
    let minimum = color.into_iter().fold(f64::INFINITY, f64::min);
    let spread = saturation(color);
    if spread == 0.0 {
        [0.0; 3]
    } else {
        color.map(|value| (value - minimum) * target / spread)
    }
}

fn set_luma(color: [f64; 3], target: f64) -> [f64; 3] {
    let difference = target - luma(color);
    let mut adjusted = color.map(|value| value + difference);
    let minimum = adjusted.into_iter().fold(f64::INFINITY, f64::min);
    let maximum = adjusted.into_iter().fold(f64::NEG_INFINITY, f64::max);
    if minimum < 0.0 {
        adjusted = adjusted.map(|value| target + (value - target) * target / (target - minimum));
    }
    if maximum > 1.0 {
        adjusted =
            adjusted.map(|value| target + (value - target) * (1.0 - target) / (maximum - target));
    }
    adjusted
}
