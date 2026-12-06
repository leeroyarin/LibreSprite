// SPDX-License-Identifier: GPL-2.0-only

//! Sprite palette changes, ported from LibreSprite's `cmd::SetPalette`
//! (`src/app/cmd/set_palette.cpp`) and `Sprite::remapImages`
//! (`src/doc/sprite.cpp`).

use crate::{CelData, Depth, PaletteEntry, Sprite};

impl Sprite {
    /// The frame where the palette shown at `frame` starts, like
    /// `Sprite::palette(frame)`. Frame 0 when no palette starts at or
    /// before `frame`, because LibreSprite sprites always have one there.
    pub fn palette_frame(&self, frame: u16) -> u16 {
        self.palettes
            .range(..=frame)
            .next_back()
            .map_or(0, |(start, _)| *start)
    }

    /// Replaces the palette shown at `frame`, which may start at an earlier
    /// frame, like `cmd::SetPalette`. Returns whether anything changed.
    pub fn set_palette(&mut self, frame: u16, entries: Vec<PaletteEntry>) -> bool {
        if self.palette(frame) == entries.as_slice() {
            return false;
        }
        let start = self.palette_frame(frame);
        self.palettes.insert(start, entries);
        true
    }

    /// Maps every indexed pixel `i` of every frame to `remap[i]`, like
    /// `remap_image`. Pixels past the end of `remap` keep their index, and
    /// targets above 255 keep their low byte, as LibreSprite's 8-bit store
    /// does. Linked cels share one image and are mapped once. Returns
    /// whether a pixel changed; non-indexed sprites never change.
    pub fn remap_indexed_pixels(&mut self, remap: &[usize]) -> bool {
        if self.depth != Depth::Indexed {
            return false;
        }
        let mut changed = false;
        for frame in &mut self.frames {
            for cel in frame.cels.values_mut() {
                let CelData::Pixels(image) = &mut cel.data else {
                    continue;
                };
                for y in 0..image.height() {
                    for x in 0..image.width() {
                        let index = image.pixel(x, y).expect("inside the image")[0];
                        let target = remap.get(usize::from(index)).map_or(index, |&to| to as u8);
                        changed |= image.set_pixel(x, y, &[target]);
                    }
                }
            }
        }
        changed
    }
}
