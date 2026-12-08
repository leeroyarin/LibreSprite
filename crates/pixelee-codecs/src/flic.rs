// SPDX-License-Identifier: GPL-2.0-only
// FLIC format references include the MIT-licensed library by David Capello and Igara Studio S.A.

use crate::{Error, Result};
use pixelee_core::ink::RgbMap;
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerFlag, PaletteEntry, Sprite};
use std::io::{Seek, SeekFrom, Write};

const FLI: u16 = 0xaf11;
const FLC: u16 = 0xaf12;
const FRAME: u16 = 0xf1fa;
const MAX_FRAMES: usize = 10_000;
const INVALID: Error = Error::Invalid("invalid or truncated FLI/FLC data");

pub fn decode(bytes: &[u8]) -> Result<Sprite> {
    let mut header = Input(bytes.get(..128).ok_or(INVALID)?);
    let size = header.u32()? as usize;
    let file = bytes
        .get(..size)
        .filter(|file| file.len() >= 128)
        .ok_or(INVALID)?;
    let kind = header.u16()?;
    let count = usize::from(header.u16()?);
    let width = match header.u16()? {
        0 => 320,
        width => width,
    };
    let height = match header.u16()? {
        0 => 200,
        height => height,
    };
    let depth = header.u16()?;
    header.take(2)?;
    let delay = match kind {
        FLI => match header.u16()? {
            0 => 70,
            ticks => (u32::from(ticks) * 1000 / 70).min(u32::from(u16::MAX)) as u16,
        },
        FLC => u16::try_from(header.u32()?)
            .map_err(|_| Error::Invalid("FLIC duration exceeds ASE timing range"))?
            .max(1),
        _ => return Err(INVALID),
    };
    if !matches!(depth, 0 | 8) || count == 0 || count > MAX_FRAMES {
        return Err(INVALID);
    }
    let w = usize::from(width);
    let h = usize::from(height);
    if u64::from(width) * u64::from(height) * count as u64 > 256 * 1024 * 1024 {
        return Err(Error::Invalid("FLIC exceeds animation limits"));
    }
    let mut sprite = Sprite::empty(width, height, Depth::Indexed)?;
    let mut background = Layer::image("Background");
    background.set_flag(LayerFlag::Background, true);
    let layer = sprite.add_layer(background, 0)?;
    let mut pixels = vec![0; w * h];
    let mut palette = [[0; 3]; 256];
    let mut previous_palette = palette;
    let mut previous_pixels = pixels.clone();
    let mut previous_image = None;
    let mut sequential = 128;
    for index in 0..count {
        let offset = if kind == FLC && index < 2 {
            let field = 80 + 4 * index;
            let absolute = Input(&file[field..field + 4]).u32()? as usize;
            if absolute > 0 { absolute } else { sequential }
        } else {
            sequential
        };
        let mut next = Input(file.get(offset..).ok_or(INVALID)?);
        let size = (next.u32()? as usize).checked_sub(4).ok_or(INVALID)?;
        let mut frame = Input(next.take(size)?);
        sequential = offset + size + 4;
        if frame.u16()? != FRAME {
            return Err(INVALID);
        }
        let chunks = frame.u16()?;
        let duration = frame.u16()?;
        frame.take(6)?;
        let duration = if kind == FLC && duration > 0 {
            duration
        } else {
            delay
        };
        for _ in 0..chunks {
            let size = (frame.u32()? as usize).checked_sub(6).ok_or(INVALID)?;
            let kind = frame.u16()?;
            let mut data = Input(frame.take(size)?);
            match kind {
                4 | 11 => color_map(&mut data, &mut palette, kind == 11)?,
                7 => delta(&mut data, &mut pixels, w)?,
                12 => line_delta(&mut data, &mut pixels, w)?,
                13 => pixels.fill(0),
                15 => run_lines(&mut data, &mut pixels, w)?,
                16 => pixels.copy_from_slice(data.take(w * h)?),
                _ => {}
            }
        }
        let image_changed = previous_image.is_none() || previous_pixels != pixels;
        let palette_changed = index == 0 || previous_palette != palette;
        if !image_changed
            && !palette_changed
            && let Some(last) = sprite.frames().last()
            && let Some(combined) = last.duration().checked_add(duration)
        {
            sprite.set_frame_duration(sprite.frames().len() as u16 - 1, combined)?;
            continue;
        }
        let out_index = sprite.append_frame(duration)?;
        if palette_changed {
            sprite.palettes.insert(
                out_index,
                palette
                    .iter()
                    .map(|&[r, g, b]| PaletteEntry {
                        color: [r, g, b, 255],
                        name: None,
                    })
                    .collect(),
            );
            previous_palette = palette;
        }
        let mut cel = if image_changed {
            previous_image = Some(out_index);
            previous_pixels.clone_from(&pixels);
            Cel::image(Image::from_bytes(
                width,
                height,
                Depth::Indexed,
                pixels.clone(),
            )?)
        } else {
            let image = sprite
                .image(previous_image.ok_or(INVALID)?, layer)
                .ok_or(INVALID)?
                .clone();
            Cel::image(image)
        };
        if !image_changed {
            cel.data = CelData::Link(previous_image.ok_or(INVALID)?);
        }
        sprite.set_cel(out_index, layer, cel)?;
    }
    Ok(sprite)
}

