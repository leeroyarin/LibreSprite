// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Error, Result};
use pixelee_core::convert::{IndexedPalette, to_rgba};
use pixelee_core::{Depth, Image, MAX_IMAGE_DIMENSION, Sprite, TileEntry, Tileset, UserData};

use crate::{Document, Edit, Region};

/// A tile and its metadata, independent of the source tileset and palette.
#[derive(Clone)]
pub struct CopiedTile {
    image: Image,
    data: UserData,
}

impl Document {
    pub fn active_tileset(&self) -> Option<(usize, &Tileset)> {
        let layer = self.sprite().layer(self.layer()?)?;
        let index = self.sprite().layer_tileset_index(layer)?;
        Some((index, self.sprite().tileset(index)?))
    }

    pub fn copy_tile(&self, id: u32) -> Result<CopiedTile> {
        if id == 0 {
            return Err(Error::Invalid("Select a non-empty tile to copy"));
        }
        let (_, tileset) = self
            .active_tileset()
            .ok_or(Error::Invalid("Select a tilemap layer"))?;
        let tile = tileset
            .tile(id as usize)
            .ok_or(Error::Invalid("Tile no longer exists"))?;
        let image = tile
            .image()
            .ok_or(Error::Invalid("The external tile pixels are unavailable"))?;
        Ok(CopiedTile {
            image: to_rgba(image, tile_palette(self.sprite(), self.frame()))?,
            data: tile.user_data().clone(),
        })
    }

    pub fn paste_tile(&mut self, tile: &CopiedTile) -> Result<Edit> {
        self.finish();
        let layer = self
            .layer()
            .ok_or(Error::Invalid("Select a tilemap layer"))?;
        let frame = self.frame();
        let (index, tileset) = self
            .active_tileset()
            .ok_or(Error::Invalid("Select a tilemap layer"))?;
        if !self.sprite().layer_effectively_editable(layer) || tileset.external().is_some() {
            return Err(Error::Invalid("The destination tileset is read-only"));
        }
        if (tile.image.width(), tile.image.height())
            != (tileset.tile_width(), tileset.tile_height())
        {
            return Err(Error::Invalid(
                "The copied tile does not match the destination tile size",
            ));
        }
        let id =
            u32::try_from(tileset.tiles().len()).map_err(|_| Error::Invalid("Too many tiles"))?;
        let image = self.sprite().import_cel_image(
            frame,
            &tile.image,
            IndexedPalette {
                palette: &[],
                transparent: 0,
                background: false,
            },
        )?;
        let data = tile.data.clone();
        let edit = self
            .session_mut()
            .with_label("Paste Tile", |session| {
                session.apply(|sprite| {
                    sprite.edit_tileset(index, |tileset| {
                        let id = tileset.push_tile(image)?;
                        tileset.set_tile_user_data(id as usize, data)
                    })??;
                    // Appending a tile leaves every existing tilemap cell unchanged.
                    Ok(Some(Region::Metadata))
                })
            })?
            .ok_or(Error::Invalid("The tile could not be pasted"))?;
        self.set_foreground_tile(TileEntry::new(id, false, false, false));
        Ok(edit)
    }
}

/// The active frame's interpretation of a tileset's indexed pixels.
pub fn tile_palette(sprite: &Sprite, frame: u16) -> IndexedPalette<'_> {
    IndexedPalette {
        palette: sprite.palette(frame),
        transparent: sprite.transparent,
        background: false,
    }
}

/// Renders the active tileset as a row-major image, retaining the empty slot at index zero.
pub fn export_tileset(doc: &Document) -> Result<Sprite> {
    let (_, tileset) = doc
        .active_tileset()
        .ok_or(Error::Invalid("Select a tilemap layer"))?;
    let tw = usize::from(tileset.tile_width());
    let th = usize::from(tileset.tile_height());
    let count = tileset.tiles().len();
    if count == 0 {
        return Err(Error::Invalid("The tileset has no tile slots"));
    }
    let max_dim = usize::from(MAX_IMAGE_DIMENSION);
    let columns = count.min(max_dim / tw);
    let rows = count.div_ceil(columns);
    let width = columns * tw;
    let height = rows * th;
    if height > max_dim
        || width.saturating_mul(height).saturating_mul(4) > pixelee_codecs::MAX_FILE_BYTES
    {
        return Err(Error::Invalid(
            "The tileset image exceeds the export size limit",
        ));
    }
    let mut output = Image::blank(width as u16, height as u16, Depth::Rgba, 0)?;
    let palette = tile_palette(doc.sprite(), doc.frame());
    for (index, tile) in tileset.tiles().iter().enumerate().skip(1) {
        let image = tile.image().ok_or(Error::Invalid(
            "The external tileset pixels are unavailable",
        ))?;
        let pixels = to_rgba(image, palette)?;
        output.blit(
            &pixels,
            ((index % columns) * tw) as i32,
            ((index / columns) * th) as i32,
        )?;
    }
    let mut sprite = Sprite::from_image(output)?;
    sprite.set_color_profile(doc.sprite().color_profile().cloned());
    Ok(sprite)
}
