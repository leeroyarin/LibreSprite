// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, Result};
use std::sync::Arc;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u16,
    height: u16,
    depth: Depth,
    bytes: Arc<[u8]>,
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

impl Image {
    pub fn from_bytes(width: u16, height: u16, depth: Depth, bytes: Vec<u8>) -> Result<Self> {
        if bytes.len() != buffer_len(width, height, depth)? {
            return Err(Error::Invalid("incorrect pixel buffer length"));
        }
        Ok(Self {
            width,
            height,
            depth,
            bytes: bytes.into(),
        })
    }

    pub fn blank(width: u16, height: u16, depth: Depth, value: u8) -> Result<Self> {
        Self::from_bytes(
            width,
            height,
            depth,
            vec![value; buffer_len(width, height, depth)?],
        )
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
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        Arc::make_mut(&mut self.bytes)
    }

    pub fn pixel(&self, x: u16, y: u16) -> Option<&[u8]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let channels = self.depth.channels();
        let index = (usize::from(y) * usize::from(self.width) + usize::from(x)) * channels;
        Some(&self.bytes[index..index + channels])
    }

    pub fn set_pixel(&mut self, x: u16, y: u16, pixel: &[u8]) -> bool {
        if self.pixel(x, y).is_none_or(|before| before == pixel)
            || pixel.len() != self.depth.channels()
        {
            return false;
        }
        let index = (usize::from(y) * usize::from(self.width) + usize::from(x)) * pixel.len();
        self.pixels_mut()[index..index + pixel.len()].copy_from_slice(pixel);
        true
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
        if let Some((x0, y0, x1, y1)) = self.overlap(source, x, y) {
            let channels = self.depth.channels();
            let destination_width = usize::from(self.width);
            let source_width = usize::from(source.width);
            let destination = self.pixels_mut();
            let length = (x1 - x0) * channels;
            for row in y0..y1 {
                let start = (row * destination_width + x0) * channels;
                let input = ((row as i32 - y) as usize * source_width + (x0 as i32 - x) as usize)
                    * channels;
                destination[start..start + length]
                    .copy_from_slice(&source.bytes[input..input + length]);
            }
        }
        Ok(())
    }

    pub(crate) fn composite(
        &mut self,
        source: &Self,
        x: i32,
        y: i32,
        blend: impl Fn(Rgba, &[u8]) -> Rgba,
    ) {
        let Some((x0, y0, x1, y1)) = self.overlap(source, x, y) else {
            return;
        };
        let channels = source.depth.channels();
        let destination_width = usize::from(self.width);
        let source_width = usize::from(source.width);
        let destination = self.pixels_mut();
        for row in y0..y1 {
            let start = (row * destination_width + x0) * 4;
            let input =
                ((row as i32 - y) as usize * source_width + (x0 as i32 - x) as usize) * channels;
            let from = source.bytes[input..input + (x1 - x0) * channels].chunks_exact(channels);
            let to = destination[start..start + (x1 - x0) * 4].chunks_exact_mut(4);
            for (source, destination) in from.zip(to) {
                let color = [
                    destination[0],
                    destination[1],
                    destination[2],
                    destination[3],
                ];
                destination.copy_from_slice(&blend(color, source));
            }
        }
    }

    pub(crate) fn blit_indices(
        &mut self,
        source: &Self,
        x: i32,
        y: i32,
        transparent: u8,
        background: bool,
    ) {
        let Some((x0, y0, x1, y1)) = self.overlap(source, x, y) else {
            return;
        };
        let destination_width = usize::from(self.width);
        let source_width = usize::from(source.width);
        let destination = self.pixels_mut();
        for row in y0..y1 {
            let start = row * destination_width + x0;
            let input = (row as i32 - y) as usize * source_width + (x0 as i32 - x) as usize;
            let from = &source.bytes[input..input + (x1 - x0)];
            let to = &mut destination[start..start + (x1 - x0)];
            for (&index, pixel) in from.iter().zip(to) {
                if background || index != transparent {
                    *pixel = index;
                }
            }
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
        for (index, pixel) in image.pixels_mut().chunks_exact_mut(channels).enumerate() {
            let x = index % usize::from(width) * usize::from(self.width) / usize::from(width);
            let y = index / usize::from(width) * usize::from(self.height) / usize::from(height);
            let input = (y * usize::from(self.width) + x) * channels;
            pixel.copy_from_slice(&self.bytes[input..input + channels]);
        }
        Ok(image)
    }

    pub fn bounds_where(&self, keep: impl Fn(&[u8]) -> bool) -> Option<Rect> {
        let mut left = self.width;
        let mut top = self.height;
        let mut right = 0;
        let mut bottom = 0;
        let width = usize::from(self.width);
        for (index, pixel) in self.bytes.chunks_exact(self.depth.channels()).enumerate() {
            if keep(pixel) {
                let x = (index % width) as u16;
                let y = (index / width) as u16;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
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
