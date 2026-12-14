// SPDX-License-Identifier: GPL-2.0-only

use crate::{Depth, Error, Image, Result, UserData};

pub const TILESET_FLAG_EXTERNAL: u32 = 1;
pub const TILESET_FLAG_EMBEDDED: u32 = 2;
pub const TILESET_FLAG_ZERO_EMPTY: u32 = 4;
pub const TILESET_FLAG_MATCH_X: u32 = 8;
pub const TILESET_FLAG_MATCH_Y: u32 = 16;
pub const TILESET_FLAG_MATCH_DIAG: u32 = 32;
pub const TILESET_KNOWN_FLAGS: u32 = TILESET_FLAG_EXTERNAL
    | TILESET_FLAG_EMBEDDED
    | TILESET_FLAG_ZERO_EMPTY
    | TILESET_FLAG_MATCH_X
    | TILESET_FLAG_MATCH_Y
    | TILESET_FLAG_MATCH_DIAG;

/// Reference from a tileset chunk to an external file entry and tileset ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalTileset {
    pub file_id: u32,
    pub tileset_id: u32,
}

/// One tile slot inside a [`Tileset`]. Index 0 is always the empty tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    image: Option<Image>,
    user_data: UserData,
}

impl Tile {
    pub fn empty(width: u16, height: u16, depth: Depth) -> Result<Self> {
        Ok(Self {
            image: Some(Image::blank(width, height, depth, 0)?),
            user_data: UserData::default(),
        })
    }

    pub fn new(image: Image) -> Self {
        Self {
            image: Some(image),
            user_data: UserData::default(),
        }
    }

    /// Tile slot for an external-only tileset whose pixels are not embedded.
    pub fn metadata_only() -> Self {
        Self {
            image: None,
            user_data: UserData::default(),
        }
    }

    pub fn image(&self) -> Option<&Image> {
        self.image.as_ref()
    }

    pub fn image_mut(&mut self) -> Option<&mut Image> {
        self.image.as_mut()
    }

    pub fn user_data(&self) -> &UserData {
        &self.user_data
    }

    pub fn user_data_mut(&mut self) -> &mut UserData {
        &mut self.user_data
    }

    pub fn set_user_data(&mut self, user_data: UserData) {
        self.user_data = user_data;
    }
}

/// Reusable grid of equal-sized tiles referenced by tilemap layers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tileset {
    id: u32,
    name: String,
    flags: u32,
    base_index: i16,
    tile_width: u16,
    tile_height: u16,
    depth: Depth,
    external: Option<ExternalTileset>,
    tiles: Vec<Tile>,
    user_data: UserData,
}