fn color_map(data: &mut Input<'_>, palette: &mut [[u8; 3]; 256], old: bool) -> Result<()> {
    let mut index = 0;
    for _ in 0..data.u16()? {
        index += usize::from(data.u8()?);
        let count = match data.u8()? {
            0 => 256,
            n => usize::from(n),
        };
        let entries = palette.get_mut(index..index + count).ok_or(INVALID)?;
        for color in entries {
            color.copy_from_slice(data.take(3)?);
            if old {
                *color = color.map(|value| (255 * u16::from(value.min(63)) / 63) as u8);
            }
        }
        index += count;
    }
    Ok(())
}

fn run_lines(data: &mut Input<'_>, pixels: &mut [u8], width: usize) -> Result<()> {
    for row in pixels.chunks_exact_mut(width) {
        data.u8()?;
        let mut x = 0;
        while x < width {
            let length = data.i8()?;
            if length == 0 {
                return Err(INVALID);
            }
            let end = x + usize::from(length.unsigned_abs());
            let segment = row.get_mut(x..end).ok_or(INVALID)?;
            if length < 0 {
                segment.copy_from_slice(data.take(segment.len())?);
            } else {
                segment.fill(data.u8()?);
            }
            x = end;
        }
    }
    Ok(())
}

fn line_delta(data: &mut Input<'_>, pixels: &mut [u8], width: usize) -> Result<()> {
    let first = usize::from(data.u16()?);
    let lines = usize::from(data.u16()?);
    let window = pixels
        .get_mut(first * width..(first + lines) * width)
        .ok_or(INVALID)?;
    for row in window.chunks_exact_mut(width) {
        let mut x = 0;
        for _ in 0..data.u8()? {
            x += usize::from(data.u8()?);
            let count = data.i8()?;
            let end = x + usize::from(count.unsigned_abs());
            let segment = row.get_mut(x..end).ok_or(INVALID)?;
            if count >= 0 {
                segment.copy_from_slice(data.take(segment.len())?);
            } else {
                segment.fill(data.u8()?);
            }
            x = end;
        }
    }
    Ok(())
}

fn delta(data: &mut Input<'_>, pixels: &mut [u8], width: usize) -> Result<()> {
    let mut y = 0;
    for _ in 0..data.u16()? {
        let count = loop {
            let opcode = data.u16()?;
            match opcode >> 14 {
                0 => break opcode,
                2 => *pixels.get_mut((y + 1) * width - 1).ok_or(INVALID)? = opcode as u8,
                3 => {
                    y += usize::from((opcode as i16).unsigned_abs());
                    if y >= pixels.len() / width {
                        return Err(INVALID);
                    }
                }
                _ => return Err(INVALID),
            }
        };
        let row = pixels.get_mut(y * width..(y + 1) * width).ok_or(INVALID)?;
        let mut x = 0;
        for _ in 0..count {
            x += usize::from(data.u8()?);
            let words = data.i8()?;
            let end = x + 2 * usize::from(words.unsigned_abs());
            let segment = row.get_mut(x..end).ok_or(INVALID)?;
            if words >= 0 {
                segment.copy_from_slice(data.take(segment.len())?);
            } else {
                let pair = data.take(2)?;
                for word in segment.chunks_exact_mut(2) {
                    word.copy_from_slice(pair);
                }
            }
            x = end;
        }
        y += 1;
    }
    Ok(())
}

