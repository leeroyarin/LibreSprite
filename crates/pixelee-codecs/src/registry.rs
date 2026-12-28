// SPDX-License-Identifier: GPL-2.0-only

use crate::options::ExportOptions;
use crate::{Error, Project, Result, ase, pixly, png_codec, raster, svg};
use pixelee_core::{Depth, Sprite};
use std::io::Cursor;
use std::ops::{BitOr, BitOrAssign};
use std::path::Path;

/// Stable identifier for every built-in file format in the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormatId {
    Ase,
    Png,
    Gif,
    Webp,
    Bmp,
    Ico,
    Jpeg,
    Qoi,
    Tga,
    Pcx,
    Flic,
    Pixly,
    Svg,
}

/// Capabilities advertised by a registered file format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities(u32);

impl Capabilities {
    pub const READ: Self = Self(1 << 0);
    pub const WRITE: Self = Self(1 << 1);
    pub const RGBA: Self = Self(1 << 2);
    pub const GRAYSCALE: Self = Self(1 << 3);
    pub const INDEXED: Self = Self(1 << 4);
    pub const ALPHA: Self = Self(1 << 5);
    pub const LAYERS: Self = Self(1 << 6);
    pub const FRAMES: Self = Self(1 << 7);
    pub const ANIMATED_READ: Self = Self(1 << 8);
    pub const PALETTES: Self = Self(1 << 9);
    pub const TAGS: Self = Self(1 << 10);
    pub const SEQUENCES: Self = Self(1 << 11);
    pub const SIDECAR: Self = Self(1 << 12);
    pub const FRAME_EXPORT: Self = Self(1 << 13);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn from_bits_retain(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn can_read(self) -> bool {
        self.contains(Self::READ)
    }

    pub const fn can_write(self) -> bool {
        self.contains(Self::WRITE)
    }

    pub const fn supports_depth(self, depth: Depth) -> bool {
        match depth {
            Depth::Rgba => self.contains(Self::RGBA),
            Depth::Grayscale => self.contains(Self::GRAYSCALE),
            Depth::Indexed => self.contains(Self::INDEXED),
        }
    }
}

impl BitOr for Capabilities {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for Capabilities {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Byte payload produced by encoding a sprite or project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedFile {
    pub primary: Vec<u8>,
    pub sidecar: Option<(&'static str, Vec<u8>)>,
}

type ReadFn = fn(Vec<u8>, Option<&[u8]>) -> Result<Project>;
type WriteFn = fn(Option<&Project>, &Sprite) -> Result<EncodedFile>;
type WriteFrameFn = fn(&Sprite, u16) -> Result<Vec<u8>>;

/// Registered file format descriptor with extensions, capabilities, and byte codecs.
#[derive(Clone, Copy)]
pub struct Format {
    id: FormatId,
    name: &'static str,
    extensions: &'static [&'static str],
    sidecar_extension: Option<&'static str>,
    capabilities: Capabilities,
    max_read_bytes: usize,
    read: ReadFn,
    write: WriteFn,
    write_frame: Option<WriteFrameFn>,
}

impl Format {
    pub const fn id(&self) -> FormatId {
        self.id
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn extensions(&self) -> &'static [&'static str] {
        self.extensions
    }

    pub const fn primary_extension(&self) -> &'static str {
        self.extensions[0]
    }

    pub const fn sidecar_extension(&self) -> Option<&'static str> {
        self.sidecar_extension
    }

    pub const fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    pub const fn max_read_bytes(&self) -> usize {
        self.max_read_bytes
    }

    pub fn supports_extension(&self, extension: &str) -> bool {
        let normalized = normalize_extension(extension);
        self.extensions.contains(&normalized.as_str())
    }

