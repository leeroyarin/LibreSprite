// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::PaletteEntry;

use super::{RGB_TABLE_COLORS, check_count, require_opaque, require_unnamed, rgb};
use crate::{Error, Result};

const TABLE_BYTES: usize = RGB_TABLE_COLORS * 3;
const COL_HEADER: usize = 8;
const COL_MAGIC: u16 = 0xB123;
const NO_TRANSPARENCY: u16 = u16::MAX;

pub(super) fn read_act(bytes: &[u8]) -> Result<Vec<PaletteEntry>> {
    let (count, transparent) = match bytes.len() {
        TABLE_BYTES => (RGB_TABLE_COLORS, NO_TRANSPARENCY),
        size if size == TABLE_BYTES + 4 => {
            let count = u16::from_be_bytes([bytes[768], bytes[769]]);
            let transparent = u16::from_be_bytes([bytes[770], bytes[771]]);
            let count = if count == 0 {
                RGB_TABLE_COLORS
            } else {
                usize::from(count)
            };
            (count, transparent)
        }
        _ => return Err(Error::Invalid("invalid ACT palette size")),
    };
    check_count(count, RGB_TABLE_COLORS)?;
    if transparent != NO_TRANSPARENCY && usize::from(transparent) >= count {
        return Err(Error::Invalid(
            "ACT transparent color is outside the palette",
        ));
    }
    Ok(bytes[..count * 3]
        .chunks_exact(3)
        .enumerate()
        .map(|(index, bytes)| {
            let mut entry = rgb([bytes[0], bytes[1], bytes[2]]);
            if index == usize::from(transparent) {
                entry.color[3] = 0;
            }
            entry
        })
        .collect())
}

pub(super) fn write_act(entries: &[PaletteEntry]) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(TABLE_BYTES + 4);
    let mut transparent = NO_TRANSPARENCY;
    for (index, entry) in entries.iter().enumerate() {
        require_unnamed(entry)?;
        match entry.color[3] {
            255 => {}
            0 if transparent == NO_TRANSPARENCY => transparent = index as u16,
            _ => {
                return Err(Error::Unsupported(
                    "ACT supports one transparent color and otherwise opaque colors".into(),
                ));
            }
        }
        bytes.extend_from_slice(&entry.color[..3]);
    }
    bytes.resize(TABLE_BYTES, 0);
    if entries.len() != RGB_TABLE_COLORS || transparent != NO_TRANSPARENCY {
        bytes.extend_from_slice(&(entries.len() as u16).to_be_bytes());
        bytes.extend_from_slice(&transparent.to_be_bytes());
    }
    Ok(bytes)
}

pub(super) fn read_col(bytes: &[u8]) -> Result<Vec<PaletteEntry>> {
    if bytes.len() == TABLE_BYTES {
        let expand = |value: u8| {
            let value = value.min(63);
            (value << 2) | (value >> 4)
        };
        return Ok(bytes
            .chunks_exact(3)
            .map(|color| rgb([expand(color[0]), expand(color[1]), expand(color[2])]))
            .collect());
    }
    let Some((header, data)) = bytes.split_at_checked(COL_HEADER) else {
        return Err(Error::Invalid("truncated COL palette"));
    };
    let magic = u16::from_le_bytes([header[4], header[5]]);
    let version = u16::from_le_bytes([header[6], header[7]]);
    if magic != COL_MAGIC || version != 0 || !data.len().is_multiple_of(3) {
        return Err(Error::Invalid("invalid Animator Pro COL palette"));
    }
    check_count(data.len() / 3, RGB_TABLE_COLORS)?;
    Ok(data
        .chunks_exact(3)
        .map(|color| rgb([color[0], color[1], color[2]]))
        .collect())
}

pub(super) fn write_col(entries: &[PaletteEntry]) -> Result<Vec<u8>> {
    let size = COL_HEADER + TABLE_BYTES;
    let mut bytes = Vec::with_capacity(size);
    bytes.extend_from_slice(&(size as u32).to_le_bytes());
    bytes.extend_from_slice(&COL_MAGIC.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    for entry in entries {
        require_opaque(entry)?;
        require_unnamed(entry)?;
        bytes.extend_from_slice(&entry.color[..3]);
    }
    bytes.resize(size, 0);
    Ok(bytes)
}
