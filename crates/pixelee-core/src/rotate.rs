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

/// Packed pixels in rows, used as RotSprite's scratch space.
#[derive(Clone)]
struct Grid {
    width: i32,
    height: i32,
    kind: Kind,
    data: Vec<u32>,
}

impl Grid {
    /// A grid that reuses `data`, filled with `fill`.
    fn reuse(mut data: Vec<u32>, width: i32, height: i32, kind: Kind, fill: u32) -> Result<Self> {
        let len = cells(width, height)?;
        data.clear();
        data.try_reserve_exact(len)
            .map_err(|_| crate::Error::ImageTooLarge)?;
        data.resize(len, fill);
        Ok(Self {
            width,
            height,
            kind,
            data,
        })
    }
}

fn cells(width: i32, height: i32) -> Result<usize> {
    let (Ok(width), Ok(height)) = (usize::try_from(width), usize::try_from(height)) else {
        return Err(crate::Error::ImageTooLarge);
    };
    width.checked_mul(height).ok_or(crate::Error::ImageTooLarge)
}

impl Raster for Grid {
    fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    fn blank(&self, width: i32, height: i32, fill: u32) -> Result<Self> {
        Self::reuse(Vec::new(), width, height, self.kind, fill)
    }

    fn kind(&self) -> Kind {
        self.kind
    }

    fn get(&self, x: i32, y: i32) -> u32 {
        if inside(self, x, y) {
            self.data[(y * self.width + x) as usize]
        } else {
            0
        }
    }

    fn put(&mut self, x: i32, y: i32, value: u32) {
        if inside(self, x, y) {
            self.data[(y * self.width + x) as usize] = value;
        }
    }
}

/// The EPX rule for pixel `p` with neighbours above `a`, right `b`, left
/// `c` and below `d`: its top left, top right, bottom left and bottom right.
fn epx(p: u32, a: u32, b: u32, c: u32, d: u32) -> [u32; 4] {
    [
        if c == a && c != d && a != b { a } else { p },
        if a == b && a != c && b != d { b } else { p },
        if d == c && d != b && c != a { c } else { p },
        if b == d && b != a && d != c { d } else { p },
    ]
}

/// Scale2x of the `w` by `h` rows in `src` into the `2w` by `2h` rows of
/// `dst`, one scanline at a time. Edge pixels use themselves for the
/// missing neighbours, and a one-pixel-wide row only repeats its pixels.
fn scale2x(dst: &mut [u32], src: &[u32], w: usize, h: usize) {
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let above = if y > 0 { &src[(y - 1) * w..y * w] } else { row };
        let below = if y + 1 < h {
            &src[(y + 1) * w..(y + 2) * w]
        } else {
            row
        };
        let (top, bottom) = dst[4 * y * w..4 * (y + 1) * w].split_at_mut(2 * w);
        let mut write = |x: usize, [e0, e1, e2, e3]: [u32; 4]| {
            top[2 * x] = e0;
            top[2 * x + 1] = e1;
            bottom[2 * x] = e2;
            bottom[2 * x + 1] = e3;
        };
        if w == 1 {
            write(0, [row[0]; 4]);
            continue;
        }
        write(0, epx(row[0], above[0], row[1], row[0], below[0]));
        for x in 1..w - 1 {
            write(x, epx(row[x], above[x], row[x + 1], row[x - 1], below[x]));
        }
        let x = w - 1;
        write(x, epx(row[x], above[x], row[x], row[x - 1], below[x]));
    }
}

/// How many times RotSprite scales up: 8 normally, 4 when the largest of
/// the sizes times 8 passes 4096, and 2 when times 4 passes it too. `None`
/// when a size is not positive.
fn upscale_factor(rotated: (i32, i32), source: (i32, i32)) -> Option<i32> {
    let largest = rotated.0.max(rotated.1).max(source.0).max(source.1);
    if rotated.0.min(rotated.1).min(source.0).min(source.1) <= 0 {
        return None;
    }
    let largest = i64::from(largest);
    Some(if largest * 8 <= 4096 {
        8
    } else if largest * 4 <= 4096 {
        4
    } else {
        2
    })
}

