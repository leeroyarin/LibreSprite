// SPDX-License-Identifier: GPL-2.0-only

#![forbid(unsafe_code)]

mod blend;
pub mod brush;
pub mod color_profile;
pub mod convert;
pub mod external_files;
pub mod fixmath;
pub mod floodfill;
mod image;
pub mod ink;
pub mod mask;
mod model;
pub mod playback;
pub mod quantize;
mod range;
mod render;
pub mod resize;
pub mod rotate;
pub mod slice;
pub mod smart_object;
mod tile;
pub mod tileset;
pub mod user_data;

pub use brush::{Brush, BrushTransform, BrushType, Freehand, FreehandAlgorithm};
pub use color_profile::{ColorProfile, ColorProfileKind, RenderingIntent};
pub use external_files::{ExternalFile, ExternalFiles, ExternalKind};
pub use image::{Depth, Image, MAX_IMAGE_BYTES, MAX_IMAGE_DIMENSION, Rect, Rgba};
pub use ink::{Ink, InkPaint, InkType, TiledMode};
pub use mask::{Mask, Modification, Selection, SelectionMode};
pub use model::{
    BlendMode, Cel, CelData, CelExtra, Frame, Layer, LayerFlag, LayerFlags, LayerId, PaletteEntry,
    Tag, TagDirection, UnknownChunk,
};
pub use playback::{PlaybackIter, PlaybackMode, TagPlayer, tag_frames};
pub use range::{
    CelRange, CelRef, CelTarget, GroupExpansion, LayerState, LinkedCels, PickMode, RangeKind,
    RangePick,
};
pub use render::{PreviewPass, PreviewScope, RenderPreviews};
pub use slice::{Slice, SliceBounds, SliceCenter, SliceKey, SlicePivot};
pub use smart_object::SmartObject;
pub use tileset::{
    ExternalTileset, TILESET_FLAG_EMBEDDED, TILESET_FLAG_EXTERNAL, TILESET_FLAG_MATCH_DIAG,
    TILESET_FLAG_MATCH_X, TILESET_FLAG_MATCH_Y, TILESET_FLAG_ZERO_EMPTY, TILESET_KNOWN_FLAGS, Tile,
    TileEntry, TileMasks, Tilemap, Tileset,
};
pub use user_data::{
    MAX_PROPERTY_DEPTH, PropertyMap, PropertyMaps, PropertyPoint, PropertyRect, PropertySize,
    PropertyType, PropertyValue, UserData,
};

use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid sprite: {0}")]
    Invalid(&'static str),
    #[error("image is too large")]
    ImageTooLarge,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRatio {
    width: u8,
    height: u8,
}

impl PixelRatio {
    pub const SQUARE: Self = Self {
        width: 1,
        height: 1,
    };

    pub const fn new(width: u8, height: u8) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::Invalid("pixel ratio must be positive"));
        }
        Ok(Self { width, height })
    }

    pub const fn width(self) -> u8 {
        self.width
    }

    pub const fn height(self) -> u8 {
        self.height
    }

    pub const fn as_array(self) -> [u8; 2] {
        [self.width, self.height]
    }
}

