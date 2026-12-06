// SPDX-License-Identifier: GPL-2.0-only

//! Color mode and color quantization commands, ported from LibreSprite's
//! `src/app/commands/cmd_change_pixel_format.cpp` and
//! `src/app/commands/cmd_color_quantization.cpp`.

use pixelee_codecs::{Error, Result};
use pixelee_core::quantize::{ColorModeOptions, Dithering};
use pixelee_core::{Depth, PaletteEntry, Sprite};

use crate::{Document, Edit, Region, Session};

/// Where a palette made from the sprite goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteTarget {
    /// A new palette of at most this many colors, at least one.
    New(u16),
    /// The picked entries of the current palette, filled in order. All
    /// entries picked is LibreSprite's "replace current palette".
    Entries(Vec<bool>),
}

impl Session {
    /// Changes the color mode of the whole sprite as one undo step, like
    /// LibreSprite's `ChangePixelFormat` command. Dithering applies to RGBA
    /// images converted to indexed.
    pub fn set_color_mode(&mut self, depth: Depth, dithering: Dithering) -> Result<Option<Edit>> {
        self.set_color_mode_with(depth, &dithering.into())
    }

    /// [`Session::set_color_mode`] with a dithering algorithm, matrix and
    /// factor, color matching and a gray method, as one undo step.
    pub fn set_color_mode_with(
        &mut self,
        depth: Depth,
        options: &ColorModeOptions,
    ) -> Result<Option<Edit>> {
        self.apply(|sprite| {
            Ok(sprite
                .set_color_mode_with(depth, options)?
                .then_some(Region::Document))
        })
    }

    /// Makes a palette from all frames of the sprite and sets it as the
    /// palette of `frame`, as one undo step, like LibreSprite's
    /// `ColorQuantization` command.
    pub fn palette_from_sprite(
        &mut self,
        frame: u16,
        target: PaletteTarget,
        with_alpha: bool,
    ) -> Result<Option<Edit>> {
        self.apply(|sprite| {
            let current = sprite.palette(frame);
            let colors = match &target {
                PaletteTarget::New(colors) => usize::from(*colors).max(1),
                PaletteTarget::Entries(picks) if picks.len() > current.len() => {
                    return Err(Error::Invalid("picked entries are outside the palette"));
                }
                PaletteTarget::Entries(picks) => picks.iter().filter(|&&pick| pick).count(),
            };
            if colors == 0 {
                return Ok(None);
            }
            let last = u16::try_from(sprite.frames().len().saturating_sub(1))
                .map_err(|_| Error::Invalid("too many frames"))?;
            let created = sprite.create_palette(0..=last, colors, with_alpha)?;
            let entry = |color| PaletteEntry { color, name: None };
            let palette: Vec<_> = match &target {
                PaletteTarget::New(_) => created.into_iter().map(entry).collect(),
                PaletteTarget::Entries(picks) => {
                    // LibreSprite reads past a shorter result; those entries
                    // are kept here.
                    let mut created = created.into_iter();
                    let mut palette = current.to_vec();
                    for (slot, _) in palette.iter_mut().zip(picks).filter(|(_, pick)| **pick) {
                        if let Some(color) = created.next() {
                            *slot = entry(color);
                        }
                    }
                    palette
                }
            };
            let same = palette.len() == current.len()
                && palette.iter().zip(current).all(|(a, b)| a.color == b.color);
            if same {
                return Ok(None);
            }
            set_palette(sprite, frame, palette);
            Ok(Some(Region::Document))
        })
    }
}

/// Like `cmd::SetPalette`, which changes the palette in use at `frame`.
fn set_palette(sprite: &mut Sprite, frame: u16, palette: Vec<PaletteEntry>) {
    let key = sprite
        .palettes
        .range(..=frame)
        .next_back()
        .map_or(0, |(&key, _)| key);
    sprite.palettes.insert(key, palette);
}

impl Document {
    /// [`Session::set_color_mode`] after finishing any open gesture.
    pub fn set_color_mode(&mut self, depth: Depth, dithering: Dithering) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().set_color_mode(depth, dithering)
    }

    /// [`Session::set_color_mode_with`] after finishing any open gesture.
    pub fn set_color_mode_with(
        &mut self,
        depth: Depth,
        options: &ColorModeOptions,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().set_color_mode_with(depth, options)
    }

    /// [`Session::palette_from_sprite`] for the current frame after finishing
    /// any open gesture.
    pub fn palette_from_sprite(
        &mut self,
        target: PaletteTarget,
        with_alpha: bool,
    ) -> Result<Option<Edit>> {
        self.finish();
        let frame = self.frame();
        self.session_mut()
            .palette_from_sprite(frame, target, with_alpha)
    }
}
