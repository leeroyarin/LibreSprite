// SPDX-License-Identifier: GPL-2.0-only
// The legacy PCX implementation credits Shawn Hargreaves, David Capello, and LibreSprite contributors.

use crate::{Error, Result};
use pixelee_core::{
    Depth, Image, LayerFlag, MAX_IMAGE_BYTES, MAX_IMAGE_DIMENSION, PaletteEntry, Sprite,
};
use std::io::Write;

pub fn decode(bytes: &[u8]) -> Result<Sprite> {
    let (header, mut input) = bytes
        .split_at_checked(128)
        .ok_or(Error::Invalid("truncated PCX header"))?;
    if header[0] != 10 || header[2] > 1 || header[3] != 8 || !matches!(header[65], 1 | 3) {
        return Err(Error::Invalid("expected an 8-bit or 24-bit PCX image"));
    }
    let dimension = |start, end| {
        word(header, end)
            .checked_sub(word(header, start))
            .and_then(|span| span.checked_add(1))
            .filter(|&value| value <= MAX_IMAGE_DIMENSION)
            .ok_or(Error::Invalid("invalid PCX dimensions"))
    };
    let width = dimension(4, 8)?;
    let height = dimension(6, 10)?;
    let planes = usize::from(header[65]);
    let width_in = usize::from(word(header, 66));
    let width_out = usize::from(width);
    let depth = if planes == 1 {
        Depth::Indexed
    } else {
        Depth::Rgba
    };
    let size = width_out * usize::from(height) * depth.channels();
    if width_in < width_out
        || width_in > usize::from(MAX_IMAGE_DIMENSION) + 1
        || size > MAX_IMAGE_BYTES
    {
        return Err(Error::Invalid("invalid PCX scanline length"));
    }
    let mut pixels = Vec::with_capacity(size);
    let mut row = vec![0; width_in * planes];
    let has_rle = header[2] == 1;
    for _ in 0..height {
        let mut index = 0;
        while index < row.len() {
            let byte = next(&mut input)?;
            let (count, value) = if has_rle && byte >= 0xc0 {
                (usize::from(byte & 63), next(&mut input)?)
            } else {
                (1, byte)
            };
            if count == 0 || index + count > row.len() {
                return Err(Error::Invalid("PCX run exceeds the scanline"));
            }
            row[index..index + count].fill(value);
            index += count;
        }
        if planes == 1 {
            pixels.extend_from_slice(&row[..width_out]);
        } else {
            for x in 0..width_out {
                pixels.extend_from_slice(&[row[x], row[width_in + x], row[2 * width_in + x], 255]);
            }
        }
    }
    let mut sprite = Sprite::from_image(Image::from_bytes(width, height, depth, pixels)?)?;
    if planes == 1 {
        let entries = if let Some(trailing) = input.get(input.len().saturating_sub(769)..)
            && trailing.len() == 769
            && trailing[0] == 12
        {
            &trailing[1..]
        } else {
            &header[16..64]
        };
        let mut palette: Vec<_> = entries
            .chunks_exact(3)
            .map(|rgb| PaletteEntry {
                color: [rgb[0], rgb[1], rgb[2], 255],
                name: None,
            })
            .collect();
        palette.resize(
            256,
            PaletteEntry {
                color: [0, 0, 0, 255],
                name: None,
            },
        );
        let layer = sprite
            .layer_id_at(0)
            .expect("decoded PCX has an image layer");
        sprite.edit_layer(layer, |layer| layer.set_flag(LayerFlag::Background, true))?;
        sprite.palettes.insert(0, palette);
    }
    Ok(sprite)
}

pub fn encode(sprite: &Sprite, frame: u16, mut writer: impl Write) -> Result<()> {
    let image = if sprite.depth == Depth::Indexed {
        if sprite.palette(frame).len() > 256 {
            return Err(Error::Unsupported(
                "PCX supports at most 256 palette entries".into(),
            ));
        }
        sprite.render_indexed(frame, None, false)?
    } else {
        let image = sprite.render(frame, None, false)?;
        if image
            .to_bytes()
            .chunks_exact(4)
            .any(|pixel| pixel[3] != 255)
        {
            return Err(Error::Unsupported(
                "PCX export does not support alpha transparency".into(),
            ));
        }
        image
    };
    let planes = if sprite.depth == Depth::Rgba { 3 } else { 1 };
    let width = usize::from(image.width());
    let stride = width.next_multiple_of(2);
    let palette = |index: usize| -> [u8; 3] {
        if sprite.depth == Depth::Grayscale {
            return [index as u8; 3];
        }
        sprite
            .palette(frame)
            .get(index)
            .map_or([index as u8; 3], |entry| {
                [entry.color[0], entry.color[1], entry.color[2]]
            })
    };
    let mut header = [0; 128];
    header[..4].copy_from_slice(&[10, 5, 1, 8]);
    header[8..10].copy_from_slice(&(image.width() - 1).to_le_bytes());
    header[10..12].copy_from_slice(&(image.height() - 1).to_le_bytes());
    header[12..14].copy_from_slice(&320_u16.to_le_bytes());
    header[14..16].copy_from_slice(&200_u16.to_le_bytes());
    for (index, entry) in header[16..64].chunks_exact_mut(3).enumerate() {
        entry.copy_from_slice(&palette(index));
    }
    header[65] = planes;
    header[66..68].copy_from_slice(&(stride as u16).to_le_bytes());
    header[68] = 1;
    writer.write_all(&header)?;
    let channels = image.depth().channels();
    let mut row = vec![0; stride * usize::from(planes)];
    let mut encoded = Vec::with_capacity(row.len() * 2);
    for pixels in image.to_bytes().chunks_exact(width * channels) {
        for channel in 0..usize::from(planes) {
            for x in 0..width {
                row[channel * stride + x] = pixels[x * channels + channel];
            }
        }
        encoded.clear();
        let mut input = row.as_slice();
        while let Some(&value) = input.first() {
            let length = input
                .iter()
                .take(63)
                .take_while(|&&byte| byte == value)
                .count();
            if length > 1 || value >= 0xc0 {
                encoded.push(0xc0 | length as u8);
            }
            encoded.push(value);
            input = &input[length..];
        }
        writer.write_all(&encoded)?;
    }
    if planes == 1 {
        writer.write_all(&[12])?;
        let colors: Vec<_> = (0..256).flat_map(palette).collect();
        writer.write_all(&colors)?;
    }
    Ok(())
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn next(input: &mut &[u8]) -> Result<u8> {
    let (&byte, tail) = input
        .split_first()
        .ok_or(Error::Invalid("truncated PCX raster"))?;
    *input = tail;
    Ok(byte)
}
