// SPDX-License-Identifier: GPL-2.0-only
// The parallelogram mapper and scaler follow the Allegro rotation code by
// Shawn Hargreaves, Andrew Geers and Sven Sandberg, as adapted in the
// Aseprite document library (MIT), copyright 2001-2016 David Capello.

//! Image transforms, ported from LibreSprite's `src/doc/algorithm/rotate.cpp`,
//! `rotsprite.cpp`, `flip_image.cpp`, `shift_image.cpp` and the quarter
//! turns of `src/doc/primitives.cpp`.

use crate::fixmath::{Fixed, fixdiv, fixmul, fixtoi, itofix};
use crate::ink::{gray_normal, rgba_normal};
use crate::{Depth, Image, Mask, Rect, Result};

/// A one-bit image, like LibreSprite's bitmap images that hold masks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    width: u16,
    height: u16,
    bits: Vec<bool>,
}

impl Bitmap {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            bits: vec![false; usize::from(width) * usize::from(height)],
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn get(&self, x: u16, y: u16) -> bool {
        x < self.width && y < self.height && self.bits[self.index(x, y)]
    }

    pub fn set(&mut self, x: u16, y: u16, value: bool) {
        if x < self.width && y < self.height {
            let index = self.index(x, y);
            self.bits[index] = value;
        }
    }

    fn index(&self, x: u16, y: u16) -> usize {
        usize::from(y) * usize::from(self.width) + usize::from(x)
    }

    /// The pixels of `mask` inside its bounds, and the bounds.
    pub fn from_mask(mask: &Mask) -> Option<(Self, Rect)> {
        let bounds = mask.bounds()?;
        let mut bitmap = Self::new(bounds.w, bounds.h);
        for (x1, y, x2) in mask.spans() {
            for x in x1..=x2 {
                bitmap.set((x - bounds.x) as u16, (y - bounds.y) as u16, true);
            }
        }
        Some((bitmap, bounds))
    }

    /// A mask with these pixels placed at (`x`, `y`).
    pub fn to_mask(&self, x: i32, y: i32) -> Mask {
        let mut spans = Vec::new();
        for v in 0..self.height {
            let mut u = 0;
            while u < self.width {
                if !self.get(u, v) {
                    u += 1;
                    continue;
                }
                let start = u;
                while u < self.width && self.get(u, v) {
                    u += 1;
                }
                let row = y + i32::from(v);
                spans.push((x + i32::from(start), row, x + i32::from(u) - 1));
            }
        }
        Mask::from_spans(&spans)
    }
}

/// Pixels as LibreSprite's packed colors: RGBA as `r | g << 8 | b << 16 |
/// a << 24`, grayscale as `v | a << 8`, and indexed and bitmap values as
/// they are.
pub(crate) trait Raster: Sized + Clone {
    fn size(&self) -> (i32, i32);
    /// A raster of the same kind, filled with `fill`.
    fn blank(&self, width: i32, height: i32, fill: u32) -> Result<Self>;
    fn kind(&self) -> Kind;
    fn get(&self, x: i32, y: i32) -> u32;
    fn put(&mut self, x: i32, y: i32, value: u32);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Rgba,
    Grayscale,
    Indexed,
    Bitmap,
}

impl Raster for Image {
    fn size(&self) -> (i32, i32) {
        (i32::from(self.width()), i32::from(self.height()))
    }

    fn blank(&self, width: i32, height: i32, fill: u32) -> Result<Self> {
        let dimension = |value: i32| u16::try_from(value).map_err(|_| crate::Error::ImageTooLarge);
        // A packed value fills each byte with its low byte, like clearing
        // with LibreSprite's mask color.
        Image::blank(
            dimension(width)?,
            dimension(height)?,
            self.depth(),
            fill as u8,
        )
    }

    fn kind(&self) -> Kind {
        match self.depth() {
            Depth::Rgba => Kind::Rgba,
            Depth::Grayscale => Kind::Grayscale,
            Depth::Indexed => Kind::Indexed,
        }
    }

    fn get(&self, x: i32, y: i32) -> u32 {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return 0;
        };
        self.pixel(x, y).map_or(0, |pixel| {
            pixel.iter().enumerate().fold(0, |value, (index, &byte)| {
                value | u32::from(byte) << (8 * index)
            })
        })
    }

    fn put(&mut self, x: i32, y: i32, value: u32) {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return;
        };
        let bytes = value.to_le_bytes();
        self.set_pixel(x, y, &bytes[..self.depth().channels()]);
    }
}

