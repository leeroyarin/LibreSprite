// SPDX-License-Identifier: GPL-2.0-only

//! Selection mask files, ported from LibreSprite's `src/app/util/msk_file.cpp`
//! and the one-bit part of `src/app/util/pic_file.cpp`.
//!
//! LibreSprite saves masks as Animator Pro PIC files with a one-bit bitmap
//! block. It also loads the older Animator MSK format: 8000 bytes holding a
//! 320 by 200 bitmap.

use crate::{Error, Result};
use pixelee_core::Mask;

const PIC_MAGIC: u16 = 0x9500;
const HEADER: usize = 64;
const BITMAP_BLOCK: u16 = 2;
const ANIMATOR_SIZE: usize = 8000;

fn word(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Spans of set bits in a bitmap of `width` by `height` pixels, most
/// significant bit first, at `(x, y)`.
fn bitmap_spans(data: &[u8], x: i32, y: i32, width: usize, height: usize) -> Vec<(i32, i32, i32)> {
    let stride = width.div_ceil(8);
    let mut spans = Vec::new();
    for v in 0..height {
        let row = &data[v * stride..][..stride];
        for u in 0..width {
            if row[u / 8] & (0x80 >> (u % 8)) != 0 {
                let (px, py) = (x + u as i32, y + v as i32);
                spans.push((px, py, px));
            }
        }
    }
    spans
}

/// Reads a mask file. Only one-bit PIC files hold masks; eight-bit ones do
/// not, as in LibreSprite.
pub fn decode_msk(bytes: &[u8]) -> Result<Mask> {
    let invalid = || Error::Invalid("not a mask file");
    let size = long(bytes, 0).ok_or_else(invalid)?;
    if size as usize == bytes.len() && word(bytes, 4) == Some(PIC_MAGIC) {
        return decode_pic(bytes);
    }
    if bytes.len() == ANIMATOR_SIZE {
        return Ok(Mask::from_spans(&bitmap_spans(bytes, 0, 0, 320, 200)));
    }
    Err(invalid())
}

fn decode_pic(bytes: &[u8]) -> Result<Mask> {
    let invalid = || Error::Invalid("damaged mask file");
    let width = usize::from(word(bytes, 6).ok_or_else(invalid)?);
    let height = usize::from(word(bytes, 8).ok_or_else(invalid)?);
    // LibreSprite reads the offsets as unsigned words.
    let x = i32::from(word(bytes, 10).ok_or_else(invalid)?);
    let y = i32::from(word(bytes, 12).ok_or_else(invalid)?);
    let bpp = *bytes.get(18).ok_or_else(invalid)?;
    if !(1..=9999).contains(&width) || !(1..=9999).contains(&height) {
        return Err(invalid());
    }
    if bpp != 1 {
        return Err(Error::Unsupported(
            "eight-bit PIC files hold images, not masks".into(),
        ));
    }
    let mut spans = Vec::new();
    let mut at = HEADER;
    while at < bytes.len() {
        let block = long(bytes, at).ok_or_else(invalid)? as usize;
        let kind = word(bytes, at + 4).ok_or_else(invalid)?;
        if block < 6 || at + block > bytes.len() {
            return Err(invalid());
        }
        if kind == BITMAP_BLOCK {
            let data = &bytes[at + 6..at + block];
            if data.len() < width.div_ceil(8) * height {
                return Err(invalid());
            }
            spans = bitmap_spans(data, x, y, width, height);
        }
        at += block;
    }
    Ok(Mask::from_spans(&spans))
}

/// Writes a mask as a one-bit PIC file, as LibreSprite's save mask command
/// does. An empty mask cannot be saved.
pub fn encode_msk(mask: &Mask) -> Result<Vec<u8>> {
    let Some(bounds) = mask.bounds() else {
        return Err(Error::Invalid("there is no selection to save"));
    };
    let (width, height) = (usize::from(bounds.w), usize::from(bounds.h));
    let stride = width.div_ceil(8);
    let block = 4 + 2 + stride * height;
    let size = HEADER + block;
    let mut bytes = Vec::with_capacity(size);
    let size_field =
        u32::try_from(size).map_err(|_| Error::Invalid("mask is too large to save"))?;
    bytes.extend(size_field.to_le_bytes());
    bytes.extend(PIC_MAGIC.to_le_bytes());
    bytes.extend(bounds.w.to_le_bytes());
    bytes.extend(bounds.h.to_le_bytes());
    // Offsets are written as 16-bit words, like LibreSprite's fputw.
    bytes.extend((bounds.x as u16).to_le_bytes());
    bytes.extend((bounds.y as u16).to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    bytes.push(1);
    bytes.resize(HEADER, 0);
    bytes.extend((block as u32).to_le_bytes());
    bytes.extend(BITMAP_BLOCK.to_le_bytes());
    for v in 0..height {
        let mut row = vec![0u8; stride];
        for (u, byte) in (0..width).map(|u| (u, u / 8)) {
            if mask.contains(bounds.x + u as i32, bounds.y + v as i32) {
                row[byte] |= 0x80 >> (u % 8);
            }
        }
        bytes.extend(row);
    }
    Ok(bytes)
}
