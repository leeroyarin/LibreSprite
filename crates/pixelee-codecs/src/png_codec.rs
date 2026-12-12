// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, Result};
use pixelee_core::{ColorProfile, Depth, Image, PaletteEntry, Sprite};
use png::{BitDepth, ColorType, Decoder, Encoder, Info, Limits, Transformations};
use std::borrow::Cow;
use std::io::{Cursor, Write};

pub fn decode(bytes: &[u8]) -> Result<Sprite> {
    decode_with_source_palette(bytes, None)
}

pub(crate) fn decode_with_source_palette(
    bytes: &[u8],
    source_palette: Option<&mut Vec<PaletteEntry>>,
) -> Result<Sprite> {
    let mut decoder = Decoder::new_with_limits(
        Cursor::new(bytes),
        Limits {
            bytes: pixelee_core::MAX_IMAGE_BYTES,
        },
    );
    let header = decoder.read_header_info()?;
    let indexed = header.color_type == ColorType::Indexed;
    let width = dimension(header.width)?;
    let height = dimension(header.height)?;
    let channels = match header.color_type {
        ColorType::Indexed => 1,
        ColorType::Grayscale | ColorType::GrayscaleAlpha => 2,
        ColorType::Rgb | ColorType::Rgba => 4,
    };
    if usize::from(width) * usize::from(height) * channels > pixelee_core::MAX_IMAGE_BYTES {
        return Err(Error::Invalid("decoded PNG is too large"));
    }
    if !indexed {
        decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    }
    let mut reader = decoder.read_info()?;
    if reader.info().animation_control.is_some() {
        return Err(Error::Unsupported(
            "animated PNG import is not available".to_owned(),
        ));
    }
    let length = reader
        .output_buffer_size()
        .filter(|&length| length <= pixelee_core::MAX_IMAGE_BYTES)
        .ok_or(Error::Invalid("decoded PNG is too large"))?;
    let mut packed = vec![0; length];
    let frame = reader.next_frame(&mut packed)?;
    packed.truncate(frame.buffer_size());
    let profile = reader
        .info()
        .icc_profile
        .as_deref()
        .map(ColorProfile::icc)
        .transpose()?;
    let mut sprite = match frame.color_type {
        ColorType::Indexed => {
            let palette = reader
                .info()
                .palette
                .as_deref()
                .ok_or(Error::Invalid("PNG has no palette"))?;
            let alpha = reader.info().trns.as_deref().unwrap_or(&[]);
            let mut palette: Vec<_> = palette
                .chunks_exact(3)
                .enumerate()
                .map(|(index, rgb)| PaletteEntry {
                    color: [
                        rgb[0],
                        rgb[1],
                        rgb[2],
                        alpha.get(index).copied().unwrap_or(255),
                    ],
                    name: None,
                })
                .collect();
            let pixels = unpack_indices(&packed, frame.line_size, width, frame.bit_depth);
            if pixels
                .iter()
                .any(|&index| usize::from(index) >= palette.len())
            {
                return Err(Error::Invalid("PNG references an invalid palette entry"));
            }
            let transparent =
                if let Some(index) = palette.iter().position(|entry| entry.color[3] == 0) {
                    index as u8
                } else {
                    // Sprite decoding can add a transparent entry or discard the indexed table.
                    if let Some(source) = source_palette {
                        source.extend_from_slice(&palette);
                    }
                    if palette.len() == 256 {
                        let mut sprite = opaque_indexed_as_rgba(width, height, &pixels, &palette)?;
                        sprite.set_color_profile(profile);
                        return Ok(sprite);
                    }
                    let index = palette.len() as u8;
                    palette.push(PaletteEntry {
                        color: [0; 4],
                        name: None,
                    });
                    index
                };
            let image = Image::from_bytes(width, height, Depth::Indexed, pixels)?;
            let mut sprite = Sprite::from_image(image)?;
            sprite.transparent = transparent;
            sprite.palettes.insert(0, palette);
            sprite
        }
        ColorType::Rgba => {
            Sprite::from_image(Image::from_bytes(width, height, Depth::Rgba, packed)?)?
        }
        ColorType::GrayscaleAlpha => {
            Sprite::from_image(Image::from_bytes(width, height, Depth::Grayscale, packed)?)?
        }
        ColorType::Rgb => {
            let rgba = packed
                .chunks_exact(3)
                .flat_map(|rgb| [rgb[0], rgb[1], rgb[2], 255])
                .collect();
            Sprite::from_image(Image::from_bytes(width, height, Depth::Rgba, rgba)?)?
        }
        ColorType::Grayscale => {
            let gray_alpha = packed.into_iter().flat_map(|gray| [gray, 255]).collect();
            Sprite::from_image(Image::from_bytes(
                width,
                height,
                Depth::Grayscale,
                gray_alpha,
            )?)?
        }
    };
    sprite.set_color_profile(profile);
    Ok(sprite)
}