impl Raster for Bitmap {
    fn size(&self) -> (i32, i32) {
        (i32::from(self.width), i32::from(self.height))
    }

    fn blank(&self, width: i32, height: i32, fill: u32) -> Result<Self> {
        let dimension = |value: i32| u16::try_from(value).map_err(|_| crate::Error::ImageTooLarge);
        let mut bitmap = Bitmap::new(dimension(width)?, dimension(height)?);
        bitmap.bits.fill(fill != 0);
        Ok(bitmap)
    }

    fn kind(&self) -> Kind {
        Kind::Bitmap
    }

    fn get(&self, x: i32, y: i32) -> u32 {
        match (u16::try_from(x), u16::try_from(y)) {
            (Ok(x), Ok(y)) => u32::from(Bitmap::get(self, x, y)),
            _ => 0,
        }
    }

    fn put(&mut self, x: i32, y: i32, value: u32) {
        if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
            self.set(x, y, value != 0);
        }
    }
}

fn unpack(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

fn pack(bytes: [u8; 4]) -> u32 {
    u32::from_le_bytes(bytes)
}

/// LibreSprite's normal blenders at full opacity.
fn blend_normal(kind: Kind, backdrop: u32, src: u32) -> u32 {
    match kind {
        Kind::Rgba => pack(rgba_normal(unpack(backdrop), unpack(src), 255)),
        Kind::Grayscale => pack(gray_normal(unpack(backdrop), unpack(src), 255)),
        Kind::Indexed | Kind::Bitmap => src,
    }
}

/// How the parallelogram mapper writes a source pixel, like the delegates
/// of `rotate.cpp`. Pixels equal to `mask_color` are skipped; RGBA and
/// grayscale pixels blend unless the mask color has alpha.
fn put_pixel(dst: &mut impl Raster, x: i32, y: i32, c: u32, mask_color: u32) {
    match dst.kind() {
        Kind::Rgba => {
            if mask_color >> 24 == 0 || c & 0xFF_FFFF != mask_color & 0xFF_FFFF {
                let backdrop = dst.get(x, y);
                dst.put(x, y, blend_normal(Kind::Rgba, backdrop, c));
            }
        }
        Kind::Grayscale => {
            if (mask_color >> 8) & 0xFF == 0 || c & 0xFF != mask_color & 0xFF {
                let backdrop = dst.get(x, y);
                dst.put(x, y, blend_normal(Kind::Grayscale, backdrop, c));
            }
        }
        Kind::Indexed => {
            if c != mask_color {
                dst.put(x, y, c);
            }
        }
        Kind::Bitmap => {
            if c != 0 {
                dst.put(x, y, c);
            }
        }
    }
}

/// Scales the `src_rect` part of `src` into the `dst_rect` part of `dst` by
/// nearest neighbour, blending like LibreSprite's `scale_image`. Indexed
/// pixels equal to `mask_color` are skipped.
pub fn scale_image(dst: &mut Image, src: &Image, dst_rect: Rect, src_rect: Rect, mask_color: u8) {
    scale(dst, src, dst_rect, src_rect, u32::from(mask_color));
}

pub(crate) fn scale(
    dst: &mut impl Raster,
    src: &impl Raster,
    dst_rect: Rect,
    src_rect: Rect,
    mask_color: u32,
) {
    let (dst_x, dst_y, dst_w, dst_h) = (
        dst_rect.x,
        dst_rect.y,
        i32::from(dst_rect.w),
        i32::from(dst_rect.h),
    );
    let (src_x, src_y, src_w, src_h) = (
        src_rect.x,
        src_rect.y,
        i32::from(src_rect.w),
        i32::from(src_rect.h),
    );
    if src_w == dst_w && src_h == dst_h {
        for v in 0..dst_h {
            for u in 0..dst_w {
                let value = src.get(src_x + u, src_y + v);
                if inside(src, src_x + u, src_y + v) {
                    dst.put(dst_x + u, dst_y + v, value);
                }
            }
        }
        return;
    }
    if dst_w <= 0 || dst_h <= 0 || src_w <= 0 || src_h <= 0 {
        return;
    }
    let kind = dst.kind();
    let blend = |back: u32, front: u32| match kind {
        Kind::Rgba | Kind::Grayscale => blend_normal(kind, back, front),
        Kind::Indexed => {
            if front != mask_color {
                front
            } else {
                back
            }
        }
        Kind::Bitmap => {
            if front != 0 {
                front
            } else {
                back
            }
        }
    };
    let first_x = itofix(src_x);
    let mut y = itofix(src_y);
    let dx = fixdiv(itofix(src_w - 1), itofix(dst_w - 1));
    let dy = fixdiv(itofix(src_h - 1), itofix(dst_h - 1));
    // The destination is walked as one run of pixels, as the C++ iterator
    // does, so a row that stops early shifts the following rows.
    let mut dst_index = 0;
    for _ in 0..dst_h {
        let mut x = first_x;
        let mut old_x = fixtoi(x);
        let row = fixtoi(y);
        let mut src_offset = 0;
        for _ in 0..dst_w {
            let (u, v) = (dst_x + dst_index % dst_w, dst_y + dst_index / dst_w);
            let front = src.get(src_x + src_offset, row);
            let back = dst.get(u, v);
            dst.put(u, v, blend(back, front));
            dst_index += 1;
            x = x.wrapping_add(dx);
            let new_x = fixtoi(x);
            if old_x != new_x {
                if new_x < src_w {
                    src_offset += new_x - old_x;
                    old_x = new_x;
                } else {
                    break;
                }
            }
        }
        y = y.wrapping_add(dy);
    }
}

fn inside(raster: &impl Raster, x: i32, y: i32) -> bool {
    let (w, h) = raster.size();
    (0..w).contains(&x) && (0..h).contains(&y)
}

/// Draws `src` into the parallelogram with corners `corners` (top left, top
/// right, bottom right and bottom left of the source) with LibreSprite's
/// fast algorithm. A destination pixel takes the source pixel that covers
/// its center. Source pixels outside `mask`, which has the size of `src`,
/// are skipped, and so are indexed pixels equal to `mask_color`.
pub fn parallelogram(
    dst: &mut Image,
    src: &Image,
    mask: Option<&Bitmap>,
    corners: [(i32, i32); 4],
    mask_color: u32,
) {
    map_parallelogram(dst, src, mask, corners, mask_color);
}

/// [`parallelogram`] for masks: set pixels are copied.
pub fn parallelogram_bitmap(dst: &mut Bitmap, src: &Bitmap, corners: [(i32, i32); 4]) {
    map_parallelogram(dst, src, None, corners, 0);
}

fn map_parallelogram(
    dst: &mut impl Raster,
    src: &impl Raster,
    mask: Option<&Bitmap>,
    corners: [(i32, i32); 4],
    mask_color: u32,
) {
    let xs = corners.map(|(x, _)| itofix(x));
    let ys = corners.map(|(_, y)| itofix(y));
    parallelogram_map(dst, src, mask, xs, ys, mask_color);
}

/// LibreSprite's `_parallelogram_map` without sub-pixel accuracy.
#[allow(clippy::too_many_lines)]
fn parallelogram_map(
    bmp: &mut impl Raster,
    spr: &impl Raster,
    mask: Option<&Bitmap>,
    xs: [Fixed; 4],
    ys: [Fixed; 4],
    mask_color: u32,
) {
    let (spr_w, spr_h) = spr.size();
    let (bmp_w, bmp_h) = bmp.size();
    let mut top_index = 0;
    if ys[1] < ys[0] {
        top_index = 1;
    }
    if ys[2] < ys[top_index] {
        top_index = 2;
    }
    if ys[3] < ys[top_index] {
        top_index = 3;
    }
    let at = |index: usize| index & 3;
    let right_index: usize = if fixmul(
        xs[at(top_index + 1)].wrapping_sub(xs[top_index]),
        ys[at(top_index + 3)].wrapping_sub(ys[top_index]),
    ) > fixmul(
        xs[at(top_index + 3)].wrapping_sub(xs[top_index]),
        ys[at(top_index + 1)].wrapping_sub(ys[top_index]),
    ) {
        1
    } else {
        3
    };

    // Corners ordered top, right, bottom, left.
    let mut bmp_x = [0; 4];
    let mut bmp_y = [0; 4];
    let mut spr_x = [0; 4];
    let mut spr_y = [0; 4];
    let mut index = top_index;
    for i in 0..4 {
        bmp_x[i] = xs[index];
        bmp_y[i] = ys[index];
        spr_y[i] = if index < 2 { 0 } else { (spr_h << 16) - 1 };
        spr_x[i] = if index == 0 || index == 3 {
            0
        } else {
            (spr_w << 16) - 1
        };
        index = at(index + right_index);
    }
    let [top_bmp_x, right_bmp_x, bottom_bmp_x, left_bmp_x] = bmp_x;
    let [top_bmp_y, right_bmp_y, bottom_bmp_y, left_bmp_y] = bmp_y;
    let [top_spr_x, _, bottom_spr_x, left_spr_x] = spr_x;
    let [top_spr_y, _, bottom_spr_y, left_spr_y] = spr_y;

    let clip_left: Fixed = 0;
    let clip_right: Fixed = (bmp_w << 16) - 1;
    if left_bmp_x > clip_right && top_bmp_x > clip_right && bottom_bmp_x > clip_right {
        return;
    }
    if right_bmp_x < clip_left && top_bmp_x < clip_left && bottom_bmp_x < clip_left {
        return;
    }
    let clip_bottom_i = (bottom_bmp_y.wrapping_add(0x8000) >> 16).min(bmp_h);
    let mut bmp_y_i = (top_bmp_y.wrapping_add(0x8000) >> 16).max(0);
    if bmp_y_i >= clip_bottom_i {
        return;
    }

    let mut extra = (bmp_y_i << 16).wrapping_add(0x8000).wrapping_sub(top_bmp_y);
    let mut l_bmp_dx = fixdiv(left_bmp_x - top_bmp_x, left_bmp_y - top_bmp_y);
    let mut l_bmp_x = top_bmp_x.wrapping_add(fixmul(extra, l_bmp_dx));
    let mut l_spr_dx = fixdiv(left_spr_x - top_spr_x, left_bmp_y - top_bmp_y);
    let mut l_spr_x = top_spr_x.wrapping_add(fixmul(extra, l_spr_dx));
    let mut l_spr_dy = fixdiv(left_spr_y - top_spr_y, left_bmp_y - top_bmp_y);
    let mut l_spr_y = top_spr_y.wrapping_add(fixmul(extra, l_spr_dy));
    let mut l_bmp_y_bottom_i = (left_bmp_y.wrapping_add(0x8000) >> 16).min(clip_bottom_i);
    let mut r_bmp_dx = fixdiv(right_bmp_x - top_bmp_x, right_bmp_y - top_bmp_y);
    let mut r_bmp_x = top_bmp_x.wrapping_add(fixmul(extra, r_bmp_dx));
    let mut r_bmp_y_bottom_i = right_bmp_y.wrapping_add(0x8000) >> 16;

    let (x0, x1, x3) = (f64::from(xs[0]), f64::from(xs[1]), f64::from(xs[3]));
    let (y0, y1, y3) = (f64::from(ys[0]), f64::from(ys[1]), f64::from(ys[3]));
    let spr_dx = ((y3 - y0) * 65536.0 * (65536.0 * f64::from(spr_w))
        / ((x1 - x0) * (y3 - y0) - (x3 - x0) * (y1 - y0))) as Fixed;
    let spr_dy = ((y1 - y0) * 65536.0 * (65536.0 * f64::from(spr_h))
        / ((x3 - x0) * (y1 - y0) - (x1 - x0) * (y3 - y0))) as Fixed;
    let outside = |value: Fixed, size: i32| (value >> 16) as u32 >= size as u32;

    loop {
        if bmp_y_i >= l_bmp_y_bottom_i {
            if bmp_y_i >= clip_bottom_i {
                break;
            }
            extra = (bmp_y_i << 16)
                .wrapping_add(0x8000)
                .wrapping_sub(left_bmp_y);
            l_bmp_dx = fixdiv(bottom_bmp_x - left_bmp_x, bottom_bmp_y - left_bmp_y);
            l_bmp_x = left_bmp_x.wrapping_add(fixmul(extra, l_bmp_dx));
            l_spr_dx = fixdiv(bottom_spr_x - left_spr_x, bottom_bmp_y - left_bmp_y);
            l_spr_x = left_spr_x.wrapping_add(fixmul(extra, l_spr_dx));
            l_spr_dy = fixdiv(bottom_spr_y - left_spr_y, bottom_bmp_y - left_bmp_y);
            l_spr_y = left_spr_y.wrapping_add(fixmul(extra, l_spr_dy));
            l_bmp_y_bottom_i = (bottom_bmp_y.wrapping_add(0x8000) >> 16).min(clip_bottom_i);
        }
        if bmp_y_i >= r_bmp_y_bottom_i {
            extra = (bmp_y_i << 16)
                .wrapping_add(0x8000)
                .wrapping_sub(right_bmp_y);
            r_bmp_dx = fixdiv(bottom_bmp_x - right_bmp_x, bottom_bmp_y - right_bmp_y);
            r_bmp_x = right_bmp_x.wrapping_add(fixmul(extra, r_bmp_dx));
            r_bmp_y_bottom_i = clip_bottom_i;
        }

        let mut l_bmp_x_rounded = (l_bmp_x.wrapping_add(0x8000) & !0xffff).max(clip_left);
        let offset = l_bmp_x_rounded.wrapping_add(0x7fff).wrapping_sub(l_bmp_x);
        let mut l_spr_x_rounded = l_spr_x.wrapping_add(fixmul(offset, spr_dx));
        let mut l_spr_y_rounded = l_spr_y.wrapping_add(fixmul(offset, spr_dy));
        let mut r_bmp_x_rounded = (r_bmp_x.wrapping_sub(0x8000) & !0xffff).min(clip_right);

        // Steps the scanline ends inward when rounding would read outside
        // the source, as the C++ does.
        let draw = 'edges: {
            if l_bmp_x_rounded > r_bmp_x_rounded {
                break 'edges false;
            }
            if outside(l_spr_x_rounded, spr_w) {
                if (l_spr_x_rounded < 0 && spr_dx <= 0) || (l_spr_x_rounded > 0 && spr_dx >= 0) {
                    break 'edges false;
                }
                loop {
                    l_spr_x_rounded = l_spr_x_rounded.wrapping_add(spr_dx);
                    l_bmp_x_rounded = l_bmp_x_rounded.wrapping_add(65536);
                    if l_bmp_x_rounded > r_bmp_x_rounded {
                        break 'edges false;
                    }
                    if !outside(l_spr_x_rounded, spr_w) {
                        break;
                    }
                }
            }
            let mut right_edge = l_spr_x_rounded.wrapping_add(
                ((r_bmp_x_rounded.wrapping_sub(l_bmp_x_rounded)) >> 16).wrapping_mul(spr_dx),
            );
            if outside(right_edge, spr_w) {
                if (right_edge < 0 && spr_dx <= 0) || (right_edge > 0 && spr_dx >= 0) {
                    loop {
                        r_bmp_x_rounded = r_bmp_x_rounded.wrapping_sub(65536);
                        right_edge = right_edge.wrapping_sub(spr_dx);
                        if l_bmp_x_rounded > r_bmp_x_rounded {
                            break 'edges false;
                        }
                        if !outside(right_edge, spr_w) {
                            break;
                        }
                    }
                } else {
                    break 'edges false;
                }
            }
            if outside(l_spr_y_rounded, spr_h) {
                if (l_spr_y_rounded < 0 && spr_dy <= 0) || (l_spr_y_rounded > 0 && spr_dy >= 0) {
                    break 'edges false;
                }
                loop {
                    l_spr_y_rounded = l_spr_y_rounded.wrapping_add(spr_dy);
                    l_bmp_x_rounded = l_bmp_x_rounded.wrapping_add(65536);
                    if l_bmp_x_rounded > r_bmp_x_rounded {
                        break 'edges false;
                    }
                    // LibreSprite casts before shifting here.
                    if (l_spr_y_rounded as u32 >> 16) < spr_h as u32 {
                        break;
                    }
                }
            }
            let mut right_edge = l_spr_y_rounded.wrapping_add(
                ((r_bmp_x_rounded.wrapping_sub(l_bmp_x_rounded)) >> 16).wrapping_mul(spr_dy),
            );
            if outside(right_edge, spr_h) {
                if (right_edge < 0 && spr_dy <= 0) || (right_edge > 0 && spr_dy >= 0) {
                    loop {
                        r_bmp_x_rounded = r_bmp_x_rounded.wrapping_sub(65536);
                        right_edge = right_edge.wrapping_sub(spr_dy);
                        if l_bmp_x_rounded > r_bmp_x_rounded {
                            break 'edges false;
                        }
                        if !outside(right_edge, spr_h) {
                            break;
                        }
                    }
                } else {
                    break 'edges false;
                }
            }
            true
        };
        if draw {
            draw_scanline(
                bmp,
                spr,
                mask,
                (l_bmp_x_rounded >> 16, bmp_y_i, r_bmp_x_rounded >> 16),
                (l_spr_x_rounded, l_spr_y_rounded),
                (spr_dx, spr_dy),
                mask_color,
            );
        }

        bmp_y_i += 1;
        l_bmp_x = l_bmp_x.wrapping_add(l_bmp_dx);
        l_spr_x = l_spr_x.wrapping_add(l_spr_dx);
        l_spr_y = l_spr_y.wrapping_add(l_spr_dy);
        r_bmp_x = r_bmp_x.wrapping_add(r_bmp_dx);
    }
}

