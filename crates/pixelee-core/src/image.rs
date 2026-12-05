// SPDX-License-Identifier: GPL-2.0-only

use crate::tile::{SIDE, Tiles, position};
use crate::{Error, Result};

pub type Rgba = [u8; 4];
pub const MAX_IMAGE_DIMENSION: u16 = 16_384;
pub const MAX_IMAGE_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Depth {
    Indexed = 8,
    Grayscale = 16,
    Rgba = 32,
}

impl Depth {
    pub fn channels(self) -> usize {
        self as usize / 8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Debug)]
pub struct Image {
    width: u16,
    height: u16,
    depth: Depth,
    // Growth moves the viewport while keeping existing pixels in the same tiles.
    origin_x: i32,
    origin_y: i32,
    tiles: Tiles,
}

pub fn buffer_len(width: u16, height: u16, depth: Depth) -> Result<usize> {
    if width == 0 || height == 0 {
        return Err(Error::Invalid("empty image dimensions"));
    }
    if width > MAX_IMAGE_DIMENSION || height > MAX_IMAGE_DIMENSION {
        return Err(Error::ImageTooLarge);
    }
    let size = usize::from(width) * usize::from(height) * depth.channels();
    if size > MAX_IMAGE_BYTES {
        return Err(Error::ImageTooLarge);
    }
    Ok(size)
}

impl PartialEq for Image {
    fn eq(&self, other: &Self) -> bool {
        if (self.width, self.height, self.depth) != (other.width, other.height, other.depth) {
            return false;
        }
        if (self.origin_x, self.origin_y, self.tiles.fill())
            == (other.origin_x, other.origin_y, other.tiles.fill())
        {
            return self.tiles.equal_tiles(&other.tiles);
        }
        let width = usize::from(self.width);
        for y in 0..usize::from(self.height) {
            let mut x = 0;
            while x < width {
                let span = self.span_width(x, width).min(other.span_width(x, width));
                if self.row(x, y, span) != other.row(x, y, span) {
                    return false;
                }
                x += span;
            }
        }
        true
    }
}

impl Eq for Image {}

impl Image {
    pub fn from_bytes(width: u16, height: u16, depth: Depth, bytes: Vec<u8>) -> Result<Self> {
        let mut image = Self::blank(width, height, depth, 0)?;
        image.replace_bytes(&bytes)?;
        Ok(image)
    }