    pub fn read(&self, bytes: Vec<u8>, sidecar: Option<&[u8]>) -> Result<Project> {
        if !self.capabilities.can_read() {
            return Err(Error::Unsupported(format!(
                "{} does not support reading",
                self.name
            )));
        }
        if bytes.len() > self.max_read_bytes
            || sidecar.is_some_and(|data| data.len() > crate::MAX_FILE_BYTES)
        {
            return Err(Error::Invalid("input file is too large"));
        }
        if self.sidecar_extension.is_none() && sidecar.is_some() {
            return Err(Error::Invalid("format does not take a sidecar payload"));
        }
        (self.read)(bytes, sidecar)
    }

    pub fn write(&self, project: Option<&Project>, sprite: &Sprite) -> Result<EncodedFile> {
        if !self.capabilities.can_write() {
            return Err(Error::Unsupported(format!(
                "{} does not support writing",
                self.name
            )));
        }
        (self.write)(project, sprite)
    }

    pub fn write_with_options(
        &self,
        project: Option<&Project>,
        sprite: &Sprite,
        options: &ExportOptions,
    ) -> Result<EncodedFile> {
        if matches!(options, ExportOptions::None) {
            return self.write(project, sprite);
        }
        if !self.capabilities.can_write() {
            return Err(Error::Unsupported(format!(
                "{} does not support writing",
                self.name
            )));
        }
        match self.id {
            FormatId::Ase => {
                let ase_options = match options {
                    ExportOptions::None => None,
                    ExportOptions::Ase(opts) => Some(opts),
                    _ => {
                        return Err(Error::Invalid(
                            "format does not accept these export options",
                        ));
                    }
                };
                let mut buffer = Cursor::new(Vec::new());
                if let Some(project) = project {
                    project.write_ase_with_options(sprite, ase_options, &mut buffer)?;
                } else if let Some(opts) = ase_options {
                    ase::encode_with_options(sprite, opts, &mut buffer)?;
                } else {
                    ase::encode(sprite, &mut buffer)?;
                }
                Ok(EncodedFile {
                    primary: buffer.into_inner(),
                    sidecar: None,
                })
            }
            FormatId::Gif | FormatId::Webp | FormatId::Jpeg | FormatId::Ico => {
                let mut buffer = Cursor::new(Vec::new());
                raster::encode_sprite_with_options(self.id, sprite, options, &mut buffer)?;
                Ok(EncodedFile {
                    primary: buffer.into_inner(),
                    sidecar: None,
                })
            }
            _ => Err(Error::Invalid("format does not accept export options")),
        }
    }

    pub fn write_sprite(&self, sprite: &Sprite) -> Result<EncodedFile> {
        self.write(None, sprite)
    }

    pub fn write_sprite_with_options(
        &self,
        sprite: &Sprite,
        options: &ExportOptions,
    ) -> Result<EncodedFile> {
        self.write_with_options(None, sprite, options)
    }

    pub fn write_frame(&self, sprite: &Sprite, frame: u16) -> Result<Vec<u8>> {
        let Some(write_frame) = self.write_frame else {
            return Err(Error::Unsupported(format!(
                "{} does not support single-frame export",
                self.name
            )));
        };
        if !self.capabilities.can_write() {
            return Err(Error::Unsupported(format!(
                "{} does not support writing",
                self.name
            )));
        }
        write_frame(sprite, frame)
    }