/// RotSprite's scratch buffers, kept per thread between calls.
#[derive(Default)]
struct Scratch {
    sprite: Vec<u32>,
    swap: Vec<u32>,
    canvas: Vec<u32>,
}

/// Buffers above this many pixels are freed after a call instead of kept.
const KEEP_SCRATCH: usize = 1 << 22;

thread_local! {
    static SCRATCH: std::cell::Cell<Scratch> = std::cell::Cell::new(Scratch::default());
}

fn with_scratch<T>(run: impl FnOnce(&mut Scratch) -> T) -> T {
    let mut scratch = SCRATCH.with(std::cell::Cell::take);
    let result = run(&mut scratch);
    for buffer in [&mut scratch.sprite, &mut scratch.swap, &mut scratch.canvas] {
        if buffer.capacity() > KEEP_SCRATCH {
            *buffer = Vec::new();
        }
    }
    SCRATCH.with(|cell| cell.set(scratch));
    result
}

/// `src` scaled up `factor` times with repeated Scale2x, ping-ponging
/// between the two scratch buffers.
fn upscale(src: &impl Raster, factor: i32, scratch: &mut Scratch) -> Result<Grid> {
    let (sw, sh) = src.size();
    let len = cells(sw * factor, sh * factor)?;
    for buffer in [&mut scratch.sprite, &mut scratch.swap] {
        buffer.clear();
        buffer
            .try_reserve_exact(len)
            .map_err(|_| crate::Error::ImageTooLarge)?;
        buffer.resize(len, 0);
    }
    for y in 0..sh {
        for x in 0..sw {
            scratch.sprite[(y * sw + x) as usize] = src.get(x, y);
        }
    }
    let (mut w, mut h) = (sw as usize, sh as usize);
    let mut scale = 1;
    while scale < factor {
        scale2x(&mut scratch.swap, &scratch.sprite, w, h);
        std::mem::swap(&mut scratch.sprite, &mut scratch.swap);
        (w, h, scale) = (w * 2, h * 2, scale * 2);
    }
    Ok(Grid {
        width: sw * factor,
        height: sh * factor,
        kind: src.kind(),
        data: std::mem::take(&mut scratch.sprite),
    })
}

/// Composites the centre pixel of each `factor` by `factor` block of
/// `canvas` onto `dst` at `origin`. RGBA and grayscale pixels with no alpha
/// or equal to `mask_color` are skipped; they are written as they are over
/// `dst_mask_color` and blended over anything else. Indexed pixels are
/// written unless they equal `mask_color`.
fn downsample(
    dst: &mut impl Raster,
    canvas: &Grid,
    factor: i32,
    origin: (i32, i32),
    mask_color: u32,
    dst_mask_color: u32,
) {
    let kind = dst.kind();
    let (w, h) = (canvas.width / factor, canvas.height / factor);
    for v in 0..h {
        for u in 0..w {
            let (x, y) = (origin.0 + u, origin.1 + v);
            let c = canvas.get(u * factor + factor / 2, v * factor + factor / 2);
            let alpha = match kind {
                Kind::Rgba => c >> 24,
                Kind::Grayscale => (c >> 8) & 0xFF,
                Kind::Indexed | Kind::Bitmap => 1,
            };
            if alpha == 0 || c == mask_color {
                continue;
            }
            let back = dst.get(x, y);
            match kind {
                Kind::Rgba | Kind::Grayscale if back != dst_mask_color => {
                    dst.put(x, y, blend_normal(kind, back, c));
                }
                _ => dst.put(x, y, c),
            }
        }
    }
}

/// Draws `src` into the parallelogram like [`parallelogram`], with
/// LibreSprite's RotSprite algorithm: the source is scaled up with Scale2x,
/// mapped, and scaled back down. `dst_mask_color` is the value of `dst`
/// that counts as empty.
pub fn rotsprite_image(
    dst: &mut Image,
    src: &Image,
    mask: Option<&Bitmap>,
    corners: [(i32, i32); 4],
    mask_color: u32,
    dst_mask_color: u32,
) -> Result<()> {
    rotsprite(dst, src, mask, whole(corners), mask_color, dst_mask_color)
}

