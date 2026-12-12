// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, Result};
use pixelee_core::Sprite;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GifOptions {
    pub interlaced: bool,
    pub loop_animation: bool,
}

impl Default for GifOptions {
    fn default() -> Self {
        Self {
            interlaced: false,
            loop_animation: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebpOptions {
    pub lossless: bool,
    pub quality: u8,
    pub method: u8,
    pub loop_count: u16,
}

impl Default for WebpOptions {
    fn default() -> Self {
        Self {
            lossless: true,
            quality: 75,
            method: 4,
            loop_count: 0,
        }
    }
}

impl WebpOptions {
    pub fn with_quality(mut self, quality: u8) -> Result<Self> {
        self.quality = quality;
        self.validate()?;
        Ok(self)
    }

    pub fn with_method(mut self, method: u8) -> Result<Self> {
        self.method = method;
        self.validate()?;
        Ok(self)
    }

    pub fn with_loop_count(mut self, loop_count: u16) -> Self {
        self.loop_count = loop_count;
        self
    }

    pub fn validate(&self) -> Result<()> {
        if self.quality > 100 {
            return Err(Error::Invalid("WebP quality must be 0..=100"));
        }
        if self.method > 6 {
            return Err(Error::Invalid("WebP compression method must be 0..=6"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpegOptions {
    pub quality: u8,
}

impl Default for JpegOptions {
    fn default() -> Self {
        Self { quality: 90 }
    }
}

impl JpegOptions {
    pub fn new(quality: u8) -> Result<Self> {
        let options = Self { quality };
        options.validate()?;
        Ok(options)
    }

    pub fn validate(&self) -> Result<()> {
        if self.quality > 100 {
            return Err(Error::Invalid("JPEG quality must be 0..=100"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IcoOptions {
    pub sizes: Vec<(u16, u16)>,
}

impl IcoOptions {
    pub fn with_sizes(sizes: Vec<(u16, u16)>) -> Result<Self> {
        let options = Self { sizes };
        options.validate()?;
        Ok(options)
    }

    pub fn validate(&self) -> Result<()> {
        if self.sizes.len() > u16::MAX as usize {
            return Err(Error::Invalid("too many ICO entries"));
        }
        for &(width, height) in &self.sizes {
            if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
                return Err(Error::Invalid("ICO dimensions must be 1..=256"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AseOptions {
    pub raw_cels: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ExportOptions {
    #[default]
    None,
    Ase(AseOptions),
    Gif(GifOptions),
    Webp(WebpOptions),
    Jpeg(JpegOptions),
    Ico(IcoOptions),
}

#[derive(Debug, Clone)]
pub struct IcoEntry {
    pub width: u16,
    pub height: u16,
    pub bits_per_pixel: u16,
    pub sprite: Sprite,
}