    pub fn write_frame_with_options(
        &self,
        sprite: &Sprite,
        frame: u16,
        options: &ExportOptions,
    ) -> Result<Vec<u8>> {
        if matches!(options, ExportOptions::None) {
            return self.write_frame(sprite, frame);
        }
        if self.write_frame.is_none() {
            return Err(Error::Unsupported(format!(
                "{} does not support single-frame export",
                self.name
            )));
        }
        if !self.capabilities.can_write() {
            return Err(Error::Unsupported(format!(
                "{} does not support writing",
                self.name
            )));
        }
        let mut buffer = Cursor::new(Vec::new());
        raster::encode_frame_with_options(self.id, sprite, frame, options, &mut buffer)?;
        Ok(buffer.into_inner())
    }
}

const ALL_DEPTHS: Capabilities = Capabilities::RGBA
    .union(Capabilities::GRAYSCALE)
    .union(Capabilities::INDEXED);

const STILL_ALPHA_RASTER: Capabilities = Capabilities::READ
    .union(Capabilities::WRITE)
    .union(ALL_DEPTHS)
    .union(Capabilities::ALPHA)
    .union(Capabilities::SEQUENCES)
    .union(Capabilities::FRAME_EXPORT);

static FORMATS: [Format; 13] = [
    Format {
        id: FormatId::Ase,
        name: "ASE sprite",
        extensions: &["ase", "aseprite"],
        sidecar_extension: None,
        capabilities: Capabilities::READ
            .union(Capabilities::WRITE)
            .union(ALL_DEPTHS)
            .union(Capabilities::ALPHA)
            .union(Capabilities::LAYERS)
            .union(Capabilities::FRAMES)
            .union(Capabilities::ANIMATED_READ)
            .union(Capabilities::PALETTES)
            .union(Capabilities::TAGS),
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: read_ase,
        write: write_ase,
        write_frame: None,
    },
    Format {
        id: FormatId::Png,
        name: "PNG",
        extensions: &["png"],
        sidecar_extension: None,
        capabilities: STILL_ALPHA_RASTER.union(Capabilities::PALETTES),
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| {
            let mut source_palette = Vec::new();
            let sprite = png_codec::decode_with_source_palette(&bytes, Some(&mut source_palette))?;
            Ok(Project {
                source_palette,
                ..Project::new(sprite)
            })
        },
        write: |_, sprite| encode_single_file_raster(FormatId::Png, sprite, 0),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Png, sprite, frame)),
    },
    Format {
        id: FormatId::Gif,
        name: "GIF",
        extensions: &["gif"],
        sidecar_extension: None,
        capabilities: Capabilities::READ
            .union(Capabilities::WRITE)
            .union(ALL_DEPTHS)
            .union(Capabilities::ALPHA)
            .union(Capabilities::FRAMES)
            .union(Capabilities::ANIMATED_READ)
            .union(Capabilities::PALETTES),
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Gif, &bytes).map(Project::new),
        write: |_, sprite| encode_sprite_raster(FormatId::Gif, sprite),
        write_frame: None,
    },
    Format {
        id: FormatId::Webp,
        name: "WebP",
        extensions: &["webp"],
        sidecar_extension: None,
        capabilities: Capabilities::READ
            .union(Capabilities::WRITE)
            .union(ALL_DEPTHS)
            .union(Capabilities::ALPHA)
            .union(Capabilities::FRAMES)
            .union(Capabilities::ANIMATED_READ)
            .union(Capabilities::FRAME_EXPORT),
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Webp, &bytes).map(Project::new),
        write: |_, sprite| encode_sprite_raster(FormatId::Webp, sprite),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Webp, sprite, frame)),
    },
    Format {
        id: FormatId::Bmp,
        name: "BMP",
        extensions: &["bmp"],
        sidecar_extension: None,
        capabilities: STILL_ALPHA_RASTER,
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Bmp, &bytes).map(Project::new),
        write: |_, sprite| encode_single_file_raster(FormatId::Bmp, sprite, 0),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Bmp, sprite, frame)),
    },
    Format {
        id: FormatId::Jpeg,
        name: "JPEG",
        extensions: &["jpeg", "jpg"],
        sidecar_extension: None,
        capabilities: Capabilities::READ
            .union(Capabilities::WRITE)
            .union(ALL_DEPTHS)
            .union(Capabilities::SEQUENCES)
            .union(Capabilities::FRAME_EXPORT),
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Jpeg, &bytes).map(Project::new),
        write: |_, sprite| encode_single_file_raster(FormatId::Jpeg, sprite, 0),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Jpeg, sprite, frame)),
    },
    Format {
        id: FormatId::Ico,
        name: "ICO",
        extensions: &["ico"],
        sidecar_extension: None,
        capabilities: STILL_ALPHA_RASTER,
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Ico, &bytes).map(Project::new),
        write: |_, sprite| encode_single_file_raster(FormatId::Ico, sprite, 0),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Ico, sprite, frame)),
    },
    Format {
        id: FormatId::Pcx,
        name: "PCX",
        extensions: &["pcx"],
        sidecar_extension: None,
        capabilities: Capabilities::READ
            .union(Capabilities::WRITE)
            .union(ALL_DEPTHS)
            .union(Capabilities::PALETTES)
            .union(Capabilities::SEQUENCES)
            .union(Capabilities::FRAME_EXPORT),
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Pcx, &bytes).map(Project::new),
        write: |_, sprite| encode_single_file_raster(FormatId::Pcx, sprite, 0),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Pcx, sprite, frame)),
    },
    Format {
        id: FormatId::Qoi,
        name: "QOI",
        extensions: &["qoi"],
        sidecar_extension: None,
        capabilities: STILL_ALPHA_RASTER,
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Qoi, &bytes).map(Project::new),
        write: |_, sprite| encode_single_file_raster(FormatId::Qoi, sprite, 0),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Qoi, sprite, frame)),
    },
    Format {
        id: FormatId::Tga,
        name: "TGA",
        extensions: &["tga"],
        sidecar_extension: None,
        capabilities: STILL_ALPHA_RASTER,
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Tga, &bytes).map(Project::new),
        write: |_, sprite| encode_single_file_raster(FormatId::Tga, sprite, 0),
        write_frame: Some(|sprite, frame| encode_raster_bytes(FormatId::Tga, sprite, frame)),
    },
    Format {
        id: FormatId::Flic,
        name: "FLI/FLC",
        extensions: &["fli", "flc"],
        sidecar_extension: None,
        capabilities: Capabilities::READ
            .union(Capabilities::WRITE)
            .union(ALL_DEPTHS)
            .union(Capabilities::FRAMES)
            .union(Capabilities::ANIMATED_READ)
            .union(Capabilities::PALETTES),
        max_read_bytes: crate::MAX_FILE_BYTES,
        read: |bytes, _| raster::decode(FormatId::Flic, &bytes).map(Project::new),
        write: |_, sprite| encode_sprite_raster(FormatId::Flic, sprite),
        write_frame: None,
    },
    Format {
        id: FormatId::Pixly,
        name: "Pixly animation",
        extensions: &["anim"],
        sidecar_extension: Some("png"),
        capabilities: Capabilities::READ
            .union(Capabilities::WRITE)
            .union(Capabilities::RGBA)
            .union(Capabilities::ALPHA)
            .union(Capabilities::LAYERS)
            .union(Capabilities::FRAMES)
            .union(Capabilities::ANIMATED_READ)
            .union(Capabilities::SIDECAR),
        max_read_bytes: pixly::MAX_METADATA_BYTES,
        read: read_pixly,
        write: write_pixly,
        write_frame: None,
    },
    Format {
        id: FormatId::Svg,
        name: "SVG",
        extensions: &["svg"],
        sidecar_extension: None,
        capabilities: Capabilities::WRITE
            .union(ALL_DEPTHS)
            .union(Capabilities::ALPHA)
            .union(Capabilities::SEQUENCES)
            .union(Capabilities::FRAME_EXPORT),
        max_read_bytes: 0,
        read: |_, _| Err(Error::Unsupported("SVG does not support reading".into())),
        write: |_, sprite| {
            Ok(EncodedFile {
                primary: svg::encode_frame(sprite, 0)?,
                sidecar: None,
            })
        },
        write_frame: Some(svg::encode_frame),
    },
];

