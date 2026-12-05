// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

pub mod ase;
mod flic;
mod pcx;
mod pixly;
pub mod png_codec;
mod raster;

use pixelee_core::Sprite;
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
}

impl Project {
    pub fn new(sprite: Sprite) -> Self {
        Self {
            sprite,
            source: None,
        }
    }

    pub fn open(path: &Path) -> Result<Self> {
        let extension = extension(path);
        if extension == "anim" {
            return pixly::open(path);
        }
        if !matches!(extension.as_str(), "ase" | "aseprite")
            && !raster::EXTENSIONS.contains(&extension.as_str())
        {
            return Err(unsupported_format(path));
        }
        Self::from_bytes(&extension, read_file(path, MAX_FILE_BYTES)?)
    }

    pub fn from_bytes(extension: &str, bytes: Vec<u8>) -> Result<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Invalid("input file is too large"));
        }
        match extension {
            "ase" | "aseprite" => ase::decode(bytes),
            extension => Ok(Self::new(raster::decode(extension, &bytes)?)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.save_sprite(&self.sprite, path)
    }

    pub fn save_sprite(&self, sprite: &Sprite, path: &Path) -> Result<()> {
        match extension(path).as_str() {
            "ase" | "aseprite" => self.save_ase(sprite, path),
            "anim" => pixly::save(sprite, path),
            _ => save_frame(sprite, 0, path),
        }
    }

    pub fn write_ase(
        &self,
        sprite: &Sprite,
        writer: &mut (impl Write + std::io::Seek),
    ) -> Result<()> {
        if let Some(source) = &self.source {
            if &source.original == sprite {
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
        ase::encode(sprite, writer)
    }

    pub fn save_ase(&self, sprite: &Sprite, path: &Path) -> Result<()> {
        atomic_write(path, |file| self.write_ase(sprite, file))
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
    let extension = extension(path);
    if !raster::EXTENSIONS.contains(&extension.as_str()) {
        return Err(unsupported_format(path));
    }
    atomic_write(path, |file| {
        raster::encode_frame(sprite, frame, &extension, file)
    })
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
