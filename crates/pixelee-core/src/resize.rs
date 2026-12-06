// SPDX-License-Identifier: GPL-2.0-only

//! Image resizing, ported from LibreSprite's
//! `src/doc/algorithm/resize_image.cpp`.

use crate::ink::RgbMap;
use crate::rotate::{Bitmap, rotsprite_bitmap, rotsprite_image};
use crate::{Depth, Error, Image, PaletteEntry, Result, Rgba};

/// LibreSprite's `ResizeMethod`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResizeMethod {
    #[default]
    NearestNeighbor,
    Bilinear,
    RotSprite,
}

/// The colors of an image for [`resize_image`]. RGBA and grayscale images
/// only use `transparent`, and only for RotSprite.
#[derive(Clone, Copy, Debug, Default)]
pub struct ResizeColors<'a> {
    /// The palette of indexed images.
    pub palette: &'a [PaletteEntry],
    /// The image's mask color: the transparent index of indexed images.
    pub transparent: u8,
    /// Whether the image is on a background layer. Bilinear resizing then
    /// reads the transparent index as an opaque color.
    pub background: bool,
    /// The index that bilinear colors never map to, like the mask of the
    /// sprite's `RgbMap`. LibreSprite has none once the sprite has a
    /// background layer.
    pub map_mask: Option<u8>,
}

/// Resizes `src` into all of `dst`, like LibreSprite's `resize_image`.
/// LibreSprite fixes up transparent colors first with
/// [`fixup_image_transparent_colors`].
pub fn resize_image(
    src: &Image,
    dst: &mut Image,
    method: ResizeMethod,
    colors: &ResizeColors,
) -> Result<()> {
    if src.depth() != dst.depth() {
        return Err(Error::Invalid("mismatched image depths"));
    }
    match method {
        ResizeMethod::NearestNeighbor => {
            nearest(
                (src.width(), src.height()),
                (dst.width(), dst.height()),
                |(x, y), (u, v)| {
                    let pixel = src.pixel(u, v).expect("inside the source").to_vec();
                    dst.set_pixel(x, y, &pixel);
                },
            );
        }
        ResizeMethod::Bilinear => bilinear_image(src, dst, colors),
        ResizeMethod::RotSprite => {
            let mask = u32::from(match src.depth() {
                Depth::Indexed => colors.transparent,
                _ => 0,
            });
            let (w, h) = (i32::from(dst.width()), i32::from(dst.height()));
            rotsprite_image(dst, src, None, [(0, 0), (w, 0), (w, h), (0, h)], mask, mask)?;
        }
    }
    Ok(())
}

/// Resizes the mask pixels of `src` into all of `dst`, like LibreSprite's
/// `resize_image` on bitmap images. Its bilinear method clears every pixel,
/// because it has no bitmap case, and RotSprite only copies set pixels, so
/// pixels already set in `dst` stay set.
pub fn resize_bitmap(src: &Bitmap, dst: &mut Bitmap, method: ResizeMethod) -> Result<()> {
    match method {
        ResizeMethod::NearestNeighbor => {
            nearest(
                (src.width(), src.height()),
                (dst.width(), dst.height()),
                |(x, y), (u, v)| dst.set(x, y, src.get(u, v)),
            );
        }
        ResizeMethod::Bilinear => {
            for y in 0..dst.height() {
                for x in 0..dst.width() {
                    dst.set(x, y, false);
                }
            }
        }
        ResizeMethod::RotSprite => {
            let (w, h) = (i32::from(dst.width()), i32::from(dst.height()));
            rotsprite_bitmap(dst, src, [(0, 0), (w, 0), (w, h), (0, h)])?;
        }
    }
    Ok(())
}

/// Calls `copy(destination, source)` for every destination pixel with the
/// source pixel of `resize_image_nearest`.
fn nearest(src: (u16, u16), dst: (u16, u16), mut copy: impl FnMut((u16, u16), (u16, u16))) {
    let x_ratio = f64::from(src.0) / f64::from(dst.0);
    let y_ratio = f64::from(src.1) / f64::from(dst.1);
    for y in 0..dst.1 {
        let v = ((f64::from(y) * y_ratio).floor() as u16).min(src.1 - 1);
        for x in 0..dst.0 {
            let u = ((f64::from(x) * x_ratio).floor() as u16).min(src.0 - 1);
            copy((x, y), (u, v));
        }
    }
}