pub fn formats() -> &'static [Format] {
    &FORMATS
}

pub fn format_by_id(id: FormatId) -> &'static Format {
    FORMATS
        .iter()
        .find(|format| format.id == id)
        .expect("every FormatId is registered once")
}

pub fn format_by_extension(extension: &str) -> Option<&'static Format> {
    let normalized = normalize_extension(extension);
    if normalized.is_empty() {
        return None;
    }
    FORMATS
        .iter()
        .find(|format| format.extensions.contains(&normalized.as_str()))
}

pub fn format_for_path(path: &Path) -> Option<&'static Format> {
    format_by_extension(&crate::extension(path))
}

/// Resolves an open operation by extension first, then by supported content.
pub(crate) fn read_format(extension: &str, bytes: &[u8]) -> Option<&'static Format> {
    if let Some(format) = format_by_extension(extension) {
        return Some(format);
    }
    let unknown_extension = !normalize_extension(extension).is_empty();
    if let Some(id) = native_animation_id(bytes) {
        return unknown_extension.then(|| format_by_id(id));
    }
    let id = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => FormatId::Png,
        Ok(image::ImageFormat::Jpeg) => FormatId::Jpeg,
        Ok(image::ImageFormat::Gif) => FormatId::Gif,
        Ok(image::ImageFormat::WebP) => FormatId::Webp,
        Ok(image::ImageFormat::Bmp) => FormatId::Bmp,
        Ok(image::ImageFormat::Ico) => FormatId::Ico,
        Ok(image::ImageFormat::Qoi) => FormatId::Qoi,
        Err(_) if is_pcx(bytes) => FormatId::Pcx,
        Err(_) if unknown_extension && is_tga(bytes) => FormatId::Tga,
        _ => return None,
    };
    Some(format_by_id(id))
}