fn draw_scanline(
    bmp: &mut impl Raster,
    spr: &impl Raster,
    mask: Option<&Bitmap>,
    (left, y, right): (i32, i32, i32),
    (mut spr_x, mut spr_y): (Fixed, Fixed),
    (spr_dx, spr_dy): (Fixed, Fixed),
    mask_color: u32,
) {
    for x in left..=right {
        let (u, v) = (spr_x >> 16, spr_y >> 16);
        let covered = mask.is_none_or(|mask| {
            u16::try_from(u)
                .ok()
                .zip(u16::try_from(v).ok())
                .is_some_and(|(u, v)| mask.get(u, v))
        });
        if covered && inside(spr, u, v) {
            put_pixel(bmp, x, y, spr.get(u, v), mask_color);
        }
        spr_x = spr_x.wrapping_add(spr_dx);
        spr_y = spr_y.wrapping_add(spr_dy);
    }
}

/// EPX/Scale2x of the `w` by `h` corner of `src` into `dst`.
fn scale2x<R: Raster>(dst: &mut R, src: &R, w: i32, h: i32) {
    for y in 0..h {
        for x in 0..w {
            let p = src.get(x, y);
            let a = if y > 0 { src.get(x, y - 1) } else { p };
            let b = if x < w - 1 { src.get(x + 1, y) } else { p };
            let c = if x > 0 { src.get(x - 1, y) } else { p };
            let d = if y < h - 1 { src.get(x, y + 1) } else { p };
            dst.put(2 * x, 2 * y, if c == a && c != d && a != b { a } else { p });
            dst.put(
                2 * x + 1,
                2 * y,
                if a == b && a != c && b != d { b } else { p },
            );
            dst.put(
                2 * x,
                2 * y + 1,
                if d == c && d != b && c != a { c } else { p },
            );
            dst.put(
                2 * x + 1,
                2 * y + 1,
                if b == d && b != a && d != c { d } else { p },
            );
        }
    }
}

