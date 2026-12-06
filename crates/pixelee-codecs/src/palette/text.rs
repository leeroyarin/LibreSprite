// SPDX-License-Identifier: GPL-2.0-only

use std::fmt::Write;

use pixelee_core::PaletteEntry;

use super::{
    MAX_COLORS, MAX_PALETTE_BYTES, check_count, push, require_opaque, require_unnamed, rgb,
};
use crate::{Error, Result};

fn lines(bytes: &[u8]) -> Result<impl Iterator<Item = &str>> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| Error::Invalid("palette text is not UTF-8"))?;
    Ok(text.trim_start_matches('\u{feff}').lines().map(str::trim))
}

fn parse_rgb(mut line: &str) -> Result<(PaletteEntry, &str)> {
    let mut channels = [0; 3];
    for channel in &mut channels {
        let end = line.find(char::is_whitespace).unwrap_or(line.len());
        *channel = line[..end]
            .parse()
            .map_err(|_| Error::Invalid("invalid RGB palette entry"))?;
        line = line[end..].trim_start();
    }
    Ok((rgb(channels), line))
}

pub(super) fn read_gpl(bytes: &[u8]) -> Result<Vec<PaletteEntry>> {
    let mut lines = lines(bytes)?;
    if lines.next() != Some("GIMP Palette") {
        return Err(Error::Invalid("invalid GPL palette header"));
    }
    let mut entries = Vec::new();
    for line in lines.filter(|line| !line.is_empty() && !line.starts_with('#')) {
        if line.starts_with("Name:") || line.starts_with("Columns:") {
            continue;
        }
        if let Some(channels) = line.strip_prefix("Channels:") {
            if channels.trim() != "RGB" {
                return Err(Error::Unsupported(
                    "GPL palette channels must be RGB".into(),
                ));
            }
            continue;
        }
        let (mut entry, name) = parse_rgb(line)?;
        if !name.is_empty() {
            entry.name = Some(name.into());
        }
        push(&mut entries, entry)?;
    }
    Ok(entries)
}

pub(super) fn write_gpl(entries: &[PaletteEntry]) -> Result<Vec<u8>> {
    let mut output = String::from("GIMP Palette\n#\n");
    for entry in entries {
        if output.len() > MAX_PALETTE_BYTES - 16 {
            return Err(Error::Invalid("palette file is too large"));
        }
        require_opaque(entry)?;
        let [r, g, b, _] = entry.color;
        write!(output, "{r:3} {g:3} {b:3}").unwrap();
        if let Some(name) = &entry.name {
            if name.is_empty() || name.trim() != name || name.contains(['\r', '\n']) {
                return Err(Error::Invalid("invalid GPL color name"));
            }
            if name.len() > MAX_PALETTE_BYTES - output.len() {
                return Err(Error::Invalid("palette file is too large"));
            }
            write!(output, "\t{name}").unwrap();
        }
        output.push('\n');
    }
    Ok(output.into_bytes())
}

pub(super) fn read_pal(bytes: &[u8]) -> Result<Vec<PaletteEntry>> {
    let mut lines = lines(bytes)?;
    if lines.next() != Some("JASC-PAL") || lines.next() != Some("0100") {
        return Err(Error::Invalid("invalid JASC PAL header"));
    }
    let expected = lines
        .next()
        .and_then(|line| line.parse().ok())
        .ok_or(Error::Invalid("missing JASC PAL color count"))?;
    check_count(expected, MAX_COLORS)?;
    let mut entries = Vec::new();
    for line in lines.filter(|line| !line.is_empty()) {
        let (entry, tail) = parse_rgb(line)?;
        if !tail.is_empty() {
            return Err(Error::Invalid("unexpected data after JASC PAL color"));
        }
        push(&mut entries, entry)?;
    }
    if entries.len() != expected {
        return Err(Error::Invalid(
            "JASC PAL color count does not match its entries",
        ));
    }
    Ok(entries)
}

pub(super) fn write_pal(entries: &[PaletteEntry]) -> Result<Vec<u8>> {
    let mut output = format!("JASC-PAL\n0100\n{}\n", entries.len());
    for entry in entries {
        require_opaque(entry)?;
        require_unnamed(entry)?;
        let [r, g, b, _] = entry.color;
        writeln!(output, "{r} {g} {b}").unwrap();
    }
    Ok(output.into_bytes())
}

pub(super) fn read_hex(bytes: &[u8]) -> Result<Vec<PaletteEntry>> {
    let mut entries = Vec::new();
    for line in lines(bytes)?.filter(|line| !line.is_empty()) {
        let value = line.strip_prefix('#').unwrap_or(line);
        if value.len() != 6 || !value.bytes().all(|ch| ch.is_ascii_hexdigit()) {
            return Err(Error::Invalid("invalid HEX palette entry"));
        }
        let parse = |range| u8::from_str_radix(&value[range], 16).expect("hex digits");
        push(&mut entries, rgb([parse(0..2), parse(2..4), parse(4..6)]))?;
    }
    Ok(entries)
}

pub(super) fn write_hex(entries: &[PaletteEntry]) -> Result<Vec<u8>> {
    let mut output = String::new();
    for entry in entries {
        require_opaque(entry)?;
        require_unnamed(entry)?;
        let [r, g, b, _] = entry.color;
        writeln!(output, "{r:02x}{g:02x}{b:02x}").unwrap();
    }
    Ok(output.into_bytes())
}