impl Tileset {
    pub fn new(
        id: u32,
        name: impl Into<String>,
        tile_width: u16,
        tile_height: u16,
        depth: Depth,
    ) -> Result<Self> {
        if tile_width == 0 || tile_height == 0 {
            return Err(Error::Invalid("tileset tile size must be positive"));
        }
        if tile_width > crate::MAX_IMAGE_DIMENSION || tile_height > crate::MAX_IMAGE_DIMENSION {
            return Err(Error::ImageTooLarge);
        }
        Ok(Self {
            id,
            name: name.into(),
            flags: TILESET_FLAG_EMBEDDED | TILESET_FLAG_ZERO_EMPTY,
            base_index: 1,
            tile_width,
            tile_height,
            depth,
            external: None,
            tiles: vec![Tile::empty(tile_width, tile_height, depth)?],
            user_data: UserData::default(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        id: u32,
        name: impl Into<String>,
        flags: u32,
        base_index: i16,
        tile_width: u16,
        tile_height: u16,
        depth: Depth,
        external: Option<ExternalTileset>,
        tiles: Vec<Tile>,
    ) -> Result<Self> {
        if tile_width == 0 || tile_height == 0 {
            return Err(Error::Invalid("tileset tile size must be positive"));
        }
        if tile_width > crate::MAX_IMAGE_DIMENSION || tile_height > crate::MAX_IMAGE_DIMENSION {
            return Err(Error::ImageTooLarge);
        }
        if flags & !TILESET_KNOWN_FLAGS != 0 {
            return Err(Error::Invalid("unsupported tileset flags"));
        }
        if (flags & TILESET_FLAG_EXTERNAL != 0) != external.is_some() {
            return Err(Error::Invalid(
                "tileset external flag disagrees with external reference",
            ));
        }
        let embedded = flags & TILESET_FLAG_EMBEDDED != 0;
        for tile in &tiles {
            match tile.image() {
                Some(img) => {
                    if img.width() != tile_width || img.height() != tile_height {
                        return Err(Error::Invalid("tile dimensions differ from tileset"));
                    }
                    if img.depth() != depth {
                        return Err(Error::Invalid("tile depth differs from tileset"));
                    }
                }
                None if embedded => {
                    return Err(Error::Invalid(
                        "embedded tileset requires pixel data on every tile",
                    ));
                }
                None => {}
            }
        }
        Ok(Self {
            id,
            name: name.into(),
            flags,
            base_index,
            tile_width,
            tile_height,
            depth,
            external,
            tiles,
            user_data: UserData::default(),
        })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn set_id(&mut self, id: u32) {
        self.id = id;
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    pub fn flags(&self) -> u32 {
        self.flags
    }

    pub fn set_flags(&mut self, flags: u32) -> Result<()> {
        if flags & !TILESET_KNOWN_FLAGS != 0 {
            return Err(Error::Invalid("unsupported tileset flags"));
        }
        if (flags & TILESET_FLAG_EXTERNAL != 0) != self.external.is_some() {
            return Err(Error::Invalid(
                "tileset external flag disagrees with external reference",
            ));
        }
        if flags & TILESET_FLAG_EMBEDDED != 0
            && self.tiles.iter().any(|tile| tile.image().is_none())
        {
            return Err(Error::Invalid(
                "embedded tileset requires pixel data on every tile",
            ));
        }
        self.flags = flags;
        Ok(())
    }

    pub fn base_index(&self) -> i16 {
        self.base_index
    }

    pub fn set_base_index(&mut self, base_index: i16) {
        self.base_index = base_index;
    }

    /// User-facing tile number for `tile_id`. Tile `0` is empty and has no number.
    pub fn display_index(&self, tile_id: u32) -> Option<i64> {
        if tile_id == 0 {
            None
        } else {
            Some(i64::from(tile_id) - 1 + i64::from(self.base_index))
        }
    }

    pub fn tile_width(&self) -> u16 {
        self.tile_width
    }

    pub fn tile_height(&self) -> u16 {
        self.tile_height
    }

    pub fn depth(&self) -> Depth {
        self.depth
    }

    pub fn external(&self) -> Option<ExternalTileset> {
        self.external
    }

    pub fn set_external(&mut self, external: Option<ExternalTileset>) {
        self.external = external;
        if external.is_some() {
            self.flags |= TILESET_FLAG_EXTERNAL;
        } else {
            self.flags &= !TILESET_FLAG_EXTERNAL;
        }
    }

    pub fn tiles(&self) -> &[Tile] {
        &self.tiles
    }

    pub fn tile(&self, index: usize) -> Option<&Tile> {
        self.tiles.get(index)
    }

    pub fn tile_mut(&mut self, index: usize) -> Option<&mut Tile> {
        self.tiles.get_mut(index)
    }

    pub fn push_tile(&mut self, image: Image) -> Result<u32> {
        if image.width() != self.tile_width || image.height() != self.tile_height {
            return Err(Error::Invalid("tile dimensions differ from tileset"));
        }
        if image.depth() != self.depth {
            return Err(Error::Invalid("tile depth differs from tileset"));
        }
        let id = u32::try_from(self.tiles.len())
            .map_err(|_| Error::Invalid("tileset exceeds maximum tile count"))?;
        self.tiles.push(Tile::new(image));
        Ok(id)
    }

    pub fn set_tile_user_data(&mut self, index: usize, user_data: UserData) -> Result<()> {
        let tile = self
            .tiles
            .get_mut(index)
            .ok_or(Error::Invalid("missing tile in tileset"))?;
        tile.set_user_data(user_data);
        Ok(())
    }

    pub fn user_data(&self) -> &UserData {
        &self.user_data
    }

    pub fn user_data_mut(&mut self) -> &mut UserData {
        &mut self.user_data
    }

    pub fn set_user_data(&mut self, user_data: UserData) {
        self.user_data = user_data;
    }

    pub(crate) fn replace_converted_images(
        &mut self,
        depth: Depth,
        images: Vec<Option<Image>>,
    ) -> Result<()> {
        if images.len() != self.tiles.len() {
            return Err(Error::Invalid("converted tile count differs from tileset"));
        }
        let embedded = self.flags & TILESET_FLAG_EMBEDDED != 0;
        for image in &images {
            match image {
                Some(img) => {
                    if img.width() != self.tile_width || img.height() != self.tile_height {
                        return Err(Error::Invalid("tile dimensions differ from tileset"));
                    }
                    if img.depth() != depth {
                        return Err(Error::Invalid("tile depth differs from tileset"));
                    }
                }
                None if embedded => {
                    return Err(Error::Invalid(
                        "embedded tileset requires pixel data on every tile",
                    ));
                }
                None => {}
            }
        }
        self.depth = depth;
        for (tile, image) in self.tiles.iter_mut().zip(images) {
            tile.image = image;
        }
        Ok(())
    }

    /// Finds the first non-empty tile matching `target` (unflipped first, then enabled flips).
    pub(crate) fn find_matching_entry(
        &self,
        target: &Image,
        masks: TileMasks,
    ) -> Option<TileEntry> {
        if target.width() != self.tile_width
            || target.height() != self.tile_height
            || target.depth() != self.depth
        {
            return None;
        }
        let match_x = self.flags & TILESET_FLAG_MATCH_X != 0;
        let match_y = self.flags & TILESET_FLAG_MATCH_Y != 0;
        let match_d =
            self.flags & TILESET_FLAG_MATCH_DIAG != 0 && self.tile_width == self.tile_height;

        let mut flips = Vec::with_capacity(8);
        flips.push((false, false, false));
        if match_x {
            flips.push((true, false, false));
        }
        if match_y {
            flips.push((false, true, false));
        }
        if match_d {
            flips.push((false, false, true));
        }
        if match_x && match_y {
            flips.push((true, true, false));
        }
        if match_x && match_d {
            flips.push((true, false, true));
        }
        if match_y && match_d {
            flips.push((false, true, true));
        }
        if match_x && match_y && match_d {
            flips.push((true, true, true));
        }

        for &(fx, fy, fd) in &flips {
            for (id, tile) in self.tiles.iter().enumerate().skip(1) {
                let Some(tile_img) = tile.image() else {
                    continue;
                };
                let entry = TileEntry::new(id as u32, fx, fy, fd);
                if masks.encode_word(entry).is_err() {
                    continue;
                }
                if tile_matches_image(tile_img, entry, target) {
                    return Some(entry);
                }
            }
        }
        None
    }

    /// Removes tiles where `used[id]` is false (keeping index 0) and returns old->new ID mapping.
    pub(crate) fn retain_used(&mut self, used: &[bool]) -> Vec<u32> {
        let mut remap = vec![0_u32; self.tiles.len()];
        let mut next_id = 1_u32;
        let mut kept = Vec::with_capacity(self.tiles.len());
        let old_tiles = std::mem::take(&mut self.tiles);
        for (idx, tile) in old_tiles.into_iter().enumerate() {
            if idx == 0 {
                kept.push(tile);
            } else if used.get(idx).copied().unwrap_or(false) {
                remap[idx] = next_id;
                next_id += 1;
                kept.push(tile);
            }
        }
        self.tiles = kept;
        remap
    }
}

/// Decoded tile cell with tile ID and flip flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileEntry {
    id: u32,
    flip_x: bool,
    flip_y: bool,
    flip_d: bool,
}

impl TileEntry {
    pub const EMPTY: Self = Self {
        id: 0,
        flip_x: false,
        flip_y: false,
        flip_d: false,
    };

    pub const fn new(id: u32, flip_x: bool, flip_y: bool, flip_d: bool) -> Self {
        Self {
            id,
            flip_x,
            flip_y,
            flip_d,
        }
    }

    pub const fn id(self) -> u32 {
        self.id
    }

    pub const fn flip_x(self) -> bool {
        self.flip_x
    }

    pub const fn flip_y(self) -> bool {
        self.flip_y
    }

    pub const fn flip_d(self) -> bool {
        self.flip_d
    }

    pub const fn is_empty(self) -> bool {
        self.id == 0
    }
}

/// Bitfield layout for encoding and decoding ASE tilemap words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileMasks {
    bits_per_tile: u16,
    id: u32,
    x: u32,
    y: u32,
    d: u32,
}

impl Default for TileMasks {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl TileMasks {
    pub const DEFAULT: Self = Self {
        bits_per_tile: 32,
        id: 0x1fff_ffff,
        x: 0x2000_0000,
        y: 0x4000_0000,
        d: 0x8000_0000,
    };

    pub const fn new(bits_per_tile: u16, id: u32, x: u32, y: u32, d: u32) -> Result<Self> {
        let valid_bits = match bits_per_tile {
            8 => 0xff,
            16 => 0xffff,
            32 => u32::MAX,
            _ => return Err(Error::Invalid("unsupported ASE bits per tile")),
        };
        if (id | x | y | d) & !valid_bits != 0 {
            return Err(Error::Invalid("ASE tile mask exceeds bits per tile"));
        }
        if (id & (x | y | d)) != 0 || (x & (y | d)) != 0 || (y & d) != 0 {
            return Err(Error::Invalid("ASE tile masks overlap"));
        }
        Ok(Self {
            bits_per_tile,
            id,
            x,
            y,
            d,
        })
    }

    pub const fn bits_per_tile(self) -> u16 {
        self.bits_per_tile
    }

    pub const fn id_mask(self) -> u32 {
        self.id
    }

    pub const fn x_mask(self) -> u32 {
        self.x
    }

    pub const fn y_mask(self) -> u32 {
        self.y
    }

    pub const fn d_mask(self) -> u32 {
        self.d
    }

    pub fn decode_word(self, word: u32) -> TileEntry {
        let id = if self.id == 0 {
            0
        } else {
            (word & self.id) >> self.id.trailing_zeros()
        };
        TileEntry {
            id,
            flip_x: self.x != 0 && (word & self.x) != 0,
            flip_y: self.y != 0 && (word & self.y) != 0,
            flip_d: self.d != 0 && (word & self.d) != 0,
        }
    }

    pub fn encode_word(self, entry: TileEntry) -> Result<u32> {
        let mut word = if entry.id == 0 {
            0
        } else {
            if self.id == 0 {
                return Err(Error::Invalid("tile ID mask cannot store non-zero ID"));
            }
            let shift = self.id.trailing_zeros();
            let shifted = entry
                .id
                .checked_shl(shift)
                .ok_or(Error::Invalid("tile ID exceeds mask"))?;
            if shifted & !self.id != 0 {
                return Err(Error::Invalid("tile ID exceeds mask"));
            }
            shifted
        };
        if entry.flip_x {
            if self.x == 0 {
                return Err(Error::Invalid("tile X flip mask is absent"));
            }
            word |= self.x;
        }
        if entry.flip_y {
            if self.y == 0 {
                return Err(Error::Invalid("tile Y flip mask is absent"));
            }
            word |= self.y;
        }
        if entry.flip_d {
            if self.d == 0 {
                return Err(Error::Invalid("tile diagonal flip mask is absent"));
            }
            word |= self.d;
        }
        Ok(word)
    }
}

/// Grid of tile references stored inside a tilemap cel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tilemap {
    width: u16,
    height: u16,
    masks: TileMasks,
    tiles: Vec<TileEntry>,
}

impl Tilemap {
    pub fn new(width: u16, height: u16, tiles: Vec<TileEntry>) -> Result<Self> {
        Self::with_masks(width, height, TileMasks::DEFAULT, tiles)
    }

    pub fn with_masks(
        width: u16,
        height: u16,
        masks: TileMasks,
        tiles: Vec<TileEntry>,
    ) -> Result<Self> {
        if tiles.len() != usize::from(width) * usize::from(height) {
            return Err(Error::Invalid(
                "tilemap grid size disagrees with dimensions",
            ));
        }
        for &entry in &tiles {
            masks.encode_word(entry)?;
        }
        Ok(Self {
            width,
            height,
            masks,
            tiles,
        })
    }

    pub const fn width(&self) -> u16 {
        self.width
    }

    pub const fn height(&self) -> u16 {
        self.height
    }

    pub const fn masks(&self) -> TileMasks {
        self.masks
    }

    pub fn tiles(&self) -> &[TileEntry] {
        &self.tiles
    }

    pub fn get(&self, x: u16, y: u16) -> Option<TileEntry> {
        if x < self.width && y < self.height {
            Some(self.tiles[usize::from(y) * usize::from(self.width) + usize::from(x)])
        } else {
            None
        }
    }

    pub fn set(&mut self, x: u16, y: u16, entry: TileEntry) -> Result<()> {
        if x >= self.width || y >= self.height {
            return Err(Error::Invalid("tilemap coordinate out of bounds"));
        }
        self.masks.encode_word(entry)?;
        let index = usize::from(y) * usize::from(self.width) + usize::from(x);
        self.tiles[index] = entry;
        Ok(())
    }

    pub fn grow(
        &mut self,
        add_left: u16,
        add_top: u16,
        new_width: u16,
        new_height: u16,
    ) -> Result<()> {
        let min_w = self
            .width
            .checked_add(add_left)
            .ok_or(Error::ImageTooLarge)?;
        let min_h = self
            .height
            .checked_add(add_top)
            .ok_or(Error::ImageTooLarge)?;
        if new_width < min_w || new_height < min_h {
            return Err(Error::Invalid("tilemap grow dimensions are too small"));
        }
        let len = usize::from(new_width)
            .checked_mul(usize::from(new_height))
            .ok_or(Error::ImageTooLarge)?;
        if len == self.tiles.len() && add_left == 0 && add_top == 0 {
            return Ok(());
        }
        let mut tiles = vec![TileEntry::EMPTY; len];
        for y in 0..self.height {
            let src_row = usize::from(y) * usize::from(self.width);
            let dst_row = usize::from(y + add_top) * usize::from(new_width) + usize::from(add_left);
            tiles[dst_row..dst_row + usize::from(self.width)]
                .copy_from_slice(&self.tiles[src_row..src_row + usize::from(self.width)]);
        }
        self.width = new_width;
        self.height = new_height;
        self.tiles = tiles;
        Ok(())
    }

    pub fn crop(&mut self, left: u16, top: u16, new_width: u16, new_height: u16) -> Result<()> {
        if new_width == 0 || new_height == 0 {
            return Err(Error::Invalid("tilemap crop dimensions must be positive"));
        }
        let right = left.checked_add(new_width).ok_or(Error::ImageTooLarge)?;
        let bottom = top.checked_add(new_height).ok_or(Error::ImageTooLarge)?;
        if right > self.width || bottom > self.height {
            return Err(Error::Invalid("tilemap crop exceeds dimensions"));
        }
        if left == 0 && top == 0 && new_width == self.width && new_height == self.height {
            return Ok(());
        }
        let mut tiles =
            Vec::with_capacity(usize::from(new_width).saturating_mul(usize::from(new_height)));
        for y in top..bottom {
            let row = usize::from(y) * usize::from(self.width) + usize::from(left);
            tiles.extend_from_slice(&self.tiles[row..row + usize::from(new_width)]);
        }
        self.width = new_width;
        self.height = new_height;
        self.tiles = tiles;
        Ok(())
    }

    pub(crate) fn remap_ids(&mut self, remap: &[u32]) -> Result<bool> {
        let mut changed = false;
        for entry in &mut self.tiles {
            if entry.is_empty() {
                continue;
            }
            let Some(&new_id) = remap.get(entry.id() as usize) else {
                continue;
            };
            if new_id != entry.id() {
                let updated =
                    TileEntry::new(new_id, entry.flip_x(), entry.flip_y(), entry.flip_d());
                self.masks.encode_word(updated)?;
                *entry = updated;
                changed = true;
            }
        }
        Ok(changed)
    }
}

fn tile_matches_image(tile: &Image, entry: TileEntry, target: &Image) -> bool {
    let w = target.width();
    let h = target.height();
    for dy in 0..h {
        for dx in 0..w {
            let Some((sx, sy)) = orient_tile_coords(w, h, entry, dx, dy) else {
                return false;
            };
            if tile.pixel(sx, sy) != target.pixel(dx, dy) {
                return false;
            }
        }
    }
    true
}

pub(crate) fn is_empty_tile_bytes(bytes: &[u8], depth: Depth, transparent: u8) -> bool {
    match depth {
        Depth::Rgba => bytes.chunks_exact(4).all(|px| px[3] == 0),
        Depth::Grayscale => bytes.chunks_exact(2).all(|px| px[1] == 0),
        Depth::Indexed => bytes.iter().all(|&b| b == transparent),
    }
}

/// Maps a cell-local displayed coordinate `(dx, dy)` to the underlying tile
/// image pixel `(sx, sy)` according to the entry's flip flags.
pub(crate) fn orient_tile_coords(
    width: u16,
    height: u16,
    entry: TileEntry,
    dx: u16,
    dy: u16,
) -> Option<(u16, u16)> {
    let mut sx = if entry.flip_x() {
        width.checked_sub(1)?.checked_sub(dx)?
    } else {
        dx
    };
    let mut sy = if entry.flip_y() {
        height.checked_sub(1)?.checked_sub(dy)?
    } else {
        dy
    };
    if entry.flip_d() {
        std::mem::swap(&mut sx, &mut sy);
    }
    (sx < width && sy < height).then_some((sx, sy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_index_changes_only_display_number() {
        let mut tileset = Tileset::new(0, "Ground", 4, 4, Depth::Rgba).unwrap();
        let tile = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
        let id = tileset.push_tile(tile).unwrap();
        assert_eq!(id, 1);
        assert_eq!(tileset.display_index(0), None);
        assert_eq!(tileset.display_index(1), Some(1));

        tileset.set_base_index(0);
        assert_eq!(tileset.display_index(0), None);
        assert_eq!(tileset.display_index(1), Some(0));
        assert_eq!(tileset.tiles().len(), 2);
    }
}