    pub fn blank(width: u16, height: u16, depth: Depth, value: u8) -> Result<Self> {
        buffer_len(width, height, depth)?;
        Ok(Self {
            width,
            height,
            depth,
            origin_x: 0,
            origin_y: 0,
            tiles: Tiles::new(value),
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    pub fn byte_len(&self) -> usize {
        usize::from(self.width) * usize::from(self.height) * self.depth.channels()
    }

    /// Copies this image to a row-major buffer for byte-oriented hosts and formats.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = vec![0; self.byte_len()];
        let channels = self.depth.channels();
        let stride = usize::from(self.width) * channels;
        for (x, y, width, height) in self.tile_spans() {
            let start = x * channels;
            let end = start + width * channels;
            let source = self.tiles.rows(
                self.origin_x + x as i32,
                self.origin_y + y as i32,
                channels,
                width,
                height,
            );
            for (row, pixels) in bytes.chunks_exact_mut(stride).skip(y).zip(source) {
                row[start..end].copy_from_slice(pixels);
            }
        }
        bytes
    }

    pub fn replace_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.len() != self.byte_len() {
            return Err(Error::Invalid("incorrect pixel buffer length"));
        }
        let mut tiles = Tiles::default();
        let channels = self.depth.channels();
        let stride = usize::from(self.width) * channels;
        for (x, y, width, height) in self.tile_spans() {
            let start = x * channels;
            let end = start + width * channels;
            let input = bytes
                .chunks_exact(stride)
                .skip(y)
                .take(height)
                .map(|row| &row[start..end]);
            if input.clone().any(|row| row.iter().any(|&byte| byte != 0)) {
                let destination = tiles.rows_mut(
                    self.origin_x + x as i32,
                    self.origin_y + y as i32,
                    channels,
                    width,
                    height,
                );
                for (row, pixels) in destination.zip(input) {
                    row.copy_from_slice(pixels);
                }
            }
        }
        self.tiles = tiles;
        Ok(())
    }

    fn tile_spans(&self) -> impl Iterator<Item = (usize, usize, usize, usize)> {
        let width = usize::from(self.width);
        let height = usize::from(self.height);
        let mut y = 0;
        std::iter::from_fn(move || {
            if y == height {
                return None;
            }
            let top = y;
            let rows = (height - y).min(SIDE - position(self.origin_y + y as i32));
            y += rows;
            let mut x = 0;
            Some(std::iter::from_fn(move || {
                if x == width {
                    return None;
                }
                let left = x;
                let columns = self.span_width(x, width);
                x += columns;
                Some((left, top, columns, rows))
            }))
        })
        .flatten()
    }

    pub fn fill_pixel(&mut self, pixel: &[u8]) {
        let channels = self.depth.channels();
        assert_eq!(pixel.len(), channels);
        if pixel.iter().all(|&byte| byte == pixel[0]) {
            self.tiles = Tiles::new(pixel[0]);
            return;
        }
        self.tiles = Tiles::default();
        let width = usize::from(self.width);
        for y in 0..usize::from(self.height) {
            let mut x = 0;
            while x < width {
                let span = self.span_width(x, width);
                for destination in self.row_mut(x, y, span).chunks_exact_mut(channels) {
                    destination.copy_from_slice(pixel);
                }
                x += span;
            }
        }
    }

    pub fn pixel(&self, x: u16, y: u16) -> Option<&[u8]> {
        (x < self.width && y < self.height).then(|| self.row(x.into(), y.into(), 1))
    }

    pub fn set_pixel(&mut self, x: u16, y: u16, pixel: &[u8]) -> bool {
        if pixel.len() != self.depth.channels()
            || self.pixel(x, y).is_none_or(|before| before == pixel)
        {
            return false;
        }
        self.row_mut(x.into(), y.into(), 1).copy_from_slice(pixel);
        true
    }

    pub(crate) fn grow(
        &mut self,
        width: u16,
        height: u16,
        offset_x: u16,
        offset_y: u16,
        fill: u8,
    ) -> Result<()> {
        buffer_len(width, height, self.depth)?;
        let left = usize::from(offset_x);
        let top = usize::from(offset_y);
        let right = left + usize::from(self.width);
        let bottom = top + usize::from(self.height);
        let new_width = usize::from(width);
        let new_height = usize::from(height);
        debug_assert!(right <= new_width && bottom <= new_height);
        self.origin_x -= i32::from(offset_x);
        self.origin_y -= i32::from(offset_y);
        self.width = width;
        self.height = height;
        if fill != self.tiles.fill() {
            self.fill_area(0, 0, new_width, top, fill);
            self.fill_area(0, bottom, new_width, new_height, fill);
            self.fill_area(0, top, left, bottom, fill);
            self.fill_area(right, top, new_width, bottom, fill);
        }
        Ok(())
    }

    fn fill_area(&mut self, left: usize, top: usize, right: usize, bottom: usize, fill: u8) {
        for y in top..bottom {
            let mut x = left;
            while x < right {
                let span = self.span_width(x, right);
                self.row_mut(x, y, span).fill(fill);
                x += span;
            }
        }
    }

    fn span_width(&self, x: usize, stop: usize) -> usize {
        let local = position(self.origin_x + x as i32);
        (stop - x).min(SIDE - local)
    }

    fn row(&self, x: usize, y: usize, width: usize) -> &[u8] {
        self.tiles.row(
            self.origin_x + x as i32,
            self.origin_y + y as i32,
            self.depth.channels(),
            width,
        )
    }

    fn row_mut(&mut self, x: usize, y: usize, width: usize) -> &mut [u8] {
        self.tiles.row_mut(
            self.origin_x + x as i32,
            self.origin_y + y as i32,
            self.depth.channels(),
            width,
        )
    }

    fn overlap(&self, source: &Self, x: i32, y: i32) -> Option<(usize, usize, usize, usize)> {
        let x1 = x
            .saturating_add(i32::from(source.width))
            .min(i32::from(self.width));
        let y1 = y
            .saturating_add(i32::from(source.height))
            .min(i32::from(self.height));
        let x0 = x.max(0);
        let y0 = y.max(0);
        (x1 > x0 && y1 > y0).then_some((x0 as usize, y0 as usize, x1 as usize, y1 as usize))
    }

    pub fn blit(&mut self, source: &Self, x: i32, y: i32) -> Result<()> {
        if self.depth != source.depth {
            return Err(Error::Invalid("mismatched image depths"));
        }
        self.edit_overlap(source, x, y, |destination, input| {
            destination.copy_from_slice(input);
        });
        Ok(())
    }

    pub(crate) fn composite(
        &mut self,
        source: &Self,
        x: i32,
        y: i32,
        blend: impl Fn(Rgba, &[u8]) -> Rgba,
    ) {
        let channels = source.depth.channels();
        self.edit_overlap(source, x, y, |destination, input| {
            for (destination, pixel) in destination
                .chunks_exact_mut(4)
                .zip(input.chunks_exact(channels))
            {
                let color = destination.try_into().expect("RGBA output");
                destination.copy_from_slice(&blend(color, pixel));
            }
        });
    }

    pub(crate) fn blit_indices(
        &mut self,
        source: &Self,
        x: i32,
        y: i32,
        transparent: u8,
        background: bool,
    ) {
        self.edit_overlap(source, x, y, |destination, input| {
            for (pixel, &index) in destination.iter_mut().zip(input) {
                if background || index != transparent {
                    *pixel = index;
                }
            }
        });
    }

    fn edit_overlap(
        &mut self,
        source: &Self,
        x: i32,
        y: i32,
        mut edit: impl FnMut(&mut [u8], &[u8]),
    ) {
        let Some((left, top, right, bottom)) = self.overlap(source, x, y) else {
            return;
        };
        let mut row = top;
        while row < bottom {
            let destination_y = self.origin_y + row as i32;
            let source_y = source.origin_y + row as i32 - y;
            let height = (bottom - row)
                .min(SIDE - position(destination_y))
                .min(SIDE - position(source_y));
            let mut col = left;
            while col < right {
                let input_x = (col as i32 - x) as usize;
                let width = self
                    .span_width(col, right)
                    .min(source.span_width(input_x, usize::from(source.width)));
                let destination = self.tiles.rows_mut(
                    self.origin_x + col as i32,
                    destination_y,
                    self.depth.channels(),
                    width,
                    height,
                );
                let input = source.tiles.rows(
                    source.origin_x + input_x as i32,
                    source_y,
                    source.depth.channels(),
                    width,
                    height,
                );
                for (destination, input) in destination.zip(input) {
                    edit(destination, input);
                }
                col += width;
            }
            row += height;
        }
    }

    pub fn crop(&self, bounds: Rect, fill: u8) -> Result<Self> {
        let mut image = Self::blank(bounds.w, bounds.h, self.depth, fill)?;
        image.blit(self, bounds.x.saturating_neg(), bounds.y.saturating_neg())?;
        Ok(image)
    }

    pub fn resize(&self, width: u16, height: u16) -> Result<Self> {
        let mut image = Self::blank(width, height, self.depth, 0)?;
        let channels = self.depth.channels();
        let width = usize::from(width);
        let height = usize::from(height);
        for y in 0..height {
            let input_y = y * usize::from(self.height) / height;
            let mut x = 0;
            while x < width {
                let span = image.span_width(x, width);
                for (column, pixel) in image
                    .row_mut(x, y, span)
                    .chunks_exact_mut(channels)
                    .enumerate()
                {
                    let input_x = (x + column) * usize::from(self.width) / width;
                    pixel.copy_from_slice(self.row(input_x, input_y, 1));
                }
                x += span;
            }
        }
        Ok(image)
    }

    pub fn bounds_where(&self, keep: impl Fn(&[u8]) -> bool) -> Option<Rect> {
        let mut left = self.width;
        let mut top = self.height;
        let mut right = 0;
        let mut bottom = 0;
        let width = usize::from(self.width);
        for y in 0..self.height {
            let mut x = 0;
            while x < width {
                let span = self.span_width(x, width);
                let row = self.row(x, usize::from(y), span);
                for (column, pixel) in row.chunks_exact(self.depth.channels()).enumerate() {
                    if keep(pixel) {
                        let column = (x + column) as u16;
                        left = left.min(column);
                        top = top.min(y);
                        right = right.max(column + 1);
                        bottom = bottom.max(y + 1);
                    }
                }
                x += span;
            }
        }
        (left < right).then(|| Rect {
            x: left.into(),
            y: top.into(),
            w: right - left,
            h: bottom - top,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pixel_keeps_all_other_dense_tiles_shared_with_undo() {
        let size = 2048;
        let bytes = vec![17; usize::from(size) * usize::from(size) * 4];
        let before = Image::from_bytes(size, size, Depth::Rgba, bytes).unwrap();
        let mut after = before.clone();
        assert!(after.set_pixel(34, 35, &[3, 2, 1, 255]));
        assert_eq!(before.pixel(34, 35), Some([17; 4].as_slice()));
        let mut detached_tiles = 0;
        for y in (0..size).step_by(SIDE) {
            for x in (0..size).step_by(SIDE) {
                let before_ptr = before.pixel(x, y).unwrap().as_ptr();
                let after_ptr = after.pixel(x, y).unwrap().as_ptr();
                detached_tiles += usize::from(before_ptr != after_ptr);
            }
        }
        assert_eq!(detached_tiles, 1);
        println!(
            "Undo retains {} detached pixel bytes of a {}-byte image",
            detached_tiles * SIDE * SIDE * after.depth().channels(),
            before.byte_len()
        );
    }

    #[test]
    fn growth_preserves_tile_addresses_and_fills_new_indexed_pixels() {
        let mut image = Image::from_bytes(65, 35, Depth::Indexed, vec![3; 65 * 35]).unwrap();
        let saved = image.clone();
        image.grow(103, 40, 35, 2, 7).unwrap();
        assert_eq!(
            image.pixel(67, 4).unwrap().as_ptr(),
            saved.pixel(32, 2).unwrap().as_ptr()
        );
        assert_eq!(image.pixel(66, 34), Some([3].as_slice()));
        assert_eq!(image.pixel(34, 34), Some([7].as_slice()));
        assert_eq!(image.pixel(67, 1), Some([7].as_slice()));
        assert_eq!(image.pixel(102, 34), Some([7].as_slice()));
        assert_eq!(image.pixel(67, 39), Some([7].as_slice()));

        let before = image.to_bytes();
        assert!(image.replace_bytes(&before[..before.len() - 1]).is_err());
        assert_eq!(image.to_bytes(), before);
        assert_eq!(
            image,
            Image::from_bytes(103, 40, Depth::Indexed, before).unwrap()
        );
    }

    #[test]
    fn row_major_bytes_and_crop_preserve_partial_tiles_at_every_depth() {
        for depth in [Depth::Indexed, Depth::Grayscale, Depth::Rgba] {
            let channels = depth.channels();
            let input: Vec<u8> = (0..67 * 39 * channels).map(|i| (i % 251) as u8).collect();
            let image = Image::from_bytes(67, 39, depth, input.clone()).unwrap();
            assert_eq!(image.to_bytes(), input);
            let cropped = image
                .crop(
                    Rect {
                        x: 29,
                        y: 31,
                        w: 39,
                        h: 9,
                    },
                    253,
                )
                .unwrap();
            for y in 0..9 {
                for x in 0..39 {
                    let expected = image.pixel(29 + x, 31 + y);
                    assert_eq!(
                        cropped.pixel(x, y).unwrap(),
                        expected.unwrap_or(&[253; 4][..channels])
                    );
                }
            }
        }
    }
}
