// SPDX-License-Identifier: GPL-2.0-only

//! Embedded PNG and JPEG textures, decoded to RGBA within a shared memory budget.

use std::io::Cursor;

use image::ImageDecoder;
use image::codecs::jpeg::JpegDecoder;
use png::{ColorType, Decoder, Transformations};

use super::issue::{self, ModelIssue, Result, require};

/// Decoded bytes all textures of one model may use together.
pub const BUDGET_BYTES: usize = 128 * 1024 * 1024;
/// Widest and tallest texture accepted.
pub const MAX_SIDE: u32 = 4096;

/// An RGBA8 image, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn byte_size(&self) -> usize {
        self.rgba.len()
    }
}

fn check_size(width: u32, height: u32) -> Result<()> {
    require(
        (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height),
        issue::TEXTURE_SIZE,
    )
}

fn decode_png(bytes: &[u8]) -> Result<Image> {
    let mut decoder = Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let header = decoder
        .read_header_info()
        .map_err(|_| ModelIssue::new(issue::PNG))?;
    check_size(header.width, header.height)?;
    let mut reader = decoder
        .read_info()
        .map_err(|_| ModelIssue::new(issue::PNG))?;
    let length = reader
        .output_buffer_size()
        .ok_or(ModelIssue::new(issue::PNG))?;
    let mut packed = vec![0; length];
    let frame = reader
        .next_frame(&mut packed)
        .map_err(|_| ModelIssue::new(issue::PNG_PIXELS))?;
    let (width, height) = (frame.width, frame.height);
    let pixels = (width * height) as usize;
    let channels = match frame.color_type {
        ColorType::Grayscale => 1,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Rgb => 3,
        ColorType::Rgba => 4,
        ColorType::Indexed => return Err(ModelIssue::new(issue::PNG_PIXELS)),
    };
    require(
        frame.line_size == width as usize * channels,
        issue::PNG_PIXELS,
    )?;
    let mut rgba = Vec::with_capacity(pixels * 4);
    for p in packed[..pixels * channels].chunks_exact(channels) {
        rgba.extend_from_slice(&match p {
            [g] => [*g, *g, *g, 255],
            [g, a] => [*g, *g, *g, *a],
            [r, g, b] => [*r, *g, *b, 255],
            [r, g, b, a] => [*r, *g, *b, *a],
            _ => unreachable!(),
        });
    }
    Ok(Image {
        width,
        height,
        rgba,
    })
}

fn decode_jpeg(bytes: &[u8]) -> Result<Image> {
    let decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(|_| ModelIssue::new(issue::JPEG))?;
    let (width, height) = decoder.dimensions();
    check_size(width, height)?;
    let decoded = image::DynamicImage::from_decoder(decoder)
        .map_err(|_| ModelIssue::new(issue::JPEG_PIXELS))?;
    Ok(Image {
        width,
        height,
        rgba: decoded.to_rgba8().into_raw(),
    })
}

/// Decodes a PNG or JPEG by its signature.
pub fn decode(bytes: &[u8]) -> Result<Image> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        decode_jpeg(bytes)
    } else {
        Err(ModelIssue::new(issue::TEXTURE_FORMAT))
    }
}

/// Scales `image` down with premultiplied bilinear sampling until it fits in `limit` bytes.
pub fn fit(image: Image, limit: usize) -> Image {
    if image.byte_size() <= limit {
        return image;
    }
    let factor = (limit as f64 / image.byte_size() as f64).sqrt();
    let mut width = ((f64::from(image.width) * factor).floor() as u32).max(1);
    let mut height = ((f64::from(image.height) * factor).floor() as u32).max(1);
    while (width * height * 4) as usize > limit && (width > 1 || height > 1) {
        if width >= height {
            width -= 1;
        } else {
            height -= 1;
        }
    }
    let source = |x: i64, y: i64| -> [f64; 4] {
        let x = x.clamp(0, i64::from(image.width) - 1) as usize;
        let y = y.clamp(0, i64::from(image.height) - 1) as usize;
        let at = (y * image.width as usize + x) * 4;
        let p = &image.rgba[at..at + 4];
        let a = f64::from(p[3]) / 255.0;
        [
            f64::from(p[0]) * a,
            f64::from(p[1]) * a,
            f64::from(p[2]) * a,
            f64::from(p[3]),
        ]
    };
    let sx = f64::from(image.width) / f64::from(width);
    let sy = f64::from(image.height) / f64::from(height);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let fy = (f64::from(y) + 0.5) * sy - 0.5;
        let (y0, ty) = (fy.floor(), fy - fy.floor());
        for x in 0..width {
            let fx = (f64::from(x) + 0.5) * sx - 0.5;
            let (x0, tx) = (fx.floor(), fx - fx.floor());
            let (x0, y0) = (x0 as i64, y0 as i64);
            let corners = [
                (source(x0, y0), (1.0 - tx) * (1.0 - ty)),
                (source(x0 + 1, y0), tx * (1.0 - ty)),
                (source(x0, y0 + 1), (1.0 - tx) * ty),
                (source(x0 + 1, y0 + 1), tx * ty),
            ];
            let mut sum = [0.0; 4];
            for (p, w) in corners {
                for c in 0..4 {
                    sum[c] += p[c] * w;
                }
            }
            let alpha = sum[3] / 255.0;
            let color = |c: f64| {
                if alpha > 0.0 {
                    (c / alpha).round().clamp(0.0, 255.0) as u8
                } else {
                    0
                }
            };
            rgba.extend_from_slice(&[
                color(sum[0]),
                color(sum[1]),
                color(sum[2]),
                sum[3].round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    Image {
        width,
        height,
        rgba,
    }
}