pub fn encode(sprite: &Sprite, writer: &mut (impl Write + Seek)) -> Result<()> {
    if sprite.frames().is_empty() {
        return Err(Error::Invalid(
            "FLI/FLC requires a sprite with at least one frame",
        ));
    }
    let delay = sprite
        .frames()
        .iter()
        .map(|frame| frame.duration().max(1))
        .reduce(gcd)
        .ok_or(INVALID)?;
    let count: usize = sprite
        .frames()
        .iter()
        .map(|frame| usize::from(frame.duration().max(1) / delay))
        .sum();
    if count > MAX_FRAMES
        || count as u64 * u64::from(sprite.width) * u64::from(sprite.height) > 256 * 1024 * 1024
    {
        return Err(Error::Invalid("FLIC exceeds animation limits"));
    }

    let quantized = if sprite.depth == Depth::Indexed {
        None
    } else {
        let last_frame = u16::try_from(sprite.frames().len() - 1)
            .map_err(|_| Error::Invalid("FLIC exceeds animation limits"))?;
        let mut colors = sprite.create_palette(0..=last_frame, 256, false)?;
        if colors.is_empty() {
            colors.push([0, 0, 0, 255]);
        }
        let entries: Vec<PaletteEntry> = colors
            .into_iter()
            .map(|color| PaletteEntry { color, name: None })
            .collect();
        let mut rgbmap = RgbMap::new(&entries, None);
        let mut images = Vec::with_capacity(sprite.frames().len());
        for index in 0..sprite.frames().len() {
            let rgba = sprite.render(index as u16, None, false)?;
            let indices: Vec<u8> = rgba
                .to_bytes()
                .chunks_exact(4)
                .map(|px| rgbmap.map_color([px[0], px[1], px[2], px[3]]))
                .collect();
            images.push(Image::from_bytes(
                rgba.width(),
                rgba.height(),
                Depth::Indexed,
                indices,
            )?);
        }
        Some((entries, images))
    };

    let origin = writer.stream_position()?;
    let mut header = [0; 128];
    header[4..6].copy_from_slice(&FLC.to_le_bytes());
    header[6..8].copy_from_slice(&(count as u16).to_le_bytes());
    header[8..10].copy_from_slice(&sprite.width.to_le_bytes());
    header[10..12].copy_from_slice(&sprite.height.to_le_bytes());
    header[12..14].copy_from_slice(&8_u16.to_le_bytes());
    header[16..20].copy_from_slice(&u32::from(delay).to_le_bytes());
    header[80..84].copy_from_slice(&128_u32.to_le_bytes());
    writer.write_all(&header)?;
    let mut written = 0;
    for (index, frame) in sprite.frames().iter().enumerate() {
        let bytes = match &quantized {
            Some((entries, images)) => frame_pixels_from_image(&images[index], entries)?,
            None => frame_pixels(sprite, index as u16)?,
        };
        for _ in 0..frame.duration().max(1) / delay {
            if written == 1 {
                let offset = (writer.stream_position()? - origin) as u32;
                header[84..88].copy_from_slice(&offset.to_le_bytes());
            }
            writer.write_all(&bytes)?;
            written += 1;
        }
    }
    let ring_bytes = match &quantized {
        Some((entries, images)) => frame_pixels_from_image(&images[0], entries)?,
        None => frame_pixels(sprite, 0)?,
    };
    writer.write_all(&ring_bytes)?;
    let end = writer.stream_position()?;
    header[..4].copy_from_slice(&((end - origin) as u32).to_le_bytes());
    writer.seek(SeekFrom::Start(origin))?;
    writer.write_all(&header)?;
    writer.seek(SeekFrom::Start(end))?;
    Ok(())
}

fn frame_pixels(sprite: &Sprite, frame: u16) -> Result<Vec<u8>> {
    let image = sprite.render_indexed(frame, None, false)?;
    let palette = sprite.palette(frame);
    frame_pixels_from_image(&image, palette)
}

fn frame_pixels_from_image(image: &Image, palette: &[PaletteEntry]) -> Result<Vec<u8>> {
    if palette.len() > 256 {
        return Err(Error::Unsupported(
            "FLI/FLC supports at most 256 palette entries".into(),
        ));
    }
    let mut bytes = vec![0; 16];
    bytes[4..6].copy_from_slice(&FRAME.to_le_bytes());
    bytes[6..8].copy_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&778_u32.to_le_bytes());
    bytes.extend_from_slice(&4_u16.to_le_bytes());
    bytes.extend_from_slice(&[1, 0, 0, 0]);
    for index in 0..256 {
        let color = palette
            .get(index)
            .map_or([0, 0, 0, 255], |entry| entry.color);
        bytes.extend_from_slice(&color[..3]);
    }
    let start = bytes.len();
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&15_u16.to_le_bytes());
    for row in image.to_bytes().chunks_exact(usize::from(image.width())) {
        bytes.push(row.len().div_ceil(127).min(255) as u8);
        for packet in row.chunks(127) {
            bytes.push((-(packet.len() as i8)) as u8);
            bytes.extend_from_slice(packet);
        }
    }
    let size = (bytes.len() - start) as u32;
    bytes[start..start + 4].copy_from_slice(&size.to_le_bytes());
    let size = bytes.len() as u32;
    bytes[..4].copy_from_slice(&size.to_le_bytes());
    Ok(bytes)
}

fn gcd(mut a: u16, mut b: u16) -> u16 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(size).ok_or(INVALID)?;
        self.0 = rest;
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }
    fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}