/// Draws `src` into the parallelogram like [`parallelogram`], with
/// LibreSprite's RotSprite algorithm: the source is scaled up eight times
/// with Scale2x, mapped, and scaled back down. `dst_mask_color` is the
/// indexed value of `dst` that is not copied up.
pub fn rotsprite_image(
    dst: &mut Image,
    src: &Image,
    mask: Option<&Bitmap>,
    corners: [(i32, i32); 4],
    mask_color: u32,
    dst_mask_color: u32,
) -> Result<()> {
    rotsprite(dst, src, mask, corners, mask_color, dst_mask_color)
}

/// [`rotsprite_image`] for masks.
pub fn rotsprite_bitmap(dst: &mut Bitmap, src: &Bitmap, corners: [(i32, i32); 4]) -> Result<()> {
    rotsprite(dst, src, None, corners, 0, 0)
}

fn rotsprite<R: Raster>(
    dst: &mut R,
    src: &R,
    mask: Option<&Bitmap>,
    corners: [(i32, i32); 4],
    mask_color: u32,
    dst_mask_color: u32,
) -> Result<()> {
    let xmin = corners.iter().map(|c| c.0).min().expect("four corners");
    let xmax = corners.iter().map(|c| c.0).max().expect("four corners");
    let ymin = corners.iter().map(|c| c.1).min().expect("four corners");
    let ymax = corners.iter().map(|c| c.1).max().expect("four corners");
    let (rot_w, rot_h) = (xmax - xmin, ymax - ymin);
    if rot_w == 0 || rot_h == 0 {
        return Ok(());
    }
    let factor = 8;
    let (sw, sh) = src.size();
    let mut bmp_copy = dst.blank(rot_w * factor, rot_h * factor, mask_color)?;
    let mut spr_copy = src.blank(sw * factor, sh * factor, mask_color)?;
    let mut tmp_copy = spr_copy.clone();
    for y in 0..sh {
        for x in 0..sw {
            spr_copy.put(x, y, src.get(x, y));
        }
    }
    for i in 0..3 {
        scale2x(&mut tmp_copy, &spr_copy, sw << i, sh << i);
        spr_copy = tmp_copy.clone();
    }
    let rect = |x: i32, y: i32, w: i32, h: i32| -> Result<Rect> {
        let dimension = |value: i32| u16::try_from(value).map_err(|_| crate::Error::ImageTooLarge);
        Ok(Rect {
            x,
            y,
            w: dimension(w)?,
            h: dimension(h)?,
        })
    };
    let msk_copy = match mask {
        Some(mask) => {
            let (mw, mh) = mask.size();
            let mut copy = mask.blank(mw * factor, mh * factor, 0)?;
            scale(
                &mut copy,
                mask,
                rect(0, 0, mw * factor, mh * factor)?,
                rect(0, 0, mw, mh)?,
                0,
            );
            Some(copy)
        }
        None => None,
    };
    let (bw, bh) = bmp_copy.size();
    scale(
        &mut bmp_copy,
        dst,
        rect(0, 0, bw, bh)?,
        rect(xmin, ymin, rot_w, rot_h)?,
        dst_mask_color,
    );
    let scaled = corners.map(|(x, y)| ((x - xmin) * factor, (y - ymin) * factor));
    map_parallelogram(
        &mut bmp_copy,
        &spr_copy,
        msk_copy.as_ref(),
        scaled,
        mask_color,
    );
    scale(
        dst,
        &bmp_copy,
        rect(xmin, ymin, rot_w, rot_h)?,
        rect(0, 0, bw, bh)?,
        mask_color,
    );
    Ok(())
}