impl Default for PixelRatio {
    fn default() -> Self {
        Self::SQUARE
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteGrid {
    x: i32,
    y: i32,
    width: u16,
    height: u16,
}

impl SpriteGrid {
    pub const DEFAULT_SIZE: u16 = 16;
    pub const NONE: Self = Self {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };

    pub const fn new(x: i32, y: i32, width: u16, height: u16) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn x(self) -> i32 {
        self.x
    }

    pub const fn y(self) -> i32 {
        self.y
    }

    pub const fn width(self) -> u16 {
        self.width
    }

    pub const fn height(self) -> u16 {
        self.height
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

impl Default for SpriteGrid {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: Self::DEFAULT_SIZE,
            height: Self::DEFAULT_SIZE,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sprite {
    pub width: u16,
    pub height: u16,
    pub depth: Depth,
    pub transparent: u8,
    pixel_ratio: PixelRatio,
    grid: SpriteGrid,
    pub layer_opacity_valid: bool,
    pub group_opacity_valid: bool,
    pub user_data: UserData,
    layers: Vec<Layer>,
    next_layer: u32,
    frames: Vec<Frame>,
    pub palettes: BTreeMap<u16, Vec<PaletteEntry>>,
    tags: Vec<Tag>,
    slices: Vec<Slice>,
    tilesets: Vec<Tileset>,
    selection: Selection,
    color_profile: Option<ColorProfile>,
    external_files: ExternalFiles,
    layer_uuids: bool,
}

impl Sprite {
    pub fn blank(width: u16, height: u16, depth: Depth) -> Result<Self> {
        let mut sprite = Self::empty(width, height, depth)?;
        sprite.add_image_layer()?;
        sprite.append_frame(100)?;
        Ok(sprite)
    }

    /// Creates a sprite without layers or frames for incremental decoding.
    pub fn empty(width: u16, height: u16, depth: Depth) -> Result<Self> {
        image::buffer_len(width, height, depth)?;
        Ok(Self {
            width,
            height,
            depth,
            transparent: 0,
            pixel_ratio: PixelRatio::SQUARE,
            grid: SpriteGrid::default(),
            layer_opacity_valid: true,
            group_opacity_valid: true,
            user_data: UserData::default(),
            layers: Vec::new(),
            next_layer: 1,
            frames: Vec::new(),
            palettes: BTreeMap::new(),
            tags: Vec::new(),
            slices: Vec::new(),
            tilesets: Vec::new(),
            selection: Selection::default(),
            color_profile: None,
            external_files: ExternalFiles::default(),
            layer_uuids: false,
        })
    }

    /// The selection, which undo and redo restore with the pixels.
    pub fn selection(&self) -> &Selection {
        &self.selection
    }

    pub fn set_selection(&mut self, selection: Selection) {
        self.selection = selection;
    }

    pub fn color_profile(&self) -> Option<&ColorProfile> {
        self.color_profile.as_ref()
    }

    pub fn set_color_profile(&mut self, profile: Option<ColorProfile>) {
        self.color_profile = profile;
    }

    /// The files and extensions the sprite refers to by number.
    pub fn external_files(&self) -> &ExternalFiles {
        &self.external_files
    }

    pub fn external_files_mut(&mut self) -> &mut ExternalFiles {
        &mut self.external_files
    }

    /// Whether every layer is saved with a UUID.
    pub fn layer_uuids(&self) -> bool {
        self.layer_uuids
    }

    pub fn set_layer_uuids(&mut self, enabled: bool) {
        self.layer_uuids = enabled;
    }

    pub fn pixel_ratio(&self) -> PixelRatio {
        self.pixel_ratio
    }

    pub fn set_pixel_ratio(&mut self, ratio: PixelRatio) {
        self.pixel_ratio = ratio;
    }

    pub fn grid(&self) -> SpriteGrid {
        self.grid
    }

    pub fn set_grid(&mut self, grid: SpriteGrid) {
        self.grid = grid;
    }

    pub fn from_image(image: Image) -> Result<Self> {
        let mut sprite = Self::blank(image.width(), image.height(), image.depth())?;
        sprite.set_cel(0, sprite.layers[0].id(), Cel::image(image))?;
        Ok(sprite)
    }

    pub fn palette(&self, frame: u16) -> &[PaletteEntry] {
        self.palettes
            .range(..=frame)
            .next_back()
            .map_or(&[], |(_, entries)| entries)
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn layer_id_at(&self, index: usize) -> Option<LayerId> {
        self.layers.get(index).map(Layer::id)
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id() == id)
    }

    pub fn edit_layer(&mut self, id: LayerId, edit: impl FnOnce(&mut Layer)) -> Result<()> {
        let stored = self
            .layers
            .iter_mut()
            .find(|layer| layer.id() == id)
            .ok_or(Error::Invalid("missing layer"))?;
        let mut updated = stored.clone();
        edit(&mut updated);
        if (
            updated.id(),
            updated.is_group(),
            updated.is_tilemap(),
            updated.level(),
        ) != (id, stored.is_group(), stored.is_tilemap(), stored.level())
        {
            return Err(Error::Invalid(
                "layer metadata edit changed its identity or hierarchy",
            ));
        }
        *stored = updated;
        Ok(())
    }

    pub fn set_layer_visible(&mut self, id: LayerId, visible: bool) -> Result<bool> {
        let layer = self
            .layers
            .iter_mut()
            .find(|layer| layer.id() == id)
            .ok_or(Error::Invalid("missing layer"))?;
        let changed = layer.visible() != visible;
        layer.set_visible(visible);
        Ok(changed)
    }

    pub fn show_all_layers(&mut self) -> bool {
        let mut changed = false;
        for layer in &mut self.layers {
            changed |= !layer.visible();
            layer.set_visible(true);
        }
        changed
    }

    pub fn add_layer(&mut self, mut layer: Layer, level: u16) -> Result<LayerId> {
        let level_limit = self.layers.last().map_or(0, |layer| {
            layer.level().saturating_add(u16::from(layer.is_group()))
        });
        if level > level_limit {
            return Err(Error::Invalid("invalid layer hierarchy"));
        }
        let id = LayerId(self.next_layer);
        self.next_layer = self
            .next_layer
            .checked_add(1)
            .ok_or(Error::Invalid("too many layers"))?;
        layer.id = id;
        layer.set_level(level);
        self.layers.push(layer);
        Ok(id)
    }

    pub fn remove_layer(&mut self, id: LayerId) -> Result<()> {
        let start = self.layer_position(id)?;
        let end = self.layer_subtree_end(start);
        for layer in self.layers.drain(start..end) {
            for frame in &mut self.frames {
                frame.cels.remove(&layer.id());
                frame.cel_extras.remove(&layer.id());
            }
        }
        Ok(())
    }

    /// Moves a layer, with its descendants, before a sibling or to the end of its parent.
    pub fn move_layer_before(&mut self, id: LayerId, before: Option<LayerId>) -> Result<bool> {
        let start = self.layer_position(id)?;
        let end = self.layer_subtree_end(start);
        let parent = self.layer_parent(start);
        let target = if let Some(before) = before {
            let target = self.layer_position(before)?;
            if self.layer_parent(target) != parent {
                return Err(Error::Invalid("layers must have the same parent"));
            }
            target
        } else {
            parent.map_or(self.layers.len(), |parent| self.layer_subtree_end(parent))
        };
        if target == start || target == end {
            return Ok(false);
        }
        if target < start {
            self.layers[target..end].rotate_right(end - start);
        } else {
            self.layers[start..target].rotate_left(end - start);
        }
        Ok(true)
    }

    fn layer_position(&self, id: LayerId) -> Result<usize> {
        self.layers
            .iter()
            .position(|layer| layer.id() == id)
            .ok_or(Error::Invalid("missing layer"))
    }

    fn layer_subtree_end(&self, at: usize) -> usize {
        let level = self.layers[at].level();
        self.layers[at + 1..]
            .iter()
            .position(|layer| layer.level() <= level)
            .map_or(self.layers.len(), |end| at + 1 + end)
    }

    fn layer_parent(&self, at: usize) -> Option<usize> {
        let level = self.layers[at].level().checked_sub(1)?;
        self.layers[..at]
            .iter()
            .rposition(|layer| layer.is_group() && layer.level() == level)
    }

    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    pub fn frame(&self, frame: u16) -> Option<&Frame> {
        self.frames.get(usize::from(frame))
    }

    pub fn append_frame(&mut self, duration: u16) -> Result<u16> {
        let frame = u16::try_from(self.frames.len())
            .ok()
            .filter(|&index| index < u16::MAX)
            .ok_or(Error::Invalid("too many frames"))?;
        self.frames.push(Frame::with_duration(duration));
        Ok(frame)
    }

    pub fn set_frame_duration(&mut self, frame: u16, duration: u16) -> Result<bool> {
        let frame = self
            .frames
            .get_mut(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?;
        if frame.duration == duration {
            return Ok(false);
        }
        frame.duration = duration;
        Ok(true)
    }

    pub fn cel(&self, frame: u16, layer: LayerId) -> Option<&Cel> {
        self.frame(frame)?.cel(layer)
    }

    pub fn set_cel(&mut self, frame: u16, layer: LayerId, cel: Cel) -> Result<Option<Cel>> {
        let Some(target_layer) = self.layer(layer) else {
            return Err(Error::Invalid("cel refers to a missing image layer"));
        };
        if target_layer.is_group() {
            return Err(Error::Invalid("cel refers to a missing image layer"));
        }
        let is_tilemap = target_layer.is_tilemap();
        match &cel.data {
            CelData::Pixels(image) => {
                if is_tilemap {
                    return Err(Error::Invalid(
                        "image cel cannot be placed on a tilemap layer",
                    ));
                }
                if image.depth() != self.depth {
                    return Err(Error::Invalid("cel depth differs from the sprite depth"));
                }
            }
            CelData::Tilemap(_) => {
                if !is_tilemap {
                    return Err(Error::Invalid("tilemap cel requires a tilemap layer"));
                }
            }
            CelData::Link(to) => {
                let valid = *to < frame
                    && if is_tilemap {
                        self.tilemap(*to, layer).is_some()
                    } else {
                        self.image(*to, layer).is_some()
                    };
                if !valid {
                    return Err(Error::Invalid("cel refers to a missing linked image"));
                }
            }
        }
        let destination = self
            .frames
            .get_mut(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?;
        destination.cel_extras.remove(&layer);
        Ok(destination.cels.insert(layer, cel))
    }

    pub fn set_cel_user_data(&mut self, frame: u16, layer: LayerId, data: UserData) -> Result<()> {
        let cel = self
            .frames
            .get_mut(usize::from(frame))
            .and_then(|frame| frame.cels.get_mut(&layer))
            .ok_or(Error::Invalid("missing cel"))?;
        cel.user_data = data;
        Ok(())
    }

    pub fn cel_extra(&self, frame: u16, layer: LayerId) -> Option<&CelExtra> {
        self.frame(frame)?.cel_extra(layer)
    }

    pub fn set_cel_extra(
        &mut self,
        frame: u16,
        layer: LayerId,
        extra: Option<CelExtra>,
    ) -> Result<()> {
        let frame = self
            .frames
            .get_mut(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?;
        if !frame.cels.contains_key(&layer) {
            return Err(Error::Invalid("missing cel"));
        }
        match extra {
            Some(extra) => {
                frame.cel_extras.insert(layer, extra);
            }
            None => {
                frame.cel_extras.remove(&layer);
            }
        }
        Ok(())
    }

    pub fn unknown_chunks(&self, frame: u16) -> &[UnknownChunk] {
        self.frame(frame).map_or(&[], Frame::unknown_chunks)
    }

    pub fn add_unknown_chunk(&mut self, frame: u16, chunk: UnknownChunk) -> Result<()> {
        let frame = self
            .frames
            .get_mut(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?;
        frame.unknown_chunks.push(chunk);
        Ok(())
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn add_tag(&mut self, tag: Tag) -> Result<()> {
        if usize::from(tag.to()) >= self.frames.len() {
            return Err(Error::Invalid("tag refers to a missing frame"));
        }
        self.tags.push(tag);
        Ok(())
    }

    pub fn slices(&self) -> &[Slice] {
        &self.slices
    }

    pub fn add_slice(&mut self, slice: Slice) {
        self.slices.push(slice);
    }

    pub fn edit_slice<R>(&mut self, index: usize, edit: impl FnOnce(&mut Slice) -> R) -> Result<R> {
        let slice = self
            .slices
            .get_mut(index)
            .ok_or(Error::Invalid("missing slice"))?;
        Ok(edit(slice))
    }

    pub fn remove_slice(&mut self, index: usize) -> Result<Slice> {
        if index >= self.slices.len() {
            return Err(Error::Invalid("missing slice"));
        }
        Ok(self.slices.remove(index))
    }

    pub fn set_slice_user_data(&mut self, index: usize, user_data: UserData) -> Result<()> {
        self.edit_slice(index, |slice| slice.set_user_data(user_data))
    }

    pub fn tilesets(&self) -> &[Tileset] {
        &self.tilesets
    }

    pub fn tileset(&self, index: usize) -> Option<&Tileset> {
        self.tilesets.get(index)
    }

    pub fn layer_tileset_index(&self, layer: &Layer) -> Option<usize> {
        let index = layer.tileset()?;
        if let Some(pos) = usize::try_from(index)
            .ok()
            .filter(|&pos| pos < self.tilesets.len())
        {
            Some(pos)
        } else {
            self.tilesets.iter().position(|ts| ts.id() == index)
        }
    }

    pub fn layer_tileset(&self, layer: &Layer) -> Option<&Tileset> {
        self.tilesets.get(self.layer_tileset_index(layer)?)
    }

    pub fn add_tileset(&mut self, tileset: Tileset) -> Result<usize> {
        if tileset.depth() != self.depth {
            return Err(Error::Invalid(
                "tileset depth differs from the sprite depth",
            ));
        }
        let index = self.tilesets.len();
        self.tilesets.push(tileset);
        Ok(index)
    }

    pub fn edit_tileset<R>(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut Tileset) -> R,
    ) -> Result<R> {
        let tileset = self
            .tilesets
            .get_mut(index)
            .ok_or(Error::Invalid("missing tileset"))?;
        Ok(edit(tileset))
    }

    pub fn set_tileset_user_data(&mut self, index: usize, user_data: UserData) -> Result<()> {
        self.edit_tileset(index, |tileset| tileset.set_user_data(user_data))
    }

    pub fn set_tile_user_data(
        &mut self,
        tileset_index: usize,
        tile_index: usize,
        user_data: UserData,
    ) -> Result<()> {
        self.edit_tileset(tileset_index, |tileset| {
            tileset.set_tile_user_data(tile_index, user_data)
        })?
    }

    fn image_frame(&self, mut frame: u16, layer: LayerId) -> Option<u16> {
        loop {
            match &self.cel(frame, layer)?.data {
                CelData::Pixels(_) => return Some(frame),
                CelData::Tilemap(_) => return None,
                CelData::Link(previous) if *previous < frame => frame = *previous,
                CelData::Link(_) => return None,
            }
        }
    }

    pub fn image(&self, frame: u16, layer: LayerId) -> Option<&Image> {
        match &self.cel(self.image_frame(frame, layer)?, layer)?.data {
            CelData::Pixels(image) => Some(image),
            CelData::Tilemap(_) | CelData::Link(_) => None,
        }
    }

    fn tilemap_frame(&self, mut frame: u16, layer: LayerId) -> Option<u16> {
        loop {
            match &self.cel(frame, layer)?.data {
                CelData::Tilemap(_) => return Some(frame),
                CelData::Pixels(_) => return None,
                CelData::Link(previous) if *previous < frame => frame = *previous,
                CelData::Link(_) => return None,
            }
        }
    }

    /// Returns the frame holding the underlying pixel image or tilemap data for `(frame, layer)`.
    pub fn cel_source_frame(&self, frame: u16, layer: LayerId) -> Option<u16> {
        self.image_frame(frame, layer)
            .or_else(|| self.tilemap_frame(frame, layer))
    }

    pub fn tilemap(&self, frame: u16, layer: LayerId) -> Option<&Tilemap> {
        match &self.cel(self.tilemap_frame(frame, layer)?, layer)?.data {
            CelData::Tilemap(map) => Some(map),
            CelData::Pixels(_) | CelData::Link(_) => None,
        }
    }

    /// Resolves a canvas point `(x, y)` on a tilemap cel to `(tileset_index, tile_id, sx, sy)`.
    /// Returns `None` for empty cells (`tile_id == 0`), out-of-bounds points, or unmapped
    /// non-square diagonal-flipped corners.
    pub(crate) fn tilemap_pixel_target(
        &self,
        frame: u16,
        layer: LayerId,
        x: i32,
        y: i32,
    ) -> Option<(usize, usize, u16, u16)> {
        let layer_info = self.layer(layer)?;
        if !layer_info.is_tilemap() {
            return None;
        }
        let ts_index = self.layer_tileset_index(layer_info)?;
        let tileset = self.tileset(ts_index)?;
        let cel = self.cel(frame, layer)?;
        let tilemap = self.tilemap(frame, layer)?;
        let tw = i32::from(tileset.tile_width());
        let th = i32::from(tileset.tile_height());
        let rx = x - i32::from(cel.x);
        let ry = y - i32::from(cel.y);
        let tx = u16::try_from(rx.div_euclid(tw)).ok()?;
        let ty = u16::try_from(ry.div_euclid(th)).ok()?;
        let entry = tilemap.get(tx, ty)?;
        if entry.is_empty() {
            return None;
        }
        let tile_id = usize::try_from(entry.id()).ok()?;
        let tile = tileset.tile(tile_id)?;
        let (w, h) = tile
            .image()
            .map_or((tileset.tile_width(), tileset.tile_height()), |img| {
                (img.width(), img.height())
            });
        let lx = rx.rem_euclid(tw) as u16;
        let ly = ry.rem_euclid(th) as u16;
        let (sx, sy) = tileset::orient_tile_coords(w, h, entry, lx, ly)?;
        Some((ts_index, tile_id, sx, sy))
    }

    /// Reads the tile pixel shown at canvas `(x, y)` on a tilemap layer.
    pub fn tilemap_pixel(&self, frame: u16, layer: LayerId, x: i32, y: i32) -> Option<&[u8]> {
        let (ts_index, tile_id, sx, sy) = self.tilemap_pixel_target(frame, layer, x, y)?;
        self.tileset(ts_index)?
            .tile(tile_id)?
            .image()?
            .pixel(sx, sy)
    }

    /// Changes the linked source image only if the edit preserves its format.
    pub fn edit_image<E>(
        &mut self,
        frame: u16,
        layer: LayerId,
        edit: impl FnOnce(&mut Image) -> std::result::Result<(), E>,
    ) -> std::result::Result<bool, E> {
        let Some(root_frame) = self.image_frame(frame, layer) else {
            return Ok(false);
        };
        let Some(Cel {
            data: CelData::Pixels(image),
            ..
        }) = self.frames[usize::from(root_frame)].cels.get_mut(&layer)
        else {
            return Ok(false);
        };
        let old_size = (image.width(), image.height());
        let mut updated = image.clone();
        edit(&mut updated)?;
        if updated.depth() != image.depth() {
            return Ok(false);
        }
        let resized = (updated.width(), updated.height()) != old_size;
        *image = updated;
        if resized {
            for index in 0..self.frames.len() as u16 {
                if self.image_frame(index, layer) == Some(root_frame) {
                    self.frames[usize::from(index)].cel_extras.remove(&layer);
                }
            }
        }
        Ok(true)
    }

    pub fn effective_layer_opacity(&self, layer: &Layer) -> u8 {
        if layer.is_group() {
            if self.group_opacity_valid {
                layer.opacity()
            } else {
                255
            }
        } else if self.layer_opacity_valid && !layer.background() {
            layer.opacity()
        } else {
            255
        }
    }

    pub fn effective_layer_blend(&self, layer: &Layer) -> BlendMode {
        if layer.is_group() {
            if self.group_opacity_valid {
                layer.blend()
            } else {
                BlendMode::Normal
            }
        } else if layer.background() {
            BlendMode::Normal
        } else {
            layer.blend()
        }
    }

    /// Whether `id` and every ancestor group have [`LayerFlag::Visible`].
    pub fn layer_effectively_visible(&self, id: LayerId) -> bool {
        let Ok(mut at) = self.layer_position(id) else {
            return false;
        };
        loop {
            if !self.layers[at].visible() {
                return false;
            }
            let Some(parent) = self.layer_parent(at) else {
                return true;
            };
            at = parent;
        }
    }

    /// Whether `id` and every ancestor group have [`LayerFlag::Editable`].
    pub fn layer_effectively_editable(&self, id: LayerId) -> bool {
        let Ok(mut at) = self.layer_position(id) else {
            return false;
        };
        loop {
            if !self.layers[at].editable() {
                return false;
            }
            let Some(parent) = self.layer_parent(at) else {
                return true;
            };
            at = parent;
        }
    }

    pub fn visible_layers(&self, selected: Option<LayerId>, show_all: bool) -> Vec<bool> {
        self.visible_layers_with_reference(selected, show_all, false)
    }

    /// Resolves per-layer visibility for rendering, optionally including [`LayerFlag::Reference`]
    /// layers (used for interactive canvas preview and eyedropper, excluded from export/flatten).
    pub fn visible_layers_with_reference(
        &self,
        selected: Option<LayerId>,
        show_all: bool,
        include_reference: bool,
    ) -> Vec<bool> {
        let mut groups = Vec::new();
        let mut visible = Vec::with_capacity(self.layers.len());
        for layer in &self.layers {
            while groups
                .last()
                .is_some_and(|(level, _, _)| *level >= layer.level())
            {
                groups.pop();
            }
            let parent_visible = groups.last().is_none_or(|(_, visible, _)| *visible);
            let parent_selected = groups.last().is_some_and(|(_, _, selected)| *selected);
            let is_selected = selected == Some(layer.id());
            let in_selection = selected.is_none() || parent_selected || is_selected;
            let allowed = include_reference || !layer.is_reference();
            let is_visible = show_all || (parent_visible && layer.visible()) || is_selected;
            visible.push(allowed && in_selection && is_visible);
            if layer.is_group() {
                groups.push((layer.level(), is_visible, parent_selected || is_selected));
            }
        }
        visible
    }

    pub fn render_indexed(
        &self,
        frame: u16,
        layer: Option<LayerId>,
        show_all: bool,
    ) -> Result<Image> {
        if self.depth != Depth::Indexed {
            return Err(Error::Invalid("expected an indexed sprite"));
        }
        let mut output = Image::blank(self.width, self.height, Depth::Indexed, self.transparent)?;
        let cels = &self
            .frames
            .get(usize::from(frame))
            .ok_or(Error::Invalid("missing frame"))?
            .cels;
        let visible = self.visible_layers(layer, show_all);
        let mut draw_order: Vec<_> = self
            .layers
            .iter()
            .zip(visible)
            .enumerate()
            .filter_map(|(index, (layer, visible))| {
                if layer.is_group() || !visible {
                    return None;
                }
                Some((index, layer, cels.get(&layer.id())?))
            })
            .collect();
        draw_order.sort_by_key(|(index, _, cel)| (*index as i64 + i64::from(cel.z), cel.z));
        for (_, layer, cel) in draw_order {
            if layer.is_tilemap() {
                let tilemap = self
                    .tilemap(frame, layer.id())
                    .ok_or(Error::Invalid("missing linked cel"))?;
                let Some(tileset) = self.layer_tileset(layer) else {
                    continue;
                };
                let tw = i32::from(tileset.tile_width());
                let th = i32::from(tileset.tile_height());
                let ox = i32::from(cel.x);
                let oy = i32::from(cel.y);
                for ty in 0..tilemap.height() {
                    for tx in 0..tilemap.width() {
                        let Some(entry) = tilemap.get(tx, ty) else {
                            continue;
                        };
                        if entry.is_empty() {
                            continue;
                        }
                        let Some(tile_img) = usize::try_from(entry.id())
                            .ok()
                            .and_then(|idx| tileset.tile(idx))
                            .and_then(|tile| tile.image())
                        else {
                            continue;
                        };
                        if tile_img.depth() != Depth::Indexed {
                            return Err(Error::Invalid("tile depth differs from the sprite depth"));
                        }
                        let flipped;
                        let source = if entry.flip_x() || entry.flip_y() || entry.flip_d() {
                            flipped = render::orient_tile(tile_img, entry, self.transparent)?;
                            &flipped
                        } else {
                            tile_img
                        };
                        output.blit_indices(
                            source,
                            ox.saturating_add(i32::from(tx).saturating_mul(tw)),
                            oy.saturating_add(i32::from(ty).saturating_mul(th)),
                            self.transparent,
                            layer.background(),
                        );
                    }
                }
                continue;
            }
            let image = self
                .image(frame, layer.id())
                .ok_or(Error::Invalid("missing linked cel"))?;
            output.blit_indices(
                image,
                cel.x.into(),
                cel.y.into(),
                self.transparent,
                layer.background(),
            );
        }
        Ok(output)
    }

    pub fn scale(&mut self, factor: f64) -> Result<()> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err(Error::Invalid("scale must be finite and positive"));
        }
        let dimension = |value: u16| -> Result<u16> {
            let size = (f64::from(value) * factor).floor().max(1.0);
            if size > f64::from(MAX_IMAGE_DIMENSION) {
                return Err(Error::ImageTooLarge);
            }
            Ok(size as u16)
        };
        let mut scaled = self.clone();
        scaled.width = dimension(self.width)?;
        scaled.height = dimension(self.height)?;
        image::buffer_len(scaled.width, scaled.height, self.depth)?;
        for frame in &mut scaled.frames {
            frame.cel_extras.clear();
            for cel in frame.cels.values_mut() {
                cel.x = scale_coordinate(cel.x, factor)?;
                cel.y = scale_coordinate(cel.y, factor)?;
                if let CelData::Pixels(image) = &mut cel.data {
                    *image = image.resize(dimension(image.width())?, dimension(image.height())?)?;
                }
            }
        }
        *self = scaled;
        Ok(())
    }

    pub fn crop(&mut self, area: Rect) -> Result<()> {
        image::buffer_len(area.w, area.h, self.depth)?;
        let mut cropped = self.clone();
        cropped.width = area.w;
        cropped.height = area.h;
        for frame in &mut cropped.frames {
            frame.cel_extras.clear();
        }
        for cel in cropped
            .frames
            .iter_mut()
            .flat_map(|frame| frame.cels.values_mut())
        {
            cel.x = i16::try_from(
                i32::from(cel.x)
                    .checked_sub(area.x)
                    .ok_or(Error::ImageTooLarge)?,
            )
            .map_err(|_| Error::Invalid("crop moves a cel outside the ASE coordinate range"))?;
            cel.y = i16::try_from(
                i32::from(cel.y)
                    .checked_sub(area.y)
                    .ok_or(Error::ImageTooLarge)?,
            )
            .map_err(|_| Error::Invalid("crop moves a cel outside the ASE coordinate range"))?;
        }
        *self = cropped;
        Ok(())
    }
}

fn scale_coordinate(value: i16, factor: f64) -> Result<i16> {
    let scaled = (f64::from(value) * factor).trunc();
    if scaled < f64::from(i16::MIN) || scaled > f64::from(i16::MAX) {
        return Err(Error::Invalid(
            "scale moves a cel outside the ASE coordinate range",
        ));
    }
    Ok(scaled as i16)
}

/// Records an edit and shares all untouched pixel tiles between its states.
pub struct History<R> {
    pub sprite: Sprite,
    undo: Vec<(Sprite, R)>,
    redo: Vec<(Sprite, R)>,
}

impl<R> History<R> {
    pub fn new(sprite: Sprite) -> Self {
        Self {
            sprite,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn record(&mut self, before: Sprite, region: R) -> bool {
        if before == self.sprite {
            return false;
        }
        const LIMIT: usize = 64;
        if self.undo.len() == LIMIT {
            self.undo.remove(0);
        }
        self.undo.push((before, region));
        self.redo.clear();
        true
    }

    pub fn undo(&mut self) -> Option<&R> {
        let (before, region) = self.undo.pop()?;
        self.redo
            .push((std::mem::replace(&mut self.sprite, before), region));
        self.redo.last().map(|(_, region)| region)
    }

    pub fn redo(&mut self) -> Option<&R> {
        let (after, region) = self.redo.pop()?;
        self.undo
            .push((std::mem::replace(&mut self.sprite, after), region));
        self.undo.last().map(|(_, region)| region)
    }

    /// The undo steps, newest first.
    pub fn undo_steps(&self) -> impl Iterator<Item = &R> {
        self.undo.iter().rev().map(|(_, region)| region)
    }

    /// The redo steps, next first.
    pub fn redo_steps(&self) -> impl Iterator<Item = &R> {
        self.redo.iter().rev().map(|(_, region)| region)
    }
}

impl Sprite {
    pub fn add_image_layer(&mut self) -> Result<LayerId> {
        self.add_layer(Layer::image(format!("Layer {}", self.layers.len() + 1)), 0)
    }

    pub fn add_reference_layer(&mut self) -> Result<LayerId> {
        self.add_layer(
            Layer::reference(format!("Reference {}", self.layers.len() + 1)),
            0,
        )
    }

    /// `color` in the sprite's pixel format. Indexed sprites use the closest
    /// opaque palette entry of `frame`, or the transparent index.
    pub fn native_color(&self, frame: u16, color: Rgba) -> Result<Vec<u8>> {
        Ok(match self.depth {
            Depth::Rgba => color.to_vec(),
            Depth::Grayscale => {
                let [r, g, b, a] = color;
                let gray =
                    (u32::from(r) * 2126 + u32::from(g) * 7152 + u32::from(b) * 722 + 5000) / 10000;
                vec![gray as u8, a]
            }
            Depth::Indexed if color[3] == 0 => vec![self.transparent],
            Depth::Indexed => {
                let palette = self.palette(frame);
                let entry = palette
                    .iter()
                    .take(256)
                    .enumerate()
                    .filter(|(index, _)| *index != usize::from(self.transparent))
                    .min_by_key(|(_, entry)| {
                        color
                            .iter()
                            .zip(entry.color)
                            .map(|(a, b)| {
                                let distance = i32::from(*a) - i32::from(b);
                                distance * distance
                            })
                            .sum::<i32>()
                    })
                    .ok_or(Error::Invalid(
                        "add an opaque color to the sprite palette first",
                    ))?;
                vec![entry.0 as u8]
            }
        })
    }

    pub fn paint(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        color: Rgba,
    ) -> Result<bool> {
        self.paint_layer(layer)?;
        let native = self.native_color(frame, color)?;
        let mut value = [0; 4];
        value[..native.len()].copy_from_slice(&native);
        self.write_pixels(frame, layer, points, |_| value)
    }

    /// Writes values in the sprite's format, such as those from
    /// [`Sprite::ink_pixels`]. Only the first channels of each value are used.
    pub fn paint_native(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), ink::Pixel)],
    ) -> Result<bool> {
        self.paint_layer(layer)?;
        let points: Vec<_> = pixels.iter().map(|(point, _)| *point).collect();
        self.write_pixels(frame, layer, &points, |index| pixels[index].1)
    }

    /// Populates a newly created reference layer cel during Paste Special.
    pub fn init_reference_pixels(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), ink::Pixel)],
    ) -> Result<bool> {
        let layer_info = self.layer(layer).ok_or(Error::Invalid("missing layer"))?;
        if !layer_info.is_reference()
            || layer_info.is_group()
            || layer_info.is_tilemap()
            || !self.layer_effectively_editable(layer)
        {
            return Err(Error::Invalid("choose an editable reference layer"));
        }
        if self.cel(frame, layer).is_some() {
            return Err(Error::Invalid("cannot draw on a reference layer"));
        }
        let points: Vec<_> = pixels.iter().map(|(point, _)| *point).collect();
        self.write_pixels(frame, layer, &points, |index| pixels[index].1)
    }

    fn paint_layer(&self, layer: LayerId) -> Result<()> {
        let layer_info = self.layer(layer).ok_or(Error::Invalid("missing layer"))?;
        if layer_info.is_group()
            || layer_info.is_tilemap()
            || layer_info.is_reference()
            || !self.layer_effectively_editable(layer)
        {
            return Err(Error::Invalid("choose an editable image layer"));
        }
        Ok(())
    }

    fn paint_tilemap_layer(&self, layer: LayerId) -> Result<usize> {
        let layer_info = self.layer(layer).ok_or(Error::Invalid("missing layer"))?;
        if !layer_info.is_tilemap() || !self.layer_effectively_editable(layer) {
            return Err(Error::Invalid("choose an editable tilemap layer"));
        }
        self.layer_tileset_index(layer_info)
            .ok_or(Error::Invalid("missing tileset"))
    }

    /// Writes `entry` into the tilemap cells covered by canvas `points`, growing the
    /// tilemap cel when placing non-empty tiles outside its current bounds.
    pub fn paint_tiles(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        entry: TileEntry,
    ) -> Result<bool> {
        if usize::from(frame) >= self.frames.len() {
            return Err(Error::Invalid("missing frame"));
        }
        let entry = if entry.is_empty() {
            TileEntry::EMPTY
        } else {
            entry
        };
        let ts_index = self.paint_tilemap_layer(layer)?;
        let tileset = &self.tilesets[ts_index];
        if !entry.is_empty()
            && usize::try_from(entry.id())
                .ok()
                .and_then(|id| tileset.tile(id))
                .is_none()
        {
            return Err(Error::Invalid("missing tile in tileset"));
        }
        let tw = tileset.tile_width();
        let th = tileset.tile_height();
        let tw_i32 = i32::from(tw);
        let th_i32 = i32::from(th);

        let existing_cel = self.frames[usize::from(frame)].cels.get(&layer);
        let existing_map = self.tilemap(frame, layer);
        let masks = existing_map.map_or(TileMasks::DEFAULT, Tilemap::masks);
        masks.encode_word(entry)?;

        let (origin_x, origin_y) = match (existing_cel, existing_map) {
            (Some(cel), Some(_)) => (i32::from(cel.x), i32::from(cel.y)),
            _ if !self.grid.is_empty() => (self.grid.x(), self.grid.y()),
            _ => (0, 0),
        };

        let mut coords: Vec<(i32, i32)> = Vec::new();
        for &(x, y) in points {
            if x < self.width && y < self.height {
                let tx = (i32::from(x) - origin_x).div_euclid(tw_i32);
                let ty = (i32::from(y) - origin_y).div_euclid(th_i32);
                if !coords.contains(&(tx, ty)) {
                    coords.push((tx, ty));
                }
            }
        }
        if coords.is_empty() {
            return Ok(false);
        }

        if entry.is_empty() {
            let Some(map) = existing_map else {
                return Ok(false);
            };
            let mut updates = Vec::new();
            for (tx, ty) in coords {
                if let (Ok(ux), Ok(uy)) = (u16::try_from(tx), u16::try_from(ty))
                    && let Some(current) = map.get(ux, uy)
                    && current != entry
                {
                    updates.push((ux, uy));
                }
            }
            if updates.is_empty() {
                return Ok(false);
            }
            if matches!(
                self.frames[usize::from(frame)]
                    .cels
                    .get(&layer)
                    .map(|c| &c.data),
                Some(CelData::Tilemap(_))
            ) {
                let target = &mut self.frames[usize::from(frame)];
                let cel = target.cels.get_mut(&layer).unwrap();
                let CelData::Tilemap(tilemap) = &mut cel.data else {
                    unreachable!();
                };
                for (ux, uy) in updates {
                    tilemap.set(ux, uy, entry)?;
                }
                target.cel_extras.remove(&layer);
                return Ok(true);
            }
            let old = self.frames[usize::from(frame)].cels.get(&layer).cloned();
            let mut tilemap = map.clone();
            for (ux, uy) in updates {
                tilemap.set(ux, uy, entry)?;
            }
            let mut cel = Cel::tilemap(tilemap);
            if let Some(old) = old {
                cel.x = old.x;
                cel.y = old.y;
                cel.z = old.z;
                cel.opacity = old.opacity;
                cel.user_data = old.user_data;
            }
            let target = &mut self.frames[usize::from(frame)];
            target.cels.insert(layer, cel);
            target.cel_extras.remove(&layer);
            return Ok(true);
        }

        let min_pt_x = coords.iter().map(|&(tx, _)| tx).min().unwrap();
        let min_pt_y = coords.iter().map(|&(_, ty)| ty).min().unwrap();
        let max_pt_x = coords.iter().map(|&(tx, _)| tx).max().unwrap();
        let max_pt_y = coords.iter().map(|&(_, ty)| ty).max().unwrap();

        let (min_tx, min_ty, max_tx, max_ty) = if let Some(map) = existing_map {
            let cur_max_x = i32::from(map.width()) - 1;
            let cur_max_y = i32::from(map.height()) - 1;
            let unchanged = coords.iter().all(|&(tx, ty)| {
                u16::try_from(tx)
                    .ok()
                    .zip(u16::try_from(ty).ok())
                    .and_then(|(ux, uy)| map.get(ux, uy))
                    .is_some_and(|cur| cur == entry)
            });
            if unchanged {
                return Ok(false);
            }
            (
                min_pt_x.min(0),
                min_pt_y.min(0),
                max_pt_x.max(cur_max_x),
                max_pt_y.max(cur_max_y),
            )
        } else {
            (min_pt_x, min_pt_y, max_pt_x, max_pt_y)
        };

        let new_x = i16::try_from(origin_x + min_tx * tw_i32)
            .map_err(|_| Error::Invalid("tilemap cel position exceeds ASE range"))?;
        let new_y = i16::try_from(origin_y + min_ty * th_i32)
            .map_err(|_| Error::Invalid("tilemap cel position exceeds ASE range"))?;
        let new_w = u16::try_from(max_tx - min_tx + 1).map_err(|_| Error::ImageTooLarge)?;
        let new_h = u16::try_from(max_ty - min_ty + 1).map_err(|_| Error::ImageTooLarge)?;
        let add_left = u16::try_from(-min_tx).unwrap_or(0);
        let add_top = u16::try_from(-min_ty).unwrap_or(0);

        if existing_cel.is_some_and(|cel| matches!(cel.data, CelData::Tilemap(_))) {
            let target = &mut self.frames[usize::from(frame)];
            let cel = target.cels.get_mut(&layer).unwrap();
            let CelData::Tilemap(tilemap) = &mut cel.data else {
                unreachable!();
            };
            tilemap.grow(add_left, add_top, new_w, new_h)?;
            cel.x = new_x;
            cel.y = new_y;
            for (tx, ty) in coords {
                tilemap.set((tx - min_tx) as u16, (ty - min_ty) as u16, entry)?;
            }
            target.cel_extras.remove(&layer);
            return Ok(true);
        }

        let mut tilemap = if let Some(existing) = existing_map {
            let mut cloned = existing.clone();
            cloned.grow(add_left, add_top, new_w, new_h)?;
            cloned
        } else {
            let len = usize::from(new_w)
                .checked_mul(usize::from(new_h))
                .ok_or(Error::ImageTooLarge)?;
            Tilemap::with_masks(new_w, new_h, masks, vec![TileEntry::EMPTY; len])?
        };
        for (tx, ty) in coords {
            tilemap.set((tx - min_tx) as u16, (ty - min_ty) as u16, entry)?;
        }
        let mut cel = Cel::tilemap(tilemap);
        cel.x = new_x;
        cel.y = new_y;
        if let Some(old) = existing_cel {
            cel.opacity = old.opacity;
            cel.z = old.z;
            cel.user_data = old.user_data.clone();
        }
        let target = &mut self.frames[usize::from(frame)];
        target.cels.insert(layer, cel);
        target.cel_extras.remove(&layer);
        Ok(true)
    }

    /// Edits pixels of existing non-empty tiles in manual mode, updating the shared
    /// tile images in place without creating or duplicating tiles.
    pub fn paint_tile_pixels_manual(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), ink::Pixel)],
    ) -> Result<bool> {
        if usize::from(frame) >= self.frames.len() {
            return Err(Error::Invalid("missing frame"));
        }
        let ts_index = self.paint_tilemap_layer(layer)?;
        let channels = self.depth.channels();
        let mut writes: Vec<(usize, u16, u16, ink::Pixel)> = Vec::new();
        for &((x, y), value) in pixels {
            if x >= self.width || y >= self.height {
                continue;
            }
            let Some((resolved_ts, tile_id, sx, sy)) =
                self.tilemap_pixel_target(frame, layer, i32::from(x), i32::from(y))
            else {
                continue;
            };
            if resolved_ts != ts_index {
                continue;
            }
            if self.tilesets[ts_index]
                .tile(tile_id)
                .is_some_and(|tile| tile.image().is_none())
            {
                return Err(Error::Invalid(
                    "external tileset has no embedded tile pixels",
                ));
            }
            writes.push((tile_id, sx, sy, value));
        }
        if writes.is_empty() {
            return Ok(false);
        }
        let tileset = &mut self.tilesets[ts_index];
        let mut changed = false;
        for (tile_id, sx, sy, value) in writes {
            if let Some(image) = tileset.tile_mut(tile_id).and_then(Tile::image_mut) {
                changed |= image.set_pixel(sx, sy, &value[..channels]);
            }
        }
        Ok(changed)
    }