/// [`rotsprite_image`] with corners at sub-pixel positions. The image
/// covers the pixels from the floor of the smallest corner to the ceiling
/// of the largest, and the fourth corner follows from the other three, so
/// the shape stays a parallelogram.
pub fn rotsprite_image_subpixel(
    dst: &mut Image,
    src: &Image,
    mask: Option<&Bitmap>,
    corners: [(f64, f64); 4],
    mask_color: u32,
    dst_mask_color: u32,
) -> Result<()> {
    rotsprite(dst, src, mask, corners, mask_color, dst_mask_color)
}

/// [`rotsprite_image`] for masks.
pub fn rotsprite_bitmap(dst: &mut Bitmap, src: &Bitmap, corners: [(i32, i32); 4]) -> Result<()> {
    rotsprite(dst, src, None, whole(corners), 0, 0)
}

/// [`rotsprite_image_subpixel`] for masks.
pub fn rotsprite_bitmap_subpixel(
    dst: &mut Bitmap,
    src: &Bitmap,
    corners: [(f64, f64); 4],
) -> Result<()> {
    rotsprite(dst, src, None, corners, 0, 0)
}

fn whole(corners: [(i32, i32); 4]) -> [(f64, f64); 4] {
    corners.map(|(x, y)| (f64::from(x), f64::from(y)))
}

