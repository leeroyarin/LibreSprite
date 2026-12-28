// SPDX-License-Identifier: GPL-2.0-only

//! Shade quantisation, the outline ring and source-over blending.

use super::math::{Vec3, dot, scale, unit};
use super::render::{Settings, light_direction};

pub(crate) fn luminance(c: Vec3) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The darkest and brightest light a lit pixel can get in this scene, as luminance.
pub(crate) fn light_bounds(s: &Settings) -> (f32, f32) {
    let mut point = 0.0;
    let mut directional = Vec::new();
    for light in s.lights.iter().filter(|l| l.enabled) {
        let weight = luminance(light.color) * light.intensity;
        if weight <= 0.0 {
            continue;
        }
        if light.point {
            point += weight;
        } else {
            directional.push((light_direction(light), weight));
        }
    }
    // The brightest directional sum is near a light or between lights: try each light's
    // direction and the 26 axis and diagonal normals.
    let mut normals: Vec<Vec3> = directional.iter().map(|d| d.0).collect();
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                if (x, y, z) != (0, 0, 0) {
                    normals.push(unit([x as f32, y as f32, z as f32]));
                }
            }
        }
    }
    let best = normals
        .into_iter()
        .map(|n| {
            directional
                .iter()
                .map(|&(d, w)| dot(n, d).max(0.0) * w)
                .sum::<f32>()
        })
        .fold(0.0, f32::max);
    (s.ambient, s.ambient + point + best)
}

/// Snaps `light` to one of `shades` perceptual steps between `low` and `high`, keeping its tint.
pub(crate) fn quantize(light: Vec3, low: f32, high: f32, shades: u32) -> Vec3 {
    let span = high - low;
    if span <= 1e-6 {
        return light;
    }
    let l = luminance(light);
    let f = ((l - low) / span).clamp(0.0, 1.0);
    let steps = (shades - 1) as f32;
    let q = (f.powf(1.0 / 2.2) * steps).round() / steps;
    let target = low + q.powf(2.2) * span;
    if l > 1e-6 {
        scale(light, target / l)
    } else {
        [target; 3]
    }
}

/// Empty pixels within `radius` of a covered one.
pub(crate) fn outline(covered: &[bool], width: usize, height: usize, radius: i32) -> Vec<bool> {
    let mut offsets = Vec::new();
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= radius * radius {
                offsets.push((dx, dy));
            }
        }
    }
    let mut ring = vec![false; covered.len()];
    for y in 0..height {
        for x in 0..width {
            if covered[y * width + x] {
                continue;
            }
            ring[y * width + x] = offsets.iter().any(|&(dx, dy)| {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                (0..width as i32).contains(&nx)
                    && (0..height as i32).contains(&ny)
                    && covered[ny as usize * width + nx as usize]
            });
        }
    }
    ring
}

/// Draws `src`, which must not be fully transparent, over the RGBA pixel `dst`.
pub(crate) fn blend_over(dst: &mut [u8], src: [u8; 4]) {
    let sa = f32::from(src[3]) / 255.0;
    let da = f32::from(dst[3]) / 255.0;
    let out = sa + da * (1.0 - sa);
    for c in 0..3 {
        let value =
            (f32::from(src[c]) / 255.0 * sa + f32::from(dst[c]) / 255.0 * da * (1.0 - sa)) / out;
        dst[c] = (value * 255.0).round() as u8;
    }
    dst[3] = (out * 255.0).round() as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translucent_colours_blend_over_translucent_pixels() {
        let mut pixel = [0, 0, 255, 128];
        blend_over(&mut pixel, [255, 0, 0, 128]);
        assert_eq!(pixel, [170, 0, 85, 192]);
        let mut empty = [9, 9, 9, 0];
        blend_over(&mut empty, [10, 20, 30, 40]);
        assert_eq!(empty, [10, 20, 30, 40]);
        let mut under = [0, 255, 0, 255];
        blend_over(&mut under, [255, 0, 0, 255]);
        assert_eq!(under, [255, 0, 0, 255]);
    }
}
