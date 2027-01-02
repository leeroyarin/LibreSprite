// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Error, Result};
use pixelee_core::convert::{IndexedPalette, to_rgba};
use pixelee_core::{Depth, Image, MAX_IMAGE_DIMENSION, Sprite, TileEntry, Tileset, UserData};

use crate::{Document, Edit, Region};

/// Tiles and their metadata, independent of the source tileset and palette.
pub struct TileClipboard(Vec<CopiedTile>);

struct CopiedTile {
    image: Image,
    data: UserData,
}

impl Document {
    pub fn active_tileset(&self) -> Option<(usize, &Tileset)> {
        let layer = self.sprite().layer(self.layer()?)?;
        let index = self.sprite().layer_tileset_index(layer)?;
        Some((index, self.sprite().tileset(index)?))
    }

    pub fn copy_tiles(&self, ids: &[u32]) -> Result<TileClipboard> {
        if ids.is_empty() {
            return Err(Error::Invalid("Select at least one tile to copy"));
        }
        let (_, tileset) = self
            .active_tileset()
            .ok_or(Error::Invalid("Select a tilemap layer"))?;
        let palette = tile_palette(self.sprite(), self.frame());
        let copied = ids
            .iter()
            .map(|&id| {
                if id == 0 {
                    return Err(Error::Invalid("The empty tile cannot be copied"));
                }
                let tile = tileset
                    .tile(id as usize)
                    .ok_or(Error::Invalid("Tile no longer exists"))?;
                let image = tile
                    .image()
                    .ok_or(Error::Invalid("The external tile pixels are unavailable"))?;
                Ok(CopiedTile {
                    image: to_rgba(image, palette)?,
                    data: tile.user_data().clone(),
                })
            })
            .collect::<Result<_>>()?;
        Ok(TileClipboard(copied))
    }

