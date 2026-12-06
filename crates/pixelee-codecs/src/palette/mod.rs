// SPDX-License-Identifier: GPL-2.0-only

//! Standalone palette formats and palette imports from the sprite registry.

mod binary;
mod text;

use std::{collections::HashSet, io::Write, path::Path};

use pixelee_core::{PaletteEntry, Rgba};

use crate::{Error, Project, Result, atomic_write, extension, read_file};

const MAX_COLORS: usize = 65_536;
const MAX_PALETTE_BYTES: usize = 16 * 1024 * 1024;
const RGB_TABLE_COLORS: usize = 256;

type Read = fn(&[u8]) -> Result<Vec<PaletteEntry>>;
type WritePalette = fn(&[PaletteEntry]) -> Result<Vec<u8>>;

pub struct PaletteFormat {
    extension: &'static str,
    name: &'static str,
    max_colors: usize,
    read: Read,
    write: WritePalette,
}

static FORMATS: [PaletteFormat; 5] = [
    PaletteFormat {
        extension: "gpl",
        name: "GIMP Palette",
        max_colors: MAX_COLORS,
        read: text::read_gpl,
        write: text::write_gpl,
    },
    PaletteFormat {
        extension: "pal",
        name: "JASC Palette",
        max_colors: MAX_COLORS,
        read: text::read_pal,
        write: text::write_pal,
    },
    PaletteFormat {
        extension: "act",
        name: "Adobe Color Table",
        max_colors: RGB_TABLE_COLORS,
        read: binary::read_act,
        write: binary::write_act,
    },
    PaletteFormat {
        extension: "col",
        name: "Animator Palette",
        max_colors: RGB_TABLE_COLORS,
        read: binary::read_col,
        write: binary::write_col,
    },
    PaletteFormat {
        extension: "hex",
        name: "HEX Palette",
        max_colors: MAX_COLORS,
        read: text::read_hex,
        write: text::write_hex,
    },
];

impl PaletteFormat {
    pub fn extension(&self) -> &'static str {
        self.extension
    }
    pub fn name(&self) -> &'static str {
        self.name
    }
    pub fn max_colors(&self) -> usize {
        self.max_colors
    }

    pub fn read(&self, bytes: &[u8]) -> Result<Vec<PaletteEntry>> {
        if bytes.len() > MAX_PALETTE_BYTES {
            return Err(Error::Invalid("palette file is too large"));
        }
        let entries = (self.read)(bytes)?;
        check_count(entries.len(), self.max_colors)?;
        Ok(entries)
    }

    pub fn write(&self, entries: &[PaletteEntry]) -> Result<Vec<u8>> {
        check_count(entries.len(), self.max_colors)?;
        let bytes = (self.write)(entries)?;
        if bytes.len() > MAX_PALETTE_BYTES {
            return Err(Error::Invalid("palette file is too large"));
        }
        Ok(bytes)
    }
}

pub fn formats() -> &'static [PaletteFormat] {
    &FORMATS
}

pub fn format_by_extension(extension: &str) -> Option<&'static PaletteFormat> {
    let extension = extension.strip_prefix('.').unwrap_or(extension);
    formats()
        .iter()
        .find(|format| format.extension.eq_ignore_ascii_case(extension))
}

/// Reads a palette file, or imports the first-frame palette from a registered image.
pub fn open(path: &Path) -> Result<Vec<PaletteEntry>> {
    let ext = extension(path);
    if let Some(format) = format_by_extension(&ext) {
        format.read(&read_file(path, MAX_PALETTE_BYTES)?)
    } else {
        from_project(Project::open(path)?)
    }
}

pub fn from_bytes(
    extension: &str,
    bytes: Vec<u8>,
    sidecar: Option<&[u8]>,
) -> Result<Vec<PaletteEntry>> {
    if let Some(format) = format_by_extension(extension) {
        if sidecar.is_some() {
            return Err(Error::Invalid("standalone palette files have no sidecar"));
        }
        format.read(&bytes)
    } else {
        from_project(Project::from_bytes_with_sidecar(extension, bytes, sidecar)?)
    }
}

pub fn to_bytes(extension: &str, entries: &[PaletteEntry]) -> Result<Vec<u8>> {
    format_by_extension(extension)
        .ok_or_else(|| Error::Unsupported(format!("unsupported palette format: {extension}")))?
        .write(entries)
}

pub fn save(path: &Path, entries: &[PaletteEntry]) -> Result<()> {
    let bytes = to_bytes(&extension(path), entries)?;
    atomic_write(path, |file| Ok(file.write_all(&bytes)?))
}

fn from_project(project: Project) -> Result<Vec<PaletteEntry>> {
    if !project.source_palette.is_empty() {
        return Ok(project.source_palette);
    }
    let palette = project.sprite.palette(0);
    if !palette.is_empty() {
        check_count(palette.len(), MAX_COLORS)?;
        return Ok(palette.to_vec());
    }

    let image = project.sprite.render(0, None, false)?;
    let mut colors = HashSet::new();
    let mut palette = Vec::new();
    for y in 0..image.height() {
        for x in 0..image.width() {
            let color: Rgba = image
                .pixel(x, y)
                .expect("in bounds")
                .try_into()
                .expect("RGBA render");
            if colors.insert(color) {
                push(&mut palette, PaletteEntry { color, name: None })?;
            }
        }
    }
    check_count(palette.len(), MAX_COLORS)?;
    Ok(palette)
}

fn check_count(count: usize, limit: usize) -> Result<()> {
    if count == 0 || count > limit {
        return Err(Error::Invalid("invalid number of palette colors"));
    }
    Ok(())
}

fn push(entries: &mut Vec<PaletteEntry>, entry: PaletteEntry) -> Result<()> {
    if entries.len() == MAX_COLORS {
        return Err(Error::Invalid("too many palette colors"));
    }
    entries.push(entry);
    Ok(())
}

fn rgb([red, green, blue]: [u8; 3]) -> PaletteEntry {
    PaletteEntry {
        color: [red, green, blue, 255],
        name: None,
    }
}

fn require_unnamed(entry: &PaletteEntry) -> Result<()> {
    if entry.name.is_some() {
        return Err(Error::Unsupported(
            "this palette format cannot store color names; use GPL".into(),
        ));
    }
    Ok(())
}

fn require_opaque(entry: &PaletteEntry) -> Result<()> {
    if entry.color[3] != 255 {
        return Err(Error::Unsupported(
            "this palette format cannot store alpha".into(),
        ));
    }
    Ok(())
}
