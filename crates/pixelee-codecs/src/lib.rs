// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

pub mod ase;
pub mod bundle;
mod flic;
mod gif_codec;
pub mod msk;
pub mod options;
pub mod palette;
mod pcx;
pub mod pixly;
pub mod png_codec;
mod raster;
pub mod registry;
pub mod svg;

pub use bundle::{recover_bundle, save_bundle};
pub use options::{
    AseOptions, ExportOptions, GifOptions, IcoEntry, IcoOptions, JpegOptions, WebpOptions,
};
pub use raster::decode_ico_entries;
pub use registry::{
    Capabilities, EncodedFile, Format, FormatId, format_by_extension, format_by_id,
    format_for_path, formats, frame_export_extensions, read_extensions, write_extensions,
};

use pixelee_core::{PaletteEntry, Sprite};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use thiserror::Error;

pub const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{0}")]
    Codec(String),
    #[error("{0}")]
    Unsupported(String),
    #[error(transparent)]
    Sprite(#[from] pixelee_core::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    PngRead(#[from] png::DecodingError),
    #[error(transparent)]
    PngWrite(#[from] png::EncodingError),
}

pub type Result<T> = std::result::Result<T, Error>;

pub struct Project {
    pub sprite: Sprite,
    source: Option<ase::Source>,
    source_palette: Vec<PaletteEntry>,
}

impl Project {
    pub fn new(sprite: Sprite) -> Self {
        Self {
            sprite,
            source: None,
            source_palette: Vec::new(),
        }
    }

    /// Problems found while opening that did not stop it, such as property
    /// maps of an extension the file does not name.
    pub fn warnings(&self) -> &[String] {
        self.source
            .as_ref()
            .map_or(&[], |source| source.warnings.as_slice())
    }

    pub fn open(path: &Path) -> Result<Self> {
        let Some(format) = format_for_path(path) else {
            let bytes = read_file(path, MAX_FILE_BYTES)?;
            return Self::from_bytes(&extension(path), bytes);
        };
        if !format.capabilities().can_read() {
            return Err(unsupported_format(path));
        }
        if let Some(extension) = format.sidecar_extension() {
            // Two-file saves go through pixly::save_pair, which may need a rollback first.
            pixly::recover(path, &path.with_extension(extension))?;
        }
        let bytes = read_file(path, format.max_read_bytes())?;
        let sidecar = format
            .sidecar_extension()
            .map(|extension| read_file(&path.with_extension(extension), MAX_FILE_BYTES))
            .transpose()?;
        format.read(bytes, sidecar.as_deref())
    }

    pub fn from_bytes(extension: &str, bytes: Vec<u8>) -> Result<Self> {
        Self::from_bytes_with_sidecar(extension, bytes, None)
    }

    pub fn from_bytes_with_sidecar(
        extension: &str,
        bytes: Vec<u8>,
        sidecar: Option<&[u8]>,
    ) -> Result<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Invalid("input file is too large"));
        }
        let format = registry::read_format(extension, &bytes).ok_or_else(|| {
            Error::Unsupported(format!(
                "unrecognized image data for extension {extension:?}; use a registered image or project format"
            ))
        })?;
        format.read(bytes, sidecar)
    }

    pub fn to_bytes(&self, extension: &str) -> Result<EncodedFile> {
        self.to_bytes_sprite(&self.sprite, extension)
    }

    pub fn to_bytes_with_options(
        &self,
        extension: &str,
        options: &ExportOptions,
    ) -> Result<EncodedFile> {
        self.to_bytes_sprite_with_options(&self.sprite, extension, options)
    }

    pub fn to_bytes_sprite(&self, sprite: &Sprite, extension: &str) -> Result<EncodedFile> {
        self.to_bytes_sprite_with_options(sprite, extension, &ExportOptions::None)
    }

    pub fn to_bytes_sprite_with_options(
        &self,
        sprite: &Sprite,
        extension: &str,
        options: &ExportOptions,
    ) -> Result<EncodedFile> {
        let format = format_by_extension(extension)
            .ok_or_else(|| Error::Unsupported(format!("unsupported file format: {extension}")))?;
        format.write_with_options(Some(self), sprite, options)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.save_sprite(&self.sprite, path)
    }

    pub fn save_with_options(&self, path: &Path, options: &ExportOptions) -> Result<()> {
        self.save_sprite_with_options(&self.sprite, path, options)
    }

    pub fn save_sprite(&self, sprite: &Sprite, path: &Path) -> Result<()> {
        self.save_sprite_with_options(sprite, path, &ExportOptions::None)
    }

    pub fn save_sprite_with_options(
        &self,
        sprite: &Sprite,
        path: &Path,
        options: &ExportOptions,
    ) -> Result<()> {
        let format = format_for_path(path).ok_or_else(|| unsupported_format(path))?;
        if !format.capabilities().can_write() {
            return Err(unsupported_format(path));
        }
        if format.id() == FormatId::Ase {
            let ase_options = match options {
                ExportOptions::None => None,
                ExportOptions::Ase(opts) => Some(opts),
                _ => {
                    return Err(Error::Invalid(
                        "ASE format does not accept these export options",
                    ));
                }
            };
            return self.save_ase_with_options(sprite, path, ase_options);
        }
        let encoded = format.write_with_options(Some(self), sprite, options)?;
        if let Some(sidecar_ext) = format.sidecar_extension() {
            let (_, sheet) = encoded
                .sidecar
                .ok_or(Error::Invalid("format encoder produced no sidecar bytes"))?;
            return pixly::save_pair(
                path,
                &path.with_extension(sidecar_ext),
                &encoded.primary,
                &sheet,
            );
        }
        atomic_write(path, |file| Ok(file.write_all(&encoded.primary)?))
    }

    pub fn write_ase(
        &self,
        sprite: &Sprite,
        writer: &mut (impl Write + std::io::Seek),
    ) -> Result<()> {
        self.write_ase_with_options(sprite, None, writer)
    }

    pub fn write_ase_with_options(
        &self,
        sprite: &Sprite,
        options: Option<&AseOptions>,
        writer: &mut (impl Write + std::io::Seek),
    ) -> Result<()> {
        if let Some(source) = &self.source {
            if options.is_none() && &source.original == sprite {
                return Ok(writer.write_all(&source.bytes)?);
            }
            if !source.unhandled.is_empty() {
                let chunks = source
                    .unhandled
                    .iter()
                    .map(|kind| format!("{kind:#06x}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(Error::Unsupported(format!(
                    "edited ASE cannot be saved because it contains unsupported chunks ({chunks})"
                )));
            }
        }
        match options {
            Some(opts) => ase::encode_with_options(sprite, opts, writer),
            None => ase::encode(sprite, writer),
        }
    }

    pub fn save_ase(&self, sprite: &Sprite, path: &Path) -> Result<()> {
        self.save_ase_with_options(sprite, path, None)
    }

    pub fn save_ase_with_options(
        &self,
        sprite: &Sprite,
        path: &Path,
        options: Option<&AseOptions>,
    ) -> Result<()> {
        atomic_write(path, |file| {
            self.write_ase_with_options(sprite, options, file)
        })
    }

    pub fn set_sprite(&mut self, sprite: Sprite) {
        self.sprite = sprite;
    }
}

fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = File::open(path)?;
    if file.metadata()?.len() > limit as u64 {
        return Err(Error::Invalid("input file is too large"));
    }
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(Error::Invalid("input file is too large"));
    }
    Ok(bytes)
}

pub fn save_frame(sprite: &Sprite, frame: u16, path: &Path) -> Result<()> {
    save_frame_with_options(sprite, frame, path, &ExportOptions::None)
}

pub fn save_frame_with_options(
    sprite: &Sprite,
    frame: u16,
    path: &Path,
    options: &ExportOptions,
) -> Result<()> {
    let format = format_for_path(path).ok_or_else(|| unsupported_format(path))?;
    let bytes = format.write_frame_with_options(sprite, frame, options)?;
    atomic_write(path, |file| Ok(file.write_all(&bytes)?))
}

pub fn encode_frame_bytes(sprite: &Sprite, frame: u16, extension: &str) -> Result<Vec<u8>> {
    encode_frame_bytes_with_options(sprite, frame, extension, &ExportOptions::None)
}

pub fn encode_frame_bytes_with_options(
    sprite: &Sprite,
    frame: u16,
    extension: &str,
    options: &ExportOptions,
) -> Result<Vec<u8>> {
    let format = format_by_extension(extension)
        .ok_or_else(|| Error::Unsupported(format!("unsupported file format: {extension}")))?;
    format.write_frame_with_options(sprite, frame, options)
}

pub fn atomic_write(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    stage_write(path, write)?
        .persist(path)
        .map_err(|error| error.error)?;
    Ok(())
}

fn stage_write(
    path: &Path,
    write: impl FnOnce(&mut File) -> Result<()>,
) -> Result<tempfile::NamedTempFile> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    write(temporary.as_file_mut())?;
    temporary.as_file().sync_all()?;
    Ok(temporary)
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn unsupported_format(path: &Path) -> Error {
    Error::Unsupported(format!("unsupported file format: {}", path.display()))
}