    /// Appends the copied tiles in order and returns their new indices.
    pub fn paste_tiles(
        &mut self,
        clipboard: &TileClipboard,
    ) -> Result<(Edit, std::ops::Range<u32>)> {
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
        let size = (tileset.tile_width(), tileset.tile_height());
        if clipboard
            .0
            .iter()
            .any(|tile| (tile.image.width(), tile.image.height()) != size)
        {
            return Err(Error::Invalid(
                "Copied tiles do not match the destination tile size",
            ));
        }
        let tile_count = tileset.tiles().len();
        let first = u32::try_from(tile_count).map_err(|_| Error::Invalid("Too many tiles"))?;
        let end = tile_count
            .checked_add(clipboard.0.len())
            .ok_or(Error::Invalid("Too many tiles"))?;
        let limit = u32::try_from(end).map_err(|_| Error::Invalid("Too many tiles"))?;
        let rgba_palette = IndexedPalette {
            palette: &[],
            transparent: 0,
            background: false,
        };
        let converted = clipboard
            .0
            .iter()
            .map(|tile| {
                let image = self
                    .sprite()
                    .import_cel_image(frame, &tile.image, rgba_palette)?;
                Ok::<_, Error>((image, tile.data.clone()))
            })
            .collect::<Result<Vec<_>>>()?;
        let edit = self
            .session_mut()
            .with_label("Paste Tiles", |session| {
                session.apply(|sprite| {
                    sprite.edit_tileset(index, |tileset| {
                        for (image, data) in converted {
                            let id = tileset.push_tile(image)?;
                            tileset.set_tile_user_data(id as usize, data)?;
                        }
                        Ok::<_, pixelee_core::Error>(())
                    })??;
                    // Appending leaves every existing tilemap cell unchanged.
                    Ok(Some(Region::Metadata))
                })
            })?
            .ok_or(Error::Invalid("The tiles could not be pasted"))?;
        self.set_foreground_tile(TileEntry::new(first, false, false, false));
        Ok((edit, first..limit))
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

#[cfg(test)]
mod tests {
    use super::*;
    use pixelee_codecs::Project;
    use pixelee_core::{Layer, LayerFlag, PaletteEntry};

    fn document(tile_size: u16, patterns: &[((u16, u16), [u8; 4])]) -> Document {
        let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        let mut tileset = Tileset::new(0, "Tiles", tile_size, tile_size, Depth::Rgba).unwrap();
        for (slot, &(point, rgba)) in patterns.iter().enumerate() {
            let mut image = Image::blank(tile_size, tile_size, Depth::Rgba, 0).unwrap();
            image.set_pixel(point.0, point.1, &rgba);
            let id = tileset.push_tile(image).unwrap();
            tileset
                .set_tile_user_data(id as usize, UserData::with_text(slot.to_string()))
                .unwrap();
        }
        let index = sprite.add_tileset(tileset).unwrap();
        sprite
            .add_layer(Layer::tilemap("Map", index as u32), 0)
            .unwrap();
        Document::new(Project::new(sprite))
    }

    #[test]
    fn clipboard_appends_tiles_in_order_as_one_undo_step() {
        let source = document(
            2,
            &[
                ((0, 0), [240, 20, 40, 255]),
                ((1, 0), [7, 200, 28, 255]),
                ((0, 1), [155, 40, 99, 255]),
            ],
        );
        let clipboard = source.copy_tiles(&[1, 3]).unwrap();
        assert!(source.copy_tiles(&[1, 0]).is_err());
        assert!(source.copy_tiles(&[]).is_err());
        assert!(source.copy_tiles(&[4]).is_err());
        let mut wrong = document(3, &[]);
        assert!(wrong.paste_tiles(&clipboard).is_err());
        assert_eq!(wrong.active_tileset().unwrap().1.tiles().len(), 1);
        assert!(wrong.undo().is_none());

        let mut dest = document(2, &[((1, 1), [10, 20, 40, 255])]);
        let (_, added) = dest.paste_tiles(&clipboard).unwrap();
        assert_eq!(added, 2..4);
        assert_eq!(dest.foreground_tile().id(), 2);
        let src = source.active_tileset().unwrap().1;
        let tiles = dest.active_tileset().unwrap().1.tiles();
        assert_eq!(tiles[2], src.tiles()[1]);
        assert_eq!(tiles[3], src.tiles()[3]);
        dest.undo().unwrap();
        assert_eq!(dest.active_tileset().unwrap().1.tiles().len(), 2);
        assert!(dest.undo().is_none());
        dest.redo().unwrap();
        let tiles = dest.active_tileset().unwrap().1.tiles();
        assert_eq!(tiles.len(), 4);
        assert_eq!(tiles[2], src.tiles()[1]);
        assert_eq!(tiles[3], src.tiles()[3]);
    }

    #[test]
    fn paste_tiles_converts_depth_and_rejects_locked_layer() {
        let source = document(2, &[((0, 0), [255, 0, 0, 255]), ((1, 1), [0, 255, 0, 255])]);
        let clipboard = source.copy_tiles(&[1, 2]).unwrap();

        let mut indexed = Sprite::empty(8, 8, Depth::Indexed).unwrap();
        indexed.append_frame(100).unwrap();
        indexed.set_palette(
            0,
            vec![
                PaletteEntry {
                    color: [0, 0, 0, 0],
                    name: None,
                },
                PaletteEntry {
                    color: [255, 0, 0, 255],
                    name: None,
                },
                PaletteEntry {
                    color: [0, 255, 0, 255],
                    name: None,
                },
            ],
        );
        let ts = Tileset::new(0, "Idx", 2, 2, Depth::Indexed).unwrap();
        let ts_idx = indexed.add_tileset(ts).unwrap();
        let layer_id = indexed
            .add_layer(Layer::tilemap("Map", ts_idx as u32), 0)
            .unwrap();
        let mut dest = Document::new(Project::new(indexed));
        let (_, added) = dest.paste_tiles(&clipboard).unwrap();
        assert_eq!(added, 1..3);
        let pasted_tiles = dest.active_tileset().unwrap().1.tiles();
        assert_eq!(pasted_tiles[1].image().unwrap().pixel(0, 0), Some(&[1][..]));
        assert_eq!(pasted_tiles[2].image().unwrap().pixel(1, 1), Some(&[2][..]));

        dest.session_mut()
            .apply(|sprite| {
                sprite.edit_layer(layer_id, |layer| layer.set_flag(LayerFlag::Editable, false))?;
                Ok(Some(Region::Metadata))
            })
            .unwrap();
        assert!(dest.paste_tiles(&clipboard).is_err());
        assert_eq!(dest.active_tileset().unwrap().1.tiles().len(), 3);
    }

    #[test]
    fn exported_tile_order_and_pixels_match_four_slot_reference() {
        let mut doc = document(
            2,
            &[
                ((0, 0), [240, 20, 40, 255]),
                ((1, 0), [7, 200, 28, 255]),
                ((0, 1), [155, 40, 99, 255]),
            ],
        );
        let index = doc.active_tileset().unwrap().0;
        doc.session_mut()
            .apply(|sprite| {
                sprite.edit_tileset(index, |tileset| {
                    tileset.tile_mut(1).unwrap().image_mut().unwrap().set_pixel(
                        1,
                        1,
                        &[10, 170, 200, 255],
                    );
                })?;
                Ok(Some(Region::Metadata))
            })
            .unwrap();
        let image = export_tileset(&doc)
            .unwrap()
            .render(0, None, false)
            .unwrap();
        assert_eq!((image.width(), image.height()), (8, 2));
        let mut expected = [[0u8; 4]; 16];
        expected[2] = [240, 20, 40, 255];
        expected[5] = [7, 200, 28, 255];
        expected[11] = [10, 170, 200, 255];
        expected[14] = [155, 40, 99, 255];
        assert_eq!(image.to_bytes(), expected.concat());
    }

    #[test]
    fn export_wraps_rows_at_the_image_limit_and_converts_indexed_tiles() {
        // 6000-pixel tiles fit two to a 16384-pixel row, so five slots make three rows.
        let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        let mut tileset = Tileset::new(0, "Wide", 6000, 1, Depth::Rgba).unwrap();
        for x in [1, 2, 3, 4] {
            let mut image = Image::blank(6000, 1, Depth::Rgba, 0).unwrap();
            image.set_pixel(x, 0, &[x as u8, 9, 9, 255]);
            tileset.push_tile(image).unwrap();
        }
        let index = sprite.add_tileset(tileset).unwrap();
        sprite
            .add_layer(Layer::tilemap("Map", index as u32), 0)
            .unwrap();
        let doc = Document::new(Project::new(sprite));
        let image = export_tileset(&doc)
            .unwrap()
            .render(0, None, false)
            .unwrap();
        assert_eq!((image.width(), image.height()), (12000, 3));
        assert_eq!(image.pixel(6001, 0), Some(&[1, 9, 9, 255][..]));
        assert_eq!(image.pixel(2, 1), Some(&[2, 9, 9, 255][..]));
        assert_eq!(image.pixel(6003, 1), Some(&[3, 9, 9, 255][..]));
        assert_eq!(image.pixel(4, 2), Some(&[4, 9, 9, 255][..]));
        assert_eq!(
            image.pixel(3, 0),
            Some(&[0, 0, 0, 0][..]),
            "slot 0 stays empty"
        );

        // Indexed tiles are written with the sprite palette, and the transparent index is clear.
        let mut indexed = Sprite::empty(8, 8, Depth::Indexed).unwrap();
        indexed.append_frame(100).unwrap();
        indexed.set_palette(
            0,
            [[0, 0, 0, 255], [200, 100, 50, 255], [1, 2, 3, 255]]
                .into_iter()
                .map(|color| PaletteEntry { color, name: None })
                .collect(),
        );
        indexed.transparent = 2;
        let mut tileset = Tileset::new(0, "Idx", 2, 1, Depth::Indexed).unwrap();
        let mut image = Image::blank(2, 1, Depth::Indexed, 2).unwrap();
        image.set_pixel(0, 0, &[1]);
        tileset.push_tile(image).unwrap();
        let index = indexed.add_tileset(tileset).unwrap();
        indexed
            .add_layer(Layer::tilemap("Map", index as u32), 0)
            .unwrap();
        let doc = Document::new(Project::new(indexed));
        let image = export_tileset(&doc)
            .unwrap()
            .render(0, None, false)
            .unwrap();
        assert_eq!((image.width(), image.height()), (4, 1));
        assert_eq!(image.pixel(2, 0), Some(&[200, 100, 50, 255][..]));
        assert_eq!(image.pixel(3, 0), Some(&[0, 0, 0, 0][..]));
    }
}
