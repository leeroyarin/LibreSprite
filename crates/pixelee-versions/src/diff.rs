// SPDX-License-Identifier: GPL-2.0-only

//! The pixel diff of a version against the current document, for one frame.

use pixelee_codecs::{Error, Result};
use pixelee_core::{Depth, Image, Rgba, Sprite};

/// Drawn where a pixel is transparent in the version and visible now.
pub const DIFF_ADDED: Rgba = [16, 245, 150, 255];
/// Drawn where a pixel is visible in the version and transparent now.
pub const DIFF_REMOVED: Rgba = [255, 60, 90, 255];
/// Drawn where a pixel is visible in both and differs.
pub const DIFF_MODIFIED: Rgba = [255, 190, 20, 255];

/// How many pixels differ, and of which kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiffCounts {
    /// `added + removed + modified`.
    pub changed: u64,
    pub added: u64,
    pub removed: u64,
    pub modified: u64,
    /// Every pixel of the compared area.
    pub total: u64,
}

/// A version compared with the current document on one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionDiff {
    pub counts: DiffCounts,
    /// The compared area: the larger width and the larger height of the two sprites.
    pub width: u16,
    pub height: u16,
    /// The frame asked for, 0-based, as reported to the user.
    pub compared_frame: usize,
    /// The frame of each sprite that was compared: the one asked for, or its last frame.
    pub version_frame: u16,
    pub current_frame: u16,
    /// Each sprite's frame count, at least 1.
    pub version_frames: usize,
    pub current_frames: usize,
    /// The version's frame flattened to RGBA, at its own size.
    pub version: Image,
    /// The current frame flattened to RGBA, at its own size.
    pub current: Image,
    /// The diff picture over the compared area, in RGBA.
    pub diff: Image,
}

/// `frame` of `sprite` flattened with layer visibility, opacity and blend modes, in RGBA. A
/// sprite without frames is transparent.
pub fn flatten_frame(sprite: &Sprite, frame: u16) -> Result<Image> {
    if sprite.frames().is_empty() {
        return Ok(Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?);
    }
    // Rendering composites in RGBA with the frame's palette and transparent index.
    Ok(sprite.render(frame, None, false)?)
}

/// The frame of a sprite with `frames` frames compared for `frame`: `frame` or the last one.
fn clamp_frame(frame: usize, frames: usize) -> u16 {
    let last = frames.max(1) - 1;
    u16::try_from(frame.min(last)).unwrap_or(u16::MAX)
}

/// Compares `version` with `current` on `frame`. Each sprite's frame is clamped to its own
/// frame count, and both are flattened before comparing.
pub fn diff_sprites(version: &Sprite, current: &Sprite, frame: usize) -> Result<VersionDiff> {
    let version_frames = version.frames().len().max(1);
    let current_frames = current.frames().len().max(1);
    let version_frame = clamp_frame(frame, version_frames);
    let current_frame = clamp_frame(frame, current_frames);
    let version_image = flatten_frame(version, version_frame)?;
    let current_image = flatten_frame(current, current_frame)?;
    let (diff, counts) = diff_images(&version_image, &current_image)?;
    Ok(VersionDiff {
        counts,
        width: diff.width(),
        height: diff.height(),
        compared_frame: frame,
        version_frame,
        current_frame,
        version_frames,
        current_frames,
        version: version_image,
        current: current_image,
        diff,
    })
}

/// The diff picture and counts of two RGBA images. The area is the larger width and the
/// larger height; a pixel outside an image counts as transparent.
///
/// - Transparent in both: transparent, not counted.
/// - The same: gray `(r + 2g + b) / 4` with alpha `a × 90 / 256`, not counted.
/// - Transparent in the version only: added. Transparent now only: removed.
/// - Otherwise modified.
pub fn diff_images(version: &Image, current: &Image) -> Result<(Image, DiffCounts)> {
    if version.depth() != Depth::Rgba || current.depth() != Depth::Rgba {
        return Err(Error::Invalid("a pixel diff compares RGBA images"));
    }
    let width = version.width().max(current.width());
    let height = version.height().max(current.height());
    let mut diff = Image::blank(width, height, Depth::Rgba, 0)?;
    let mut counts = DiffCounts {
        total: u64::from(width) * u64::from(height),
        ..DiffCounts::default()
    };
    let transparent = [0u8; 4];
    for y in 0..height {
        for x in 0..width {
            let was = version.pixel(x, y).unwrap_or(&transparent);
            let now = current.pixel(x, y).unwrap_or(&transparent);
            let out = if was[3] == 0 && now[3] == 0 {
                continue;
            } else if was == now {
                let gray =
                    ((u16::from(now[0]) + 2 * u16::from(now[1]) + u16::from(now[2])) / 4) as u8;
                [gray, gray, gray, ((u16::from(now[3]) * 90) >> 8) as u8]
            } else if was[3] == 0 {
                counts.added += 1;
                DIFF_ADDED
            } else if now[3] == 0 {
                counts.removed += 1;
                DIFF_REMOVED
            } else {
                counts.modified += 1;
                DIFF_MODIFIED
            };
            diff.set_pixel(x, y, &out);
        }
    }
    counts.changed = counts.added + counts.removed + counts.modified;
    Ok((diff, counts))
}