fn bilinear_image(src: &Image, dst: &mut Image, colors: &ResizeColors) {
    let (sw, sh) = (i32::from(src.width()), i32::from(src.height()));
    let depth = src.depth();
    let mask = (!colors.background).then_some(colors.transparent);
    let mut rgbmap = RgbMap::new(colors.palette, colors.map_mask);
    // The colors of a source pixel as blend inputs.
    let read = |x: i32, y: i32| -> Rgba {
        let pixel = src.pixel(x as u16, y as u16).expect("inside the source");
        match depth {
            Depth::Rgba => pixel.try_into().expect("four channels"),
            Depth::Grayscale => [pixel[0], pixel[1], 0, 0],
            Depth::Indexed => {
                let mut color = colors
                    .palette
                    .get(usize::from(pixel[0]))
                    .map_or([0; 4], |entry| entry.color);
                if Some(pixel[0]) == mask {
                    color[3] = 0;
                }
                color
            }
        }
    };
    let du = f64::from(sw - 1) / f64::from(i32::from(dst.width()) - 1);
    let dv = f64::from(sh - 1) / f64::from(i32::from(dst.height()) - 1);
    let mut v = 0.0;
    for y in 0..dst.height() {
        let mut u = 0.0;
        for x in 0..dst.width() {
            let (u_floor, u_floor2) = neighbors(u, sw);
            let (v_floor, v_floor2) = neighbors(v, sh);
            let color = [
                read(u_floor, v_floor),
                read(u_floor2, v_floor),
                read(u_floor, v_floor2),
                read(u_floor2, v_floor2),
            ];
            let u1 = u - f64::from(u_floor);
            let v1 = v - f64::from(v_floor);
            let u2 = 1.0 - u1;
            let v2 = 1.0 - v1;
            let channel = |c: usize| -> u8 {
                let [c0, c1, c2, c3] = color.map(|color| f64::from(color[c]));
                ((c0 * u2 + c1 * u1) * v2 + (c2 * u2 + c3 * u1) * v1) as u8
            };
            match depth {
                Depth::Rgba => {
                    dst.set_pixel(x, y, &[channel(0), channel(1), channel(2), channel(3)]);
                }
                Depth::Grayscale => {
                    dst.set_pixel(x, y, &[channel(0), channel(1)]);
                }
                Depth::Indexed => {
                    let index = rgbmap.map_color([channel(0), channel(1), channel(2), channel(3)]);
                    dst.set_pixel(x, y, &[index]);
                }
            }
            u += du;
        }
        v += dv;
    }
}

/// The two source columns or rows that a bilinear sample at `at` mixes.
fn neighbors(at: f64, size: i32) -> (i32, i32) {
    let floor = at.floor() as i32;
    if floor > size - 1 {
        (size - 1, size - 1)
    } else if floor == size - 1 {
        (floor, floor)
    } else {
        (floor, floor + 1)
    }
}

/// Gives each fully transparent RGBA or grayscale pixel the average color
/// of its non-transparent neighbors, keeping it transparent, like
/// LibreSprite's `fixup_image_transparent_colors`. Indexed images are left
/// alone.
pub fn fixup_image_transparent_colors(image: &mut Image) {
    let depth = image.depth();
    if depth == Depth::Indexed {
        return;
    }
    let alpha = depth.channels() - 1;
    let (w, h) = (i32::from(image.width()), i32::from(image.height()));
    for y in 0..h {
        for x in 0..w {
            let pixel = image.pixel(x as u16, y as u16).expect("inside the image");
            if pixel[alpha] != 0 {
                continue;
            }
            let mut sum = [0u32; 3];
            let mut count = 0;
            for v in (y - 1).max(0)..(y + 2).min(h) {
                for u in (x - 1).max(0)..(x + 2).min(w) {
                    let near = image.pixel(u as u16, v as u16).expect("inside the image");
                    if near[alpha] > 0 {
                        for (total, &channel) in sum.iter_mut().zip(&near[..alpha]) {
                            *total += u32::from(channel);
                        }
                        count += 1;
                    }
                }
            }
            if let Some(count) = std::num::NonZeroU32::new(count) {
                let mut fixed = [0; 4];
                for (value, total) in fixed.iter_mut().zip(&sum[..alpha]) {
                    *value = (*total / count) as u8;
                }
                image.set_pixel(x as u16, y as u16, &fixed[..depth.channels()]);
            }
        }
    }
}