/// The direction of a flip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flip {
    Horizontal,
    Vertical,
}

/// Mirrors the pixels inside `bounds`.
pub fn flip_image(image: &mut Image, bounds: Rect, flip: Flip) {
    flip_raster(image, bounds, flip);
}

/// Mirrors the set pixels inside `bounds`.
pub fn flip_bitmap(bitmap: &mut Bitmap, bounds: Rect, flip: Flip) {
    flip_raster(bitmap, bounds, flip);
}

fn flip_raster(image: &mut impl Raster, bounds: Rect, flip: Flip) {
    let (bx, by, bw, bh) = (bounds.x, bounds.y, i32::from(bounds.w), i32::from(bounds.h));
    match flip {
        Flip::Horizontal => {
            for y in by..by + bh {
                let mut u = bx + bw - 1;
                for x in bx..bx + bw / 2 {
                    let (c1, c2) = (image.get(x, y), image.get(u, y));
                    image.put(x, y, c2);
                    image.put(u, y, c1);
                    u -= 1;
                }
            }
        }
        Flip::Vertical => {
            let mut v = by + bh - 1;
            for y in by..by + bh / 2 {
                for x in bx..bx + bw {
                    let (c1, c2) = (image.get(x, y), image.get(x, v));
                    image.put(x, y, c2);
                    image.put(x, v, c1);
                }
                v -= 1;
            }
        }
    }
}