fn dimension(value: u32) -> Result<u16> {
    if value == 0 || value > u32::from(pixelee_core::MAX_IMAGE_DIMENSION) {
        return Err(Error::Invalid("invalid PNG dimensions"));
    }
    Ok(value as u16)
}

fn unpack_indices(packed: &[u8], stride: usize, width: u16, depth: BitDepth) -> Vec<u8> {
    let bits = depth as usize;
    let per_byte = 8 / bits;
    let mask = ((1_u16 << bits) - 1) as u8;
    packed
        .chunks_exact(stride)
        .flat_map(|row| {
            (0..usize::from(width))
                .map(move |x| (row[x / per_byte] >> ((per_byte - 1 - x % per_byte) * bits)) & mask)
        })
        .collect()
}

fn opaque_indexed_as_rgba(
    width: u16,
    height: u16,
    pixels: &[u8],
    palette: &[PaletteEntry],
) -> Result<Sprite> {
    if pixels.len() > pixelee_core::MAX_IMAGE_BYTES / 4 {
        return Err(Error::Invalid("decoded PNG is too large"));
    }
    let rgba = pixels
        .iter()
        .flat_map(|&index| palette[usize::from(index)].color)
        .collect();
    Ok(Sprite::from_image(Image::from_bytes(
        width,
        height,
        Depth::Rgba,
        rgba,
    )?)?)
}

pub fn encode(
    image: &Image,
    palette: &[PaletteEntry],
    transparent: Option<u8>,
    writer: impl Write,
) -> Result<()> {
    encode_with_icc(image, palette, transparent, None, writer)
}

pub(crate) fn encode_with_icc(
    image: &Image,
    palette: &[PaletteEntry],
    transparent: Option<u8>,
    icc: Option<&[u8]>,
    writer: impl Write,
) -> Result<()> {
    let bytes = image.to_bytes();
    let mut info = Info::with_size(image.width().into(), image.height().into());
    info.icc_profile = icc.map(Cow::Borrowed);
    let mut encoder = Encoder::with_info(writer, info)?;
    encoder.set_depth(BitDepth::Eight);
    match image.depth() {
        Depth::Rgba => encoder.set_color(ColorType::Rgba),
        Depth::Grayscale => encoder.set_color(ColorType::GrayscaleAlpha),
        Depth::Indexed => {
            encoder.set_color(ColorType::Indexed);
            let needed = bytes
                .iter()
                .copied()
                .max()
                .map_or(0, |index| usize::from(index) + 1);
            let entries = palette.len().max(needed);
            if entries == 0 || entries > 256 {
                return Err(Error::Invalid("invalid PNG palette size"));
            }
            let colors = (0..entries).map(|index| {
                palette
                    .get(index)
                    .map_or([index as u8, index as u8, index as u8, 255], |entry| {
                        entry.color
                    })
            });
            let rgb: Vec<_> = colors.clone().flat_map(|[r, g, b, _]| [r, g, b]).collect();
            let alpha: Vec<_> = colors
                .enumerate()
                .map(|(index, color)| {
                    if transparent == Some(index as u8) {
                        0
                    } else {
                        color[3]
                    }
                })
                .collect();
            encoder.set_palette(rgb);
            if alpha.iter().any(|&alpha| alpha != 255) {
                encoder.set_trns(alpha);
            }
        }
    }
    let mut output = encoder.write_header()?;
    output.write_image_data(&bytes)?;
    output.finish()?;
    Ok(())
}