fn native_animation_id(bytes: &[u8]) -> Option<FormatId> {
    let header = bytes.get(..128)?;
    let size = u32::from_le_bytes(header[..4].try_into().ok()?) as usize;
    if word(header, 6) == 0 || size < 128 || size > bytes.len() {
        return None;
    }
    match word(header, 4) {
        0xa5e0 if size == bytes.len() && matches!(word(header, 12), 8 | 16 | 32) => {
            Some(FormatId::Ase)
        }
        0xaf11 | 0xaf12 if matches!(word(header, 12), 0 | 8) => Some(FormatId::Flic),
        _ => None,
    }
}

fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn is_pcx(bytes: &[u8]) -> bool {
    let Some(header) = bytes.get(..128) else {
        return false;
    };
    if !matches!(header[..4], [10, 0 | 2 | 3 | 4 | 5, 0 | 1, 8])
        || header[64] != 0
        || !matches!(header[65], 1 | 3)
    {
        return false;
    }
    let width = i32::from(word(header, 8)) - i32::from(word(header, 4)) + 1;
    let height = i32::from(word(header, 10)) - i32::from(word(header, 6)) + 1;
    let max = i32::from(pixelee_core::MAX_IMAGE_DIMENSION);
    (1..=max).contains(&width)
        && (1..=max).contains(&height)
        && (width..=max + 1).contains(&i32::from(word(header, 66)))
}

fn is_tga(bytes: &[u8]) -> bool {
    let Some((header, pixels)) = bytes.split_at_checked(18) else {
        return false;
    };
    if bytes.ends_with(b"TRUEVISION-XFILE.\0") {
        return true;
    }
    // TGA v1 has no signature. Require an exact unpaletted pixel stream.
    let channels = match (header[2], header[16]) {
        (2 | 10, 24 | 32) if header[1] == 0 => usize::from(header[16] / 8),
        (3 | 11, 8) if header[1] == 0 => 1,
        _ => return false,
    };
    let width = word(header, 12);
    let height = word(header, 14);
    let limit = 1..=pixelee_core::MAX_IMAGE_DIMENSION;
    if !limit.contains(&width) || !limit.contains(&height) || header[17] & 0xc0 != 0 {
        return false;
    }
    let Some(mut pixels) = pixels.get(usize::from(header[0])..) else {
        return false;
    };
    let mut count = usize::from(width) * usize::from(height);
    if count * channels > pixelee_core::MAX_IMAGE_BYTES {
        return false;
    }
    if matches!(header[2], 2 | 3) {
        return pixels.len() == count * channels;
    }
    while let Some((&packet, rest)) = pixels.split_first() {
        let length = usize::from(packet & 0x7f) + 1;
        let stored = if packet & 0x80 == 0 { length } else { 1 };
        let Some(next_count) = count.checked_sub(length) else {
            return false;
        };
        let Some(next_bytes) = rest.get(stored * channels..) else {
            return false;
        };
        count = next_count;
        pixels = next_bytes;
    }
    count == 0
}