/// Mirrors the pixels of `image` inside `mask` across the mask bounds, like
/// LibreSprite's `flip_image_with_mask`. Selected pixels whose mirror is
/// not selected become `background`. `mask` is in image coordinates.
pub fn flip_image_with_mask(image: &mut Image, mask: &Mask, flip: Flip, background: &[u8]) {
    let Some(bounds) = mask.bounds() else {
        return;
    };
    let mut fill = [0; 4];
    fill[..background.len().min(4)].copy_from_slice(&background[..background.len().min(4)]);
    let background = pack(fill);
    let (bx, by, bw, bh) = (bounds.x, bounds.y, i32::from(bounds.w), i32::from(bounds.h));
    match flip {
        Flip::Horizontal => {
            for y in by..by + bh {
                let row: Vec<u32> = (bx..bx + bw).map(|x| image.get(x, y)).collect();
                let mut u = bx + bw - 1;
                for x in bx..bx + bw {
                    if mask.contains(x, y) {
                        image.put(u, y, row[(x - bx) as usize]);
                        if !mask.contains(u, y) {
                            image.put(x, y, background);
                        }
                    }
                    u -= 1;
                }
            }
        }
        Flip::Vertical => {
            for x in bx..bx + bw {
                let column: Vec<u32> = (by..by + bh).map(|y| image.get(x, y)).collect();
                let mut v = by + bh - 1;
                for y in by..by + bh {
                    if mask.contains(x, y) {
                        image.put(x, v, column[(y - by) as usize]);
                        if !mask.contains(x, v) {
                            image.put(x, y, background);
                        }
                    }
                    v -= 1;
                }
            }
        }
    }
}