fn rotsprite<R: Raster>(
    dst: &mut R,
    src: &R,
    mask: Option<&Bitmap>,
    corners: [(f64, f64); 4],
    mask_color: u32,
    dst_mask_color: u32,
) -> Result<()> {
    if corners
        .iter()
        .any(|(x, y)| !x.is_finite() || !y.is_finite())
    {
        return Err(crate::Error::Invalid("RotSprite corners must be finite"));
    }
    let bound = |pick: fn(&(f64, f64)) -> f64, round: fn(f64) -> f64, max: bool| {
        let values = corners.iter().map(pick);
        let value = if max {
            values.fold(f64::NEG_INFINITY, f64::max)
        } else {
            values.fold(f64::INFINITY, f64::min)
        };
        let value = round(value);
        if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value) {
            Ok(value as i32)
        } else {
            Err(crate::Error::ImageTooLarge)
        }
    };
    let xmin = bound(|c| c.0, f64::floor, false)?;
    let xmax = bound(|c| c.0, f64::ceil, true)?;
    let ymin = bound(|c| c.1, f64::floor, false)?;
    let ymax = bound(|c| c.1, f64::ceil, true)?;
    let (Some(rot_w), Some(rot_h)) = (xmax.checked_sub(xmin), ymax.checked_sub(ymin)) else {
        return Err(crate::Error::ImageTooLarge);
    };
    let Some(factor) = upscale_factor((rot_w, rot_h), src.size()) else {
        return Ok(());
    };
    let (Some(bw), Some(bh)) = (rot_w.checked_mul(factor), rot_h.checked_mul(factor)) else {
        return Err(crate::Error::ImageTooLarge);
    };
    let scaled = |(x, y): (f64, f64)| {
        (
            ((x - f64::from(xmin)) * f64::from(factor)).round() as i32,
            ((y - f64::from(ymin)) * f64::from(factor)).round() as i32,
        )
    };
    let [top_left, top_right, bottom_right, _] = corners.map(scaled);
    let bottom_left = (
        top_left.0 + bottom_right.0 - top_right.0,
        top_left.1 + bottom_right.1 - top_right.1,
    );
    let scaled = [top_left, top_right, bottom_right, bottom_left];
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
    with_scratch(|scratch| {
        let spr_copy = upscale(src, factor, scratch)?;
        let canvas = std::mem::take(&mut scratch.canvas);
        let mut bmp_copy = Grid::reuse(canvas, bw, bh, dst.kind(), mask_color)?;
        let bitmap = dst.kind() == Kind::Bitmap;
        if bitmap {
            // Masks keep LibreSprite's path: the destination is scaled up
            // under the mapped pixels and the result scaled back down.
            scale(
                &mut bmp_copy,
                dst,
                rect(0, 0, bw, bh)?,
                rect(xmin, ymin, rot_w, rot_h)?,
                dst_mask_color,
            );
        }
        map_parallelogram(
            &mut bmp_copy,
            &spr_copy,
            msk_copy.as_ref(),
            scaled,
            mask_color,
        );
        if bitmap {
            scale(
                dst,
                &bmp_copy,
                rect(xmin, ymin, rot_w, rot_h)?,
                rect(0, 0, bw, bh)?,
                mask_color,
            );
        } else {
            downsample(
                dst,
                &bmp_copy,
                factor,
                (xmin, ymin),
                mask_color,
                dst_mask_color,
            );
        }
        scratch.sprite = spr_copy.data;
        scratch.canvas = bmp_copy.data;
        Ok(())
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    /// EPX read pixel by pixel, as LibreSprite's Scale2x does.
    fn reference_scale2x(src: &[u32], w: usize, h: usize) -> Vec<u32> {
        let at = |x: usize, y: usize| src[y * w + x];
        let mut out = vec![0; 4 * w * h];
        for y in 0..h {
            for x in 0..w {
                let p = at(x, y);
                let a = if y > 0 { at(x, y - 1) } else { p };
                let b = if x + 1 < w { at(x + 1, y) } else { p };
                let c = if x > 0 { at(x - 1, y) } else { p };
                let d = if y + 1 < h { at(x, y + 1) } else { p };
                let row = 2 * w;
                out[2 * y * row + 2 * x] = if c == a && c != d && a != b { a } else { p };
                out[2 * y * row + 2 * x + 1] = if a == b && a != c && b != d { b } else { p };
                out[(2 * y + 1) * row + 2 * x] = if d == c && d != b && c != a { c } else { p };
                out[(2 * y + 1) * row + 2 * x + 1] = if b == d && b != a && d != c { d } else { p };
            }
        }
        out
    }

    fn pattern(w: usize, h: usize, seed: u32) -> Vec<u32> {
        let mut state = seed;
        (0..w * h)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (state >> 16) % 3
            })
            .collect()
    }

    #[test]
    fn rotsprite_adaptive_scale_respects_4096_threshold() {
        let cases = [
            (512, 8),
            (513, 4),
            (1024, 4),
            (1025, 2),
            (40_000, 2),
            (1, 8),
        ];
        for (size, factor) in cases {
            assert_eq!(upscale_factor((size, 1), (1, 1)), Some(factor), "{size}");
            assert_eq!(upscale_factor((1, size), (1, 1)), Some(factor), "{size}");
            assert_eq!(upscale_factor((1, 1), (size, 1)), Some(factor), "{size}");
            assert_eq!(upscale_factor((1, 1), (1, size)), Some(factor), "{size}");
        }
        for bad in [0, -1] {
            assert_eq!(upscale_factor((bad, 5), (5, 5)), None);
            assert_eq!(upscale_factor((5, bad), (5, 5)), None);
            assert_eq!(upscale_factor((5, 5), (bad, 5)), None);
            assert_eq!(upscale_factor((5, 5), (5, bad)), None);
        }
        // A huge size with a nonpositive one still returns nothing.
        assert_eq!(upscale_factor((9000, 0), (9000, 9000)), None);
    }

    #[test]
    fn rotsprite_scanline_matches_epx_at_image_edges() {
        let sizes = [
            (1, 1),
            (1, 5),
            (5, 1),
            (2, 2),
            (3, 3),
            (7, 4),
            (4, 7),
            (16, 9),
        ];
        for (index, &(w, h)) in sizes.iter().enumerate() {
            for seed in 0..8 {
                let src = pattern(w, h, seed * 31 + index as u32);
                let mut out = vec![u32::MAX; 4 * w * h];
                scale2x(&mut out, &src, w, h);
                assert_eq!(out, reference_scale2x(&src, w, h), "{w}x{h} seed {seed}");
            }
        }
        // A one-pixel-wide image repeats each pixel, even next to equal rows.
        let mut out = vec![0; 12];
        scale2x(&mut out, &[1, 2, 1], 1, 3);
        assert_eq!(out, [1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1]);
        // The known corner rules: a diagonal step fills the inner corners.
        let src = [1, 1, 0, 1, 0, 0, 0, 0, 0];
        let mut out = vec![9; 36];
        scale2x(&mut out, &src, 3, 3);
        assert_eq!(
            out[2 * 6 + 2],
            1,
            "interior top-left takes the shared colour"
        );
        assert_eq!(
            out[6 + 3],
            0,
            "the top edge pixel next to the step keeps its colour"
        );
        assert_eq!(out[2 * 6 + 3], 0, "interior top-right keeps its colour");
        assert_eq!(out, reference_scale2x(&src, 3, 3));
    }

    fn canvas(kind: Kind, factor: i32, centres: &[u32], noise: u32) -> Grid {
        let w = centres.len() as i32;
        let mut grid = Grid::reuse(Vec::new(), w * factor, factor, kind, noise).unwrap();
        for (u, &value) in centres.iter().enumerate() {
            grid.put(u as i32 * factor + factor / 2, factor / 2, value);
        }
        grid
    }

    #[test]
    fn rotsprite_downsample_uses_block_centre_for_all_depths() {
        let half_red = pack([255, 0, 0, 128]);
        let blue = pack([0, 0, 255, 255]);
        let magenta = pack([255, 0, 255, 255]);
        let clear_green = pack([0, 255, 0, 0]);
        let back = pack([0, 255, 0, 255]);
        // An opaque empty value shows the direct write is not a blend.
        let empty = pack([7, 7, 7, 255]);
        for factor in [2, 4, 8] {
            // RGBA: alpha 0 and the mask colour are skipped, empty pixels
            // take the source as it is, and others blend.
            let grid = canvas(
                Kind::Rgba,
                factor,
                &[clear_green, magenta, half_red, half_red, blue],
                0xDEAD_BEEF,
            );
            let mut dst = Image::blank(6, 1, Depth::Rgba, 0).unwrap();
            for (x, value) in [empty, back, empty, back, back, back]
                .into_iter()
                .enumerate()
            {
                Raster::put(&mut dst, x as i32, 0, value);
            }
            downsample(&mut dst, &grid, factor, (0, 0), magenta, empty);
            let got: Vec<u32> = (0..6).map(|x| Raster::get(&dst, x, 0)).collect();
            let blended = pack(rgba_normal(unpack(back), unpack(half_red), 255));
            assert_eq!(
                got,
                [empty, back, half_red, blended, blue, back],
                "rgba x{factor}"
            );

            // Grayscale: value | alpha << 8.
            let (half, clear, grey, mask) = (0x80_40, 0x00_90, 0xFF_20, 0xFF_77);
            let grid = canvas(
                Kind::Grayscale,
                factor,
                &[clear, mask, half, half, grey],
                0xFF_FF,
            );
            let mut dst = Image::blank(5, 1, Depth::Grayscale, 0).unwrap();
            let (gback, gempty) = (0xFF_C0, 0xFF_33);
            for (x, value) in [gempty, gback, gempty, gback, gback]
                .into_iter()
                .enumerate()
            {
                Raster::put(&mut dst, x as i32, 0, value);
            }
            downsample(&mut dst, &grid, factor, (0, 0), mask, gempty);
            let got: Vec<u32> = (0..5).map(|x| Raster::get(&dst, x, 0)).collect();
            let blended = pack(gray_normal(unpack(gback), unpack(half), 255));
            assert_eq!(got, [gempty, gback, half, blended, grey], "gray x{factor}");

            // Indexed: the mask index is skipped and anything else copied.
            let grid = canvas(Kind::Indexed, factor, &[3, 7, 0], 9);
            let mut dst = Image::blank(3, 1, Depth::Indexed, 5).unwrap();
            downsample(&mut dst, &grid, factor, (0, 0), 3, 5);
            let got: Vec<u32> = (0..3).map(|x| Raster::get(&dst, x, 0)).collect();
            assert_eq!(got, [5, 7, 0], "indexed x{factor}");
        }
        // Blocks that fall outside the destination are ignored.
        let grid = canvas(Kind::Indexed, 2, &[1, 2], 9);
        let mut dst = Image::blank(2, 1, Depth::Indexed, 0).unwrap();
        downsample(&mut dst, &grid, 2, (-1, 0), 0, 0);
        assert_eq!(dst.to_bytes(), [2, 0]);
    }
}