pub fn read_extensions() -> Vec<&'static str> {
    collect_extensions(|capabilities| capabilities.can_read())
}

pub fn write_extensions() -> Vec<&'static str> {
    collect_extensions(|capabilities| capabilities.can_write())
}

pub fn frame_export_extensions() -> Vec<&'static str> {
    collect_extensions(|capabilities| capabilities.contains(Capabilities::FRAME_EXPORT))
}

fn collect_extensions(predicate: impl Fn(Capabilities) -> bool) -> Vec<&'static str> {
    let mut extensions = Vec::new();
    for format in &FORMATS {
        if predicate(format.capabilities) {
            for &extension in format.extensions {
                if !extensions.contains(&extension) {
                    extensions.push(extension);
                }
            }
        }
    }
    extensions
}

fn normalize_extension(extension: &str) -> String {
    extension.trim_start_matches('.').to_ascii_lowercase()
}

fn read_ase(bytes: Vec<u8>, sidecar: Option<&[u8]>) -> Result<Project> {
    if sidecar.is_some() {
        return Err(Error::Invalid("ASE format does not take a sidecar payload"));
    }
    ase::decode(bytes)
}

fn write_ase(project: Option<&Project>, sprite: &Sprite) -> Result<EncodedFile> {
    let mut buffer = Cursor::new(Vec::new());
    match project {
        Some(project) => project.write_ase(sprite, &mut buffer)?,
        None => ase::encode(sprite, &mut buffer)?,
    }
    Ok(EncodedFile {
        primary: buffer.into_inner(),
        sidecar: None,
    })
}

fn read_pixly(bytes: Vec<u8>, sidecar: Option<&[u8]>) -> Result<Project> {
    let sheet = sidecar.ok_or(Error::Invalid(
        "Pixly format requires companion PNG sheet bytes",
    ))?;
    pixly::decode(&bytes, sheet)
}

fn write_pixly(_: Option<&Project>, sprite: &Sprite) -> Result<EncodedFile> {
    let encoded = pixly::encode(sprite)?;
    Ok(EncodedFile {
        primary: encoded.metadata,
        sidecar: Some(("png", encoded.sheet)),
    })
}

fn encode_raster_bytes(id: FormatId, sprite: &Sprite, frame: u16) -> Result<Vec<u8>> {
    let mut buffer = Cursor::new(Vec::new());
    raster::encode_frame(id, sprite, frame, &mut buffer)?;
    Ok(buffer.into_inner())
}

fn encode_sprite_raster(id: FormatId, sprite: &Sprite) -> Result<EncodedFile> {
    let mut buffer = Cursor::new(Vec::new());
    raster::encode_sprite_with_options(id, sprite, &ExportOptions::None, &mut buffer)?;
    Ok(EncodedFile {
        primary: buffer.into_inner(),
        sidecar: None,
    })
}

fn encode_single_file_raster(id: FormatId, sprite: &Sprite, frame: u16) -> Result<EncodedFile> {
    Ok(EncodedFile {
        primary: encode_raster_bytes(id, sprite, frame)?,
        sidecar: None,
    })
}