/// A quarter or half turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// 90 degrees clockwise.
    Clockwise,
    Half,
    /// 90 degrees counterclockwise.
    Counterclockwise,
}

impl Turn {
    /// From LibreSprite's angles: 90, 180 or -90 degrees.
    pub fn from_degrees(degrees: i32) -> Option<Self> {
        match degrees {
            90 => Some(Self::Clockwise),
            180 | -180 => Some(Self::Half),
            -90 | 270 => Some(Self::Counterclockwise),
            _ => None,
        }
    }

    pub fn degrees(self) -> i32 {
        match self {
            Self::Clockwise => 90,
            Self::Half => 180,
            Self::Counterclockwise => -90,
        }
    }
}

/// `image` turned, like LibreSprite's `rotate_image` in `primitives.cpp`.
pub fn turn_image(image: &Image, turn: Turn) -> Result<Image> {
    let (w, h) = (image.width(), image.height());
    let (nw, nh) = match turn {
        Turn::Half => (w, h),
        _ => (h, w),
    };
    let mut turned = Image::blank(nw, nh, image.depth(), 0)?;
    turn_raster(image, &mut turned, turn);
    Ok(turned)
}

/// `bitmap` turned like [`turn_image`].
pub fn turn_bitmap(bitmap: &Bitmap, turn: Turn) -> Bitmap {
    let (w, h) = (bitmap.width(), bitmap.height());
    let mut turned = match turn {
        Turn::Half => Bitmap::new(w, h),
        _ => Bitmap::new(h, w),
    };
    turn_raster(bitmap, &mut turned, turn);
    turned
}

