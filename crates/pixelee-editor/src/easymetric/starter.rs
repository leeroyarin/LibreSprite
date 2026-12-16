// SPDX-License-Identifier: GPL-2.0-only

//! Starter content painted into a blank Base sheet.

use pixelee_core::{Image, Rect, Rgba};
use pixelee_model3d::Face;

/// The default starter pattern at pixel `(u, v)` of a `w` × `h` face: a dark border with gold
/// corners, a face-coloured inner border, and a different motif on each face.
pub fn starter_pixel(face: Face, u: u32, v: u32, w: u32, h: u32) -> Rgba {
    let [r, g, b, _] = face.color();
    let (u, v, w, h) = (i64::from(u), i64::from(v), i64::from(w), i64::from(h));
    let rgb = |r: u8, g: u8, b: u8| [r, g, b, 255];
    let near = |x: i64, n: i64| x <= 2 || x >= n - 3;
    if near(u, w) && near(v, h) {
        return rgb(251, 191, 36);
    }
    if u == 0 || v == 0 || u == w - 1 || v == h - 1 {
        return rgb(30, 41, 59);
    }
    if u == 1 || v == 1 || u == w - 2 || v == h - 2 {
        return rgb(r / 2 + 30, g / 2 + 30, b / 2 + 30);
    }
    let cx = (w - 1) as f32 * 0.5;
    let cy = (h - 1) as f32 * 0.5;
    let dist = ((u as f32 - cx).powi(2) + (v as f32 - cy).powi(2)).sqrt();
    let min_dim = w.min(h) as f32;
    let half = h / 2;
    let across = |first: i64, inset: i64| u >= first && u <= w - inset;
    match face {
        Face::Front => {
            if v == 3 && across(4, 5) {
                rgb(0, 229, 255)
            } else if dist <= 2.3 {
                rgb(148, 163, 184)
            } else if dist <= min_dim * 0.30 {
                rgb(15, 23, 42)
            } else if dist <= min_dim * 0.36 {
                rgb(71, 85, 105)
            } else if (u + v) % 2 == 0 {
                rgb(30, 41, 59)
            } else {
                rgb(51, 65, 85)
            }
        }
        Face::Back => {
            if (4..=8).contains(&v) && v % 2 == 0 && across(5, 6) {
                rgb(15, 23, 42)
            } else if dist <= 2.5 {
                rgb(239, 68, 68)
            } else {
                rgb(45, 55, 72)
            }
        }
        Face::Right | Face::Left => {
            if v >= half - 2 && v <= half + 2 && across(5, 6) {
                rgb(28, 25, 23)
            } else if (u + v) % 3 == 0 {
                rgb(93, 64, 55)
            } else {
                rgb(78, 52, 46)
            }
        }
        Face::Top => {
            if v >= half - 1 && v <= half + 1 && across(4, 5) {
                rgb(15, 23, 42)
            } else if (3..=4).contains(&v) && across(4, 5) && u % 3 == 0 {
                rgb(253, 224, 71)
            } else {
                rgb(109, 76, 65)
            }
        }
        Face::Down => {
            let square = |x: i64, n: i64| (3..=5).contains(&x) || (n - 6..=n - 4).contains(&x);
            if square(u, w) && square(v, h) {
                rgb(15, 23, 42)
            } else {
                rgb(51, 65, 85)
            }
        }
    }
}

/// Side of the Easy seed square: 3 when the face's shorter side is at least 32, 2 when it is at
/// least 16, otherwise 1.
pub fn easy_seed_size(w: u32, h: u32) -> u32 {
    match w.min(h) {
        32.. => 3,
        16.. => 2,
        _ => 1,
    }
}

/// Paints the default starter pattern into `rect`.
pub(crate) fn paint_starter(sheet: &mut Image, face: Face, rect: Rect) {
    let (w, h) = (u32::from(rect.w), u32::from(rect.h));
    for v in 0..h {
        for u in 0..w {
            set(sheet, rect, u, v, &starter_pixel(face, u, v, w, h));
        }
    }
}

/// Paints the Easy seed: a centred square of the face colour.
pub(crate) fn paint_easy_seed(sheet: &mut Image, face: Face, rect: Rect) {
    let (w, h) = (u32::from(rect.w), u32::from(rect.h));
    let seed = easy_seed_size(w, h);
    let (x, y) = ((w - seed) / 2, (h - seed) / 2);
    for v in 0..seed {
        for u in 0..seed {
            set(sheet, rect, x + u, y + v, &face.color());
        }
    }
}

fn set(sheet: &mut Image, rect: Rect, u: u32, v: u32, pixel: &[u8]) {
    let x = rect.x + u as i32;
    let y = rect.y + v as i32;
    if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
        sheet.set_pixel(x, y, pixel);
    }
}
