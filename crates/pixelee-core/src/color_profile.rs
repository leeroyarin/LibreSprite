// SPDX-License-Identifier: GPL-2.0-only

use crate::{Error, MAX_IMAGE_BYTES, Result};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorProfileKind {
    Unspecified,
    Srgb,
    Icc,
}

/// Color metadata for the stored pixel values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorProfile {
    kind: ColorProfileKind,
    fixed_gamma: Option<u32>,
    icc: Option<Arc<[u8]>>,
}

impl ColorProfile {
    const GAMMA_SCALE: f64 = 65_536.0;

    pub const fn unspecified() -> Self {
        Self {
            kind: ColorProfileKind::Unspecified,
            fixed_gamma: None,
            icc: None,
        }
    }

    pub const fn srgb() -> Self {
        Self {
            kind: ColorProfileKind::Srgb,
            fixed_gamma: None,
            icc: None,
        }
    }

    pub fn icc(bytes: impl Into<Arc<[u8]>>) -> Result<Self> {
        let bytes = bytes.into();
        if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
            return Err(Error::Invalid("invalid ICC profile size"));
        }
        Ok(Self {
            kind: ColorProfileKind::Icc,
            fixed_gamma: None,
            icc: Some(bytes),
        })
    }

    pub const fn kind(&self) -> ColorProfileKind {
        self.kind
    }

    pub fn icc_bytes(&self) -> Option<&[u8]> {
        self.icc.as_deref()
    }

    pub fn fixed_gamma(&self) -> Option<f64> {
        self.fixed_gamma
            .map(|gamma| f64::from(gamma) / Self::GAMMA_SCALE)
    }

    pub fn with_fixed_gamma(mut self, gamma: f64) -> Result<Self> {
        let scaled = (gamma * Self::GAMMA_SCALE).round();
        if !(1.0..=f64::from(u32::MAX)).contains(&scaled) {
            return Err(Error::Invalid("fixed gamma is outside its supported range"));
        }
        self.fixed_gamma = Some(scaled as u32);
        Ok(self)
    }
}