    /// Edits pixels on a tilemap layer in Auto mode: reuses matching tiles (respecting
    /// flip-matching flags), creates new tiles as needed, and compacts out unused tiles.
    pub fn paint_tile_pixels_auto(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), ink::Pixel)],
    ) -> Result<bool> {
        self.paint_tile_pixels_with_reuse(frame, layer, pixels, true)
    }

    /// Edits pixels on a tilemap layer in Stack mode: reuses matching tiles (respecting
    /// flip-matching flags) and appends new tiles without deleting unused tiles.
    pub fn paint_tile_pixels_stack(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), ink::Pixel)],
    ) -> Result<bool> {
        self.paint_tile_pixels_with_reuse(frame, layer, pixels, false)
    }

    /// Removes tiles in `tileset_index` that are unreferenced across all layers and frames,
    /// compacting remaining tile IDs in place.
    pub fn prune_unused_tiles(&mut self, tileset_index: usize) -> Result<bool> {
        self.prune_unused_tiles_from(tileset_index, 1)
    }

    /// Removes unreferenced tiles at indices `>= min_index` in `tileset_index`, keeping
    /// lower-indexed tiles intact.
    pub fn prune_unused_tiles_from(
        &mut self,
        tileset_index: usize,
        min_index: usize,
    ) -> Result<bool> {
        let Some(tileset) = self.tilesets.get(tileset_index) else {
            return Err(Error::Invalid("missing tileset"));
        };
        let min_index = min_index.max(1);
        if tileset.tiles().len() <= min_index {
            return Ok(false);
        }
        let mut used = vec![false; tileset.tiles().len()];
        for slot in &mut used[..min_index] {
            *slot = true;
        }
        let matching_layers: Vec<LayerId> = self
            .layers
            .iter()
            .filter(|layer| self.layer_tileset_index(layer) == Some(tileset_index))
            .map(Layer::id)
            .collect();
        for frame in &self.frames {
            for &lid in &matching_layers {
                if let Some(Cel {
                    data: CelData::Tilemap(map),
                    ..
                }) = frame.cels.get(&lid)
                {
                    for entry in map.tiles() {
                        if !entry.is_empty()
                            && let Some(slot) = used.get_mut(entry.id() as usize)
                        {
                            *slot = true;
                        }
                    }
                }
            }
        }
        if used.iter().all(|&flag| flag) {
            return Ok(false);
        }
        let remap = self.tilesets[tileset_index].retain_used(&used);
        for frame in &mut self.frames {
            for &lid in &matching_layers {
                if let Some(Cel {
                    data: CelData::Tilemap(map),
                    ..
                }) = frame.cels.get_mut(&lid)
                {
                    map.remap_ids(&remap)?;
                }
            }
        }
        Ok(true)
    }

    fn paint_tile_pixels_with_reuse(
        &mut self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), ink::Pixel)],
        prune_unused: bool,
    ) -> Result<bool> {
        if usize::from(frame) >= self.frames.len() {
            return Err(Error::Invalid("missing frame"));
        }
        let ts_index = self.paint_tilemap_layer(layer)?;
        if self.tilesets[ts_index].flags() & TILESET_FLAG_EMBEDDED == 0
            || self.tilesets[ts_index]
                .tiles()
                .iter()
                .any(|tile| tile.image().is_none())
        {
            return Err(Error::Invalid(
                "external tileset has no embedded tile pixels",
            ));
        }

        let tw = self.tilesets[ts_index].tile_width();
        let th = self.tilesets[ts_index].tile_height();
        let tw_i32 = i32::from(tw);
        let th_i32 = i32::from(th);
        let channels = self.depth.channels();
        let fill = if self.depth == Depth::Indexed {
            self.transparent
        } else {
            0
        };

        let existing_cel = self.frames[usize::from(frame)].cels.get(&layer).cloned();
        let existing_map = self.tilemap(frame, layer).cloned();
        let masks = existing_map
            .as_ref()
            .map_or(TileMasks::DEFAULT, Tilemap::masks);
        let (origin_x, origin_y) = match (&existing_cel, &existing_map) {
            (Some(cel), Some(_)) => (i32::from(cel.x), i32::from(cel.y)),
            _ if !self.grid.is_empty() => (self.grid.x(), self.grid.y()),
            _ => (0, 0),
        };

        type CellWrite = (u16, u16, ink::Pixel);
        let mut cells: BTreeMap<(i32, i32), Vec<CellWrite>> = BTreeMap::new();
        for &((x, y), value) in pixels {
            if x >= self.width || y >= self.height {
                continue;
            }
            let rx = i32::from(x) - origin_x;
            let ry = i32::from(y) - origin_y;
            let tx = rx.div_euclid(tw_i32);
            let ty = ry.div_euclid(th_i32);
            let lx = rx.rem_euclid(tw_i32) as u16;
            let ly = ry.rem_euclid(th_i32) as u16;
            cells.entry((ty, tx)).or_default().push((lx, ly, value));
        }
        if cells.is_empty() {
            return Ok(false);
        }

        let mut updates: Vec<(i32, i32, TileEntry)> = Vec::new();
        for ((ty, tx), writes) in cells {
            let current_entry = existing_map
                .as_ref()
                .and_then(|map| {
                    let ux = u16::try_from(tx).ok()?;
                    let uy = u16::try_from(ty).ok()?;
                    map.get(ux, uy)
                })
                .unwrap_or(TileEntry::EMPTY);
            let mut before_bytes = vec![fill; usize::from(tw) * usize::from(th) * channels];
            if !current_entry.is_empty()
                && let Some(tile_img) = usize::try_from(current_entry.id())
                    .ok()
                    .and_then(|id| self.tilesets[ts_index].tile(id))
                    .and_then(Tile::image)
            {
                for dy in 0..th {
                    for dx in 0..tw {
                        if let Some((sx, sy)) =
                            tileset::orient_tile_coords(tw, th, current_entry, dx, dy)
                            && let Some(px) = tile_img.pixel(sx, sy)
                        {
                            let dst =
                                (usize::from(dy) * usize::from(tw) + usize::from(dx)) * channels;
                            before_bytes[dst..dst + channels].copy_from_slice(px);
                        }
                    }
                }
            }
            let mut after_bytes = before_bytes.clone();
            for &(lx, ly, value) in &writes {
                let dst = (usize::from(ly) * usize::from(tw) + usize::from(lx)) * channels;
                after_bytes[dst..dst + channels].copy_from_slice(&value[..channels]);
            }
            if after_bytes == before_bytes {
                continue;
            }
            let new_entry = if tileset::is_empty_tile_bytes(&after_bytes, self.depth, fill) {
                TileEntry::EMPTY
            } else {
                let target_img = Image::from_bytes(tw, th, self.depth, after_bytes)?;
                if let Some(matched) =
                    self.tilesets[ts_index].find_matching_entry(&target_img, masks)
                {
                    matched
                } else {
                    let new_id = self.tilesets[ts_index].push_tile(target_img)?;
                    let entry = TileEntry::new(new_id, false, false, false);
                    masks.encode_word(entry)?;
                    entry
                }
            };
            if new_entry != current_entry {
                updates.push((tx, ty, new_entry));
            }
        }
        if updates.is_empty() {
            return Ok(false);
        }

        let non_empty: Vec<(i32, i32)> = updates
            .iter()
            .filter(|&&(_, _, entry)| !entry.is_empty())
            .map(|&(tx, ty, _)| (tx, ty))
            .collect();
        if existing_cel.is_none() && non_empty.is_empty() {
            return Ok(false);
        }

        let (min_tx, min_ty, max_tx, max_ty) = if let Some(map) = &existing_map {
            let mut min_x = 0_i32;
            let mut min_y = 0_i32;
            let mut max_x = i32::from(map.width()) - 1;
            let mut max_y = i32::from(map.height()) - 1;
            for &(tx, ty) in &non_empty {
                min_x = min_x.min(tx);
                min_y = min_y.min(ty);
                max_x = max_x.max(tx);
                max_y = max_y.max(ty);
            }
            (min_x, min_y, max_x, max_y)
        } else {
            let min_x = non_empty.iter().map(|&(tx, _)| tx).min().unwrap();
            let min_y = non_empty.iter().map(|&(_, ty)| ty).min().unwrap();
            let max_x = non_empty.iter().map(|&(tx, _)| tx).max().unwrap();
            let max_y = non_empty.iter().map(|&(_, ty)| ty).max().unwrap();
            (min_x, min_y, max_x, max_y)
        };

        let new_x = i16::try_from(origin_x + min_tx * tw_i32)
            .map_err(|_| Error::Invalid("tilemap cel position exceeds ASE range"))?;
        let new_y = i16::try_from(origin_y + min_ty * th_i32)
            .map_err(|_| Error::Invalid("tilemap cel position exceeds ASE range"))?;
        let new_w = u16::try_from(max_tx - min_tx + 1).map_err(|_| Error::ImageTooLarge)?;
        let new_h = u16::try_from(max_ty - min_ty + 1).map_err(|_| Error::ImageTooLarge)?;
        let add_left = u16::try_from(-min_tx).unwrap_or(0);
        let add_top = u16::try_from(-min_ty).unwrap_or(0);

        let mut tilemap = if let Some(mut cloned) = existing_map {
            cloned.grow(add_left, add_top, new_w, new_h)?;
            cloned
        } else {
            let len = usize::from(new_w)
                .checked_mul(usize::from(new_h))
                .ok_or(Error::ImageTooLarge)?;
            Tilemap::with_masks(new_w, new_h, masks, vec![TileEntry::EMPTY; len])?
        };
        for (tx, ty, entry) in updates {
            if let (Ok(ux), Ok(uy)) = (u16::try_from(tx - min_tx), u16::try_from(ty - min_ty))
                && ux < tilemap.width()
                && uy < tilemap.height()
            {
                tilemap.set(ux, uy, entry)?;
            }
        }

        if let Some(target_cel) = self.frames[usize::from(frame)].cels.get_mut(&layer)
            && matches!(target_cel.data, CelData::Tilemap(_))
        {
            target_cel.x = new_x;
            target_cel.y = new_y;
            target_cel.data = CelData::Tilemap(tilemap);
        } else {
            let mut cel = Cel::tilemap(tilemap);
            cel.x = new_x;
            cel.y = new_y;
            if let Some(old) = existing_cel {
                cel.opacity = old.opacity;
                cel.z = old.z;
                cel.user_data = old.user_data;
            }
            self.frames[usize::from(frame)].cels.insert(layer, cel);
        }
        self.frames[usize::from(frame)].cel_extras.remove(&layer);

        if prune_unused {
            self.prune_unused_tiles(ts_index)?;
        }
        Ok(true)
    }

    /// Writes `value(index)` at each canvas point, growing the cel as
    /// needed. Transparent values never grow the cel.
    fn write_pixels(
        &mut self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        value: impl Fn(usize) -> ink::Pixel,
    ) -> Result<bool> {
        let Some(current) = self.frames.get(usize::from(frame)) else {
            return Err(Error::Invalid("missing frame"));
        };
        let channels = self.depth.channels();
        let fill = if self.depth == Depth::Indexed {
            self.transparent
        } else {
            0
        };
        let clear = |pixel: &ink::Pixel| {
            if self.depth == Depth::Indexed {
                pixel[0] == fill
            } else {
                pixel[channels - 1] == 0
            }
        };
        let origin = current.cels.get(&layer);
        let previous = self.image(frame, layer);
        let inside = |x, y| x < self.width && y < self.height;
        let mut left = i32::from(self.width);
        let mut top = i32::from(self.height);
        let mut right = 0;
        let mut bottom = 0;
        for (index, &(x, y)) in points.iter().enumerate() {
            if inside(x, y) && !clear(&value(index)) {
                left = left.min(i32::from(x));
                top = top.min(i32::from(y));
                right = right.max(i32::from(x) + 1);
                bottom = bottom.max(i32::from(y) + 1);
            }
        }
        let (old_x, old_y) = origin.map_or((0, 0), |cel| (i32::from(cel.x), i32::from(cel.y)));
        if let Some(image) = previous {
            left = left.min(old_x);
            top = top.min(old_y);
            right = right.max(old_x + i32::from(image.width()));
            bottom = bottom.max(old_y + i32::from(image.height()));
        }
        if left >= right || top >= bottom {
            return Ok(false);
        }
        let w = u16::try_from(right - left).map_err(|_| Error::ImageTooLarge)?;
        let h = u16::try_from(bottom - top).map_err(|_| Error::ImageTooLarge)?;
        let within = |x: u16, y: u16| {
            inside(x, y)
                && (left..right).contains(&i32::from(x))
                && (top..bottom).contains(&i32::from(y))
        };
        let paint = |image: &mut Image| {
            let mut changed = false;
            for (index, &(x, y)) in points.iter().enumerate() {
                if within(x, y) {
                    changed |= image.set_pixel(
                        (i32::from(x) - left) as u16,
                        (i32::from(y) - top) as u16,
                        &value(index)[..channels],
                    );
                }
            }
            changed
        };
        let same_bounds = previous.is_some_and(|image| {
            (left, top, w, h) == (old_x, old_y, image.width(), image.height())
        });
        if !same_bounds
            && !points.iter().enumerate().any(|(index, &(x, y))| {
                let value = value(index);
                within(x, y)
                    && previous
                        .and_then(|image| {
                            let x = u16::try_from(i32::from(x) - old_x).ok()?;
                            let y = u16::try_from(i32::from(y) - old_y).ok()?;
                            image.pixel(x, y)
                        })
                        .map_or_else(
                            || value[..channels].iter().any(|&byte| byte != fill),
                            |pixel| pixel != &value[..channels],
                        )
            })
        {
            return Ok(false);
        }
        let x = i16::try_from(left).map_err(|_| Error::ImageTooLarge)?;
        let y = i16::try_from(top).map_err(|_| Error::ImageTooLarge)?;
        let grow = |image: &mut Image| {
            if !same_bounds {
                image.grow(w, h, (old_x - left) as u16, (old_y - top) as u16, fill)?;
            }
            Ok(())
        };
        if origin.is_some_and(|cel| matches!(cel.data, CelData::Pixels(_))) {
            let target = &mut self.frames[usize::from(frame)];
            let cel = target.cels.get_mut(&layer).unwrap();
            let CelData::Pixels(image) = &mut cel.data else {
                unreachable!("an existing pixel cel was just checked");
            };
            grow(image)?;
            cel.x = x;
            cel.y = y;
            let modified = paint(image);
            if modified || !same_bounds {
                target.cel_extras.remove(&layer);
            }
            return Ok(modified);
        }
        let mut image = if let Some(previous) = previous {
            let mut image = previous.clone();
            grow(&mut image)?;
            image
        } else {
            Image::blank(w, h, self.depth, fill)?
        };
        let changed = paint(&mut image);
        if changed {
            let mut cel = Cel::image(image);
            cel.x = x;
            cel.y = y;
            if let Some(old) = origin {
                cel.opacity = old.opacity;
                cel.z = old.z;
                cel.user_data.clone_from(&old.user_data);
            }
            let target = &mut self.frames[usize::from(frame)];
            target.cels.insert(layer, cel);
            target.cel_extras.remove(&layer);
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successive_stroke_updates_reuse_pixels_and_preserve_undo() {
        let image = Image::blank(16, 16, Depth::Rgba, 0).unwrap();
        let mut history = History::new(Sprite::from_image(image).unwrap());
        let layer = history.sprite.layers()[0].id();
        let before = history.sprite.clone();
        let color = [5, 10, 20, 255];
        assert!(history.sprite.paint(0, layer, &[(1, 1)], color).unwrap());
        let buffer = history
            .sprite
            .image(0, layer)
            .unwrap()
            .pixel(1, 1)
            .unwrap()
            .as_ptr();
        assert!(history.sprite.paint(0, layer, &[(2, 2)], color).unwrap());
        assert_eq!(
            history
                .sprite
                .image(0, layer)
                .unwrap()
                .pixel(1, 1)
                .unwrap()
                .as_ptr(),
            buffer
        );
        history.record(before, ());
        assert!(history.undo().is_some());
        assert_eq!(
            history.sprite.image(0, layer).unwrap().pixel(1, 1),
            Some([0; 4].as_slice())
        );
        assert!(history.redo().is_some());
        assert_eq!(
            history.sprite.image(0, layer).unwrap().pixel(2, 2),
            Some(color.as_slice())
        );
    }
}

#[cfg(test)]
mod layer_model_tests {
    use super::*;

    #[test]
    fn layer_moves_and_removals_leave_linked_cels_on_their_original_layer() {
        let rgba = |bytes: [u8; 4]| Image::from_bytes(1, 1, Depth::Rgba, bytes.to_vec()).unwrap();
        let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
        let base = sprite.layer_id_at(0).unwrap();
        let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
        let child = sprite.add_layer(Layer::image("Child"), 1).unwrap();
        let top = sprite.add_layer(Layer::image("Top"), 0).unwrap();
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        sprite.set_cel(0, child, Cel::image(rgba(red))).unwrap();
        sprite.set_cel(0, top, Cel::image(rgba(blue))).unwrap();

        for frame in [
            sprite.append_frame(100).unwrap(),
            sprite.append_frame(100).unwrap(),
        ] {
            for layer in [child, top] {
                let mut link = sprite.cel(frame - 1, layer).unwrap().clone();
                link.data = CelData::Link(frame - 1);
                sprite.set_cel(frame, layer, link).unwrap();
            }
        }

        assert!(sprite.move_layer_before(child, Some(top)).is_err());
        assert_eq!(
            sprite.render(2, None, false).unwrap().pixel(0, 0),
            Some(blue.as_slice())
        );
        sprite.move_layer_before(top, Some(group)).unwrap();
        assert_eq!(sprite.layer_id_at(3), Some(child));
        assert_eq!(
            sprite.render(2, None, false).unwrap().pixel(0, 0),
            Some(red.as_slice())
        );
        sprite.remove_layer(base).unwrap();
        assert_eq!(sprite.layer_id_at(2), Some(child));
        assert_eq!(
            sprite.image(2, child).unwrap().pixel(0, 0),
            Some(red.as_slice())
        );

        sprite.remove_layer(group).unwrap();
        assert!(sprite.layer(child).is_none());
        assert!(sprite.cel(2, child).is_none());
        assert_eq!(
            sprite.render(2, None, false).unwrap().pixel(0, 0),
            Some(blue.as_slice())
        );
        let new_layer = sprite.add_image_layer().unwrap();
        assert_ne!(new_layer, group);
        assert_ne!(new_layer, child);
    }

    #[test]
    fn invalid_link_does_not_replace_an_existing_cel() {
        let mut sprite = Sprite::from_image(Image::blank(1, 1, Depth::Rgba, 0).unwrap()).unwrap();
        let layer = sprite.layer_id_at(0).unwrap();
        let original = sprite.cel(0, layer).unwrap().clone();
        let mut link = original.clone();
        link.data = CelData::Link(0);
        assert!(sprite.set_cel(0, layer, link).is_err());
        assert_eq!(sprite.cel(0, layer), Some(&original));
    }
}