fn turn_raster<R: Raster>(src: &R, dst: &mut R, turn: Turn) {
    let (w, h) = src.size();
    for y in 0..h {
        for x in 0..w {
            let value = src.get(x, y);
            match turn {
                Turn::Half => dst.put(w - x - 1, h - y - 1, value),
                Turn::Clockwise => dst.put(h - y - 1, x, value),
                Turn::Counterclockwise => dst.put(y, w - x - 1, value),
            }
        }
    }
}

/// Moves the pixels inside the bounds of `mask` by (`dx`, `dy`), wrapping
/// around the bounds, like LibreSprite's `shift_image_with_mask`. `mask` is
/// in image coordinates; pixels outside the image read as `fill`.
pub fn shift_image_with_mask(
    image: &mut Image,
    mask: &Mask,
    dx: i32,
    dy: i32,
    fill: u8,
) -> Result<()> {
    let Some(bounds) = mask.bounds() else {
        return Ok(());
    };
    let crop = image.crop(bounds, fill)?;
    let (w, h) = (i32::from(bounds.w), i32::from(bounds.h));
    let (u, v) = (dx.rem_euclid(w), dy.rem_euclid(h));
    for y in 0..h {
        for x in 0..w {
            let value = Raster::get(&crop, x, y);
            image.put(bounds.x + (u + x) % w, bounds.y + (v + y) % h, value);
        }
    }
    Ok(())
}
