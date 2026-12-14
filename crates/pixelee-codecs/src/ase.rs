// SPDX-License-Identifier: GPL-2.0-only
// Format references include the original ASE specification, copyright 2001-2015 David Capello.

use crate::options::AseOptions;
use crate::{Error, Project, Result};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::ZlibEncoder};
use pixelee_core::smart_object::{OVERRIDES_EXTENSION, PROPERTIES_EXTENSION};
use pixelee_core::{
    BlendMode, Cel, CelData, CelExtra, ColorProfile, ColorProfileKind, Depth, ExternalTileset,
    Image, Layer, LayerFlags, LayerId, MAX_PROPERTY_DEPTH, PaletteEntry, PixelRatio, PropertyMap,
    PropertyMaps, PropertyPoint, PropertyRect, PropertySize, PropertyType, PropertyValue, Slice,
    SliceBounds, SliceCenter, SliceKey, SlicePivot, Sprite, SpriteGrid, TILESET_FLAG_EMBEDDED,
    TILESET_FLAG_EXTERNAL, TILESET_KNOWN_FLAGS, Tag, TagDirection, Tile, TileMasks, Tilemap,
    Tileset, UnknownChunk, UserData,
};
use pixelee_core::{ExternalFile, ExternalFiles, ExternalKind, LayerFlag, SmartObject};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Seek, SeekFrom, Write};

const MAGIC: u16 = 0xa5e0;
const FRAME_MAGIC: u16 = 0xf1fa;
const LAYER: u16 = 0x2004;
const CEL: u16 = 0x2005;
const CEL_EXTRA: u16 = 0x2006;
const COLOR_PROFILE: u16 = 0x2007;
const EXTERNAL_FILES: u16 = 0x2008;
const LAYER_UUIDS: u32 = 4;
const MASK_DEPRECATED: u16 = 0x2016;
const PATH_UNUSED: u16 = 0x2017;
const FIXED_GAMMA_FLAG: u16 = 1;
const FIXED_GAMMA_SCALE: f64 = 65_536.0;
const TAGS: u16 = 0x2018;
const PALETTE: u16 = 0x2019;
const USER_DATA: u16 = 0x2020;
const SLICE_DEPRECATED: u16 = 0x2021;
const SLICE: u16 = 0x2022;
const SLICE_HAS_NINE_PATCH: u32 = 1;
const SLICE_HAS_PIVOT: u32 = 2;
const TILESET: u16 = 0x2023;
const MAX_PALETTE: usize = 65_536;
const MAX_EXTERNAL_TILES: u32 = 65_536;
const MAX_DECODED_BYTES: usize = 256 * 1024 * 1024;

const ASE_BLEND_MODES: [BlendMode; 19] = [
    BlendMode::Normal,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::ColorDodge,
    BlendMode::ColorBurn,
    BlendMode::HardLight,
    BlendMode::SoftLight,
    BlendMode::Difference,
    BlendMode::Exclusion,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Luminosity,
    BlendMode::Addition,
    BlendMode::Subtract,
    BlendMode::Divide,
];
const ASE_DIRECTIONS: [TagDirection; 4] = [
    TagDirection::Forward,
    TagDirection::Reverse,
    TagDirection::PingPong,
    TagDirection::PingPongReverse,
];

pub(crate) struct Source {
    pub bytes: Vec<u8>,
    pub original: Sprite,
    pub unhandled: BTreeSet<u16>,
    pub warnings: Vec<String>,
}

struct Bytes<'a> {
    remaining: &'a [u8],
}

impl<'a> Bytes<'a> {
    fn new(remaining: &'a [u8]) -> Self {
        Self { remaining }
    }

    fn take(&mut self, size: usize) -> Result<&'a [u8]> {
        let (taken, remaining) = self
            .remaining
            .split_at_checked(size)
            .ok_or(Error::Invalid("truncated ASE data"))?;
        self.remaining = remaining;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut array = [0; N];
        array.copy_from_slice(self.take(N)?);
        Ok(array)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.array::<1>()?[0])
    }
    fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.array()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.array()?))
    }

    fn string(&mut self) -> Result<String> {
        let length = self.u16()?;
        let bytes = self.take(length.into())?;
        let string = std::str::from_utf8(bytes)
            .map_err(|_| Error::Invalid("invalid UTF-8 in ASE string"))?;
        Ok(string.to_owned())
    }

    fn skip(&mut self, size: usize) -> Result<()> {
        self.take(size)?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Anchor {
    Sprite,
    Layer(LayerId),
    Cel(LayerId),
    Tag(usize),
    Slice(usize),
    Tileset(usize),
    Tile { tileset: usize, tile: usize },
    Opaque,
}

pub fn decode(bytes: Vec<u8>) -> Result<Project> {
    let mut source = Bytes::new(&bytes);
    if source.u32()? as usize != bytes.len() || source.u16()? != MAGIC {
        return Err(Error::Invalid("invalid ASE file size or magic"));
    }
    let frames = source.u16()?;
    if frames == 0 {
        return Err(Error::Invalid("ASE contains no frames"));
    }
    let width = source.u16()?;
    let height = source.u16()?;
    let depth = match source.u16()? {
        8 => Depth::Indexed,
        16 => Depth::Grayscale,
        32 => Depth::Rgba,
        _ => return Err(Error::Invalid("invalid ASE color depth")),
    };
    let flags = source.u32()?;
    let speed = source.u16()?;
    source.skip(8)?;
    let transparent = source.u8()?;
    source.skip(3)?;
    let palette_size = match source.u16()? {
        0 => 256,
        count => usize::from(count),
    };
    let pixel_ratio = source.array::<2>()?;
    let grid = SpriteGrid::new(
        i32::from(source.i16()?),
        i32::from(source.i16()?),
        source.u16()?,
        source.u16()?,
    );
    source.skip(84)?;

    let mut sprite = Sprite::empty(width, height, depth)?;
    let mut tags = Vec::new();
    sprite.transparent = transparent;
    let pixel_ratio = if pixel_ratio[0] == 0 || pixel_ratio[1] == 0 {
        PixelRatio::SQUARE
    } else {
        PixelRatio::new(pixel_ratio[0], pixel_ratio[1])?
    };
    sprite.set_pixel_ratio(pixel_ratio);
    sprite.set_grid(grid);
    sprite.layer_opacity_valid = flags & 1 != 0;
    sprite.group_opacity_valid = flags & 2 != 0;
    let layer_uuids = flags & LAYER_UUIDS != 0;
    sprite.set_layer_uuids(layer_uuids);

    let default_palette = || vec![empty_entry(); palette_size];
    let mut unhandled = BTreeSet::new();
    let mut modern_palette = false;
    let mut decoded_bytes = 0_usize;
    let mut palette_entries = 0_usize;
    let mut cel_scratch = Vec::new();
    for frame_index in 0..frames {
        let size = source
            .u32()?
            .checked_sub(4)
            .ok_or(Error::Invalid("invalid ASE frame size"))?;
        let mut section = Bytes::new(source.take(size as usize)?);
        if section.u16()? != FRAME_MAGIC {
            return Err(Error::Invalid("invalid ASE frame magic"));
        }
        let old_count = section.u16()?;
        let duration = section.u16()?;
        section.skip(2)?;
        let extended_count = section.u32()?;
        let count = if old_count == u16::MAX && extended_count > 0 {
            extended_count
        } else {
            u32::from(old_count)
        };
        sprite.append_frame(if duration > 0 { duration } else { speed })?;
        let mut anchor = if frame_index == 0 {
            Anchor::Sprite
        } else {
            Anchor::Opaque
        };
        let mut last_cel: Option<LayerId> = None;
        let mut palette = None;
        for _ in 0..count {
            let size = section
                .u32()?
                .checked_sub(6)
                .ok_or(Error::Invalid("invalid ASE chunk size"))?;
            let kind = section.u16()?;
            let mut chunk = Bytes::new(section.take(size as usize)?);
            match kind {
                LAYER => {
                    if sprite.layers().len() > usize::from(u16::MAX) {
                        return Err(Error::Invalid("too many ASE layers"));
                    }
                    let (layer, level) = read_layer(&mut chunk, layer_uuids)?;
                    anchor = Anchor::Layer(sprite.add_layer(layer, level)?);
                    last_cel = None;
                }
                CEL => {
                    let (index, cel) =
                        read_cel(&mut chunk, depth, &mut decoded_bytes, &mut cel_scratch)?;
                    let layer = sprite
                        .layer_id_at(usize::from(index))
                        .ok_or(Error::Invalid("cel refers to a missing image layer"))?;
                    if sprite.set_cel(frame_index, layer, cel)?.is_some() {
                        return Err(Error::Invalid("duplicate cel in the same frame and layer"));
                    }
                    anchor = Anchor::Cel(layer);
                    last_cel = Some(layer);
                }
                CEL_EXTRA => {
                    let extra = read_cel_extra(&mut chunk)?;
                    match (last_cel, extra) {
                        (Some(layer), Some(extra))
                            if sprite.cel_extra(frame_index, layer).is_none() =>
                        {
                            sprite.set_cel_extra(frame_index, layer, Some(extra))?;
                        }
                        _ => {
                            unhandled.insert(kind);
                            anchor = Anchor::Opaque;
                        }
                    }
                    last_cel = None;
                }
                COLOR_PROFILE => {
                    if sprite.color_profile().is_none()
                        && let Some(profile) = read_color_profile(&mut chunk)?
                    {
                        sprite.set_color_profile(Some(profile));
                        if !matches!(anchor, Anchor::Sprite) {
                            anchor = Anchor::Opaque;
                        }
                    } else {
                        unhandled.insert(kind);
                        anchor = Anchor::Opaque;
                    }
                    last_cel = None;
                }
                TAGS => {
                    let start = tags.len();
                    read_tags(&mut chunk, frames, &mut tags)?;
                    anchor = if tags.len() > start {
                        Anchor::Tag(start)
                    } else {
                        Anchor::Opaque
                    };
                    last_cel = None;
                }
                USER_DATA => {
                    let (data, has_unknown) = read_user_data(&mut chunk)?;
                    let was_cel = matches!(anchor, Anchor::Cel(_));
                    match anchor {
                        Anchor::Sprite => {
                            sprite.user_data = data;
                            anchor = Anchor::Opaque;
                        }
                        Anchor::Layer(id) => {
                            sprite.edit_layer(id, |layer| layer.set_user_data(data))?;
                            anchor = Anchor::Opaque;
                        }
                        Anchor::Cel(id) => {
                            sprite.set_cel_user_data(frame_index, id, data)?;
                            anchor = Anchor::Opaque;
                        }
                        Anchor::Tag(index) => {
                            anchor = if index + 1 < tags.len() {
                                Anchor::Tag(index + 1)
                            } else {
                                Anchor::Opaque
                            };
                            tags[index].set_user_data(data);
                        }
                        Anchor::Slice(index) => {
                            sprite.set_slice_user_data(index, data)?;
                            anchor = Anchor::Opaque;
                        }
                        Anchor::Tileset(tileset_index) => {
                            sprite.set_tileset_user_data(tileset_index, data)?;
                            let tile_count = sprite
                                .tileset(tileset_index)
                                .map_or(0, |tileset| tileset.tiles().len());
                            anchor = if tile_count > 0 {
                                Anchor::Tile {
                                    tileset: tileset_index,
                                    tile: 0,
                                }
                            } else {
                                Anchor::Opaque
                            };
                        }
                        Anchor::Tile { tileset, tile } => {
                            sprite.set_tile_user_data(tileset, tile, data)?;
                            let tile_count = sprite
                                .tileset(tileset)
                                .map_or(0, |tileset| tileset.tiles().len());
                            anchor = if tile + 1 < tile_count {
                                Anchor::Tile {
                                    tileset,
                                    tile: tile + 1,
                                }
                            } else {
                                Anchor::Opaque
                            };
                        }
                        Anchor::Opaque => {
                            unhandled.insert(kind);
                        }
                    }
                    if !was_cel {
                        last_cel = None;
                    }
                    if has_unknown {
                        unhandled.insert(kind);
                    }
                }
                PALETTE => {
                    let entries = palette.get_or_insert_with(|| {
                        if sprite.palettes.is_empty() {
                            default_palette()
                        } else {
                            sprite.palette(frame_index).to_vec()
                        }
                    });
                    read_palette(&mut chunk, entries)?;
                    modern_palette = true;
                    if !matches!(anchor, Anchor::Sprite) {
                        anchor = Anchor::Opaque;
                    }
                    last_cel = None;
                }
                0x0004 | 0x000b | 0x0011 if !modern_palette => {
                    let entries = palette.get_or_insert_with(|| {
                        if sprite.palettes.is_empty() {
                            default_palette()
                        } else {
                            sprite.palette(frame_index).to_vec()
                        }
                    });
                    read_old_palette(&mut chunk, entries, kind != 0x0004)?;
                    if !matches!(anchor, Anchor::Sprite) {
                        anchor = Anchor::Opaque;
                    }
                    last_cel = None;
                }
                0x0004 | 0x000b | 0x0011 => {
                    if !matches!(anchor, Anchor::Sprite) {
                        anchor = Anchor::Opaque;
                    }
                    last_cel = None;
                }
                SLICE_DEPRECATED => {
                    anchor = Anchor::Opaque;
                    last_cel = None;
                }
                EXTERNAL_FILES => {
                    if !read_external_files(&mut chunk, &mut sprite)? {
                        unhandled.insert(kind);
                    }
                    if !matches!(anchor, Anchor::Sprite) {
                        anchor = Anchor::Opaque;
                    }
                    last_cel = None;
                }
                SLICE => {
                    if let Some(slice) = read_slice(&mut chunk)? {
                        let index = sprite.slices().len();
                        sprite.add_slice(slice);
                        anchor = Anchor::Slice(index);
                    } else {
                        unhandled.insert(kind);
                        anchor = Anchor::Opaque;
                    }
                    last_cel = None;
                }
                TILESET => {
                    if let Some(tileset) = read_tileset(&mut chunk, depth, &mut decoded_bytes)? {
                        let index = sprite.tilesets().len();
                        sprite.add_tileset(tileset)?;
                        anchor = Anchor::Tileset(index);
                    } else {
                        unhandled.insert(kind);
                        anchor = Anchor::Opaque;
                    }
                    last_cel = None;
                }
                MASK_DEPRECATED | PATH_UNUSED => {
                    unhandled.insert(kind);
                    anchor = Anchor::Opaque;
                    last_cel = None;
                }
                _ => {
                    let data = chunk.remaining.to_vec();
                    sprite.add_unknown_chunk(frame_index, UnknownChunk::new(kind, data)?)?;
                    anchor = Anchor::Opaque;
                    last_cel = None;
                }
            }
        }
        if !section.remaining.is_empty() {
            return Err(Error::Invalid("ASE frame size disagrees with its chunks"));
        }
        if let Some(entries) = palette {
            if sprite.palette(frame_index) != entries {
                palette_entries += entries.len();
                if palette_entries > 2_000_000 {
                    return Err(Error::Invalid("ASE exceeds the total palette size limit"));
                }
                sprite.palettes.insert(frame_index, entries);
            }
        } else if sprite.palettes.is_empty() && depth == Depth::Indexed {
            sprite.palettes.insert(frame_index, default_palette());
        }
    }
    if !source.remaining.is_empty() {
        return Err(Error::Invalid("unexpected data after ASE frames"));
    }
    for tag in tags {
        sprite.add_tag(tag)?;
    }
    if !unhandled.contains(&TILESET) {
        for layer in sprite.layers() {
            if let Some(tileset_index) = layer.tileset()
                && usize::try_from(tileset_index)
                    .ok()
                    .and_then(|index| sprite.tileset(index))
                    .is_none()
            {
                return Err(Error::Invalid(
                    "ASE tilemap layer refers to a missing tileset",
                ));
            }
        }
    }
    load_smart_objects(&mut sprite)?;
    let warnings = unresolved_extensions(&sprite);
    Ok(Project {
        source: Some(Source {
            original: sprite.clone(),
            bytes,
            unhandled,
            warnings,
        }),
        source_palette: Vec::new(),
        sprite,
    })
}

fn read_cel_extra(chunk: &mut Bytes<'_>) -> Result<Option<CelExtra>> {
    let flags = chunk.u32()?;
    let precise_x = chunk.i32()?;
    let precise_y = chunk.i32()?;
    let precise_width = chunk.i32()?;
    let precise_height = chunk.i32()?;
    let reserved = chunk.array::<16>()?;
    if flags & !1 != 0 || reserved != [0; 16] || !chunk.remaining.is_empty() {
        return Ok(None);
    }
    Ok(Some(CelExtra::new(
        flags,
        precise_x,
        precise_y,
        precise_width,
        precise_height,
    )?))
}

fn read_color_profile(chunk: &mut Bytes<'_>) -> Result<Option<ColorProfile>> {
    let kind = chunk.u16()?;
    let flags = chunk.u16()?;
    let gamma = chunk.u32()?;
    let reserved = chunk.array::<8>()?;
    if flags & !FIXED_GAMMA_FLAG != 0 || reserved != [0; 8] {
        return Ok(None);
    }
    let profile = match kind {
        0 => ColorProfile::unspecified(),
        1 => ColorProfile::srgb(),
        2 => {
            let length = chunk.u32()? as usize;
            if length == 0 || length > pixelee_core::MAX_IMAGE_BYTES {
                return Err(Error::Invalid("invalid ASE ICC profile size"));
            }
            ColorProfile::icc(chunk.take(length)?)?
        }
        _ => return Ok(None),
    };
    if !chunk.remaining.is_empty() {
        return Ok(None);
    }
    if flags & FIXED_GAMMA_FLAG != 0 {
        Ok(Some(
            profile.with_fixed_gamma(f64::from(gamma) / FIXED_GAMMA_SCALE)?,
        ))
    } else {
        Ok(Some(profile))
    }
}

fn read_layer(chunk: &mut Bytes<'_>, uuids: bool) -> Result<(Layer, u16)> {
    let flags = chunk.u16()?;
    let layer_type = chunk.u16()?;
    if layer_type > 2 {
        return Err(Error::Unsupported(format!(
            "unsupported ASE layer type {layer_type}"
        )));
    }
    let level = chunk.u16()?;
    chunk.skip(4)?;
    let raw_blend = chunk.u16()?;
    let blend = ASE_BLEND_MODES
        .get(usize::from(raw_blend))
        .copied()
        .ok_or_else(|| Error::Unsupported(format!("unsupported ASE blend mode {raw_blend}")))?;
    let opacity = chunk.u8()?;
    chunk.skip(3)?;
    let name = chunk.string()?;
    let tileset_index = if layer_type == 2 {
        Some(chunk.u32()?)
    } else {
        None
    };
    let mut layer = if let Some(tileset_index) = tileset_index {
        if flags & (LayerFlag::Background as u16 | LayerFlag::SmartObject as u16) != 0 {
            return Err(Error::Invalid("invalid flags for ASE tilemap layer"));
        }
        Layer::tilemap(name, tileset_index)
    } else if layer_type == 1 {
        Layer::group(name)
    } else if flags & LayerFlag::SmartObject as u16 != 0 {
        // Its fields arrive with the layer's user data.
        Layer::smart_object(name, SmartObject::new(""))
    } else {
        Layer::image(name)
    };
    layer.set_flags(LayerFlags::from_bits_retain(flags));
    layer.set_blend(blend);
    layer.set_opacity(opacity);
    if uuids {
        layer.set_uuid(Some(chunk.array()?));
    }
    Ok((layer, level))
}

/// Adds the chunk's entries to the sprite. Returns false, adding nothing,
/// when an entry has an unknown type, set reserved bytes or a repeated ID.
fn read_external_files(chunk: &mut Bytes<'_>, sprite: &mut Sprite) -> Result<bool> {
    let count = chunk.u32()?;
    let reserved = chunk.array::<8>()?;
    let mut entries = Vec::new();
    let mut valid = reserved == [0; 8];
    for _ in 0..count {
        let id = chunk.u32()?;
        let code = chunk.u8()?;
        let reserved = chunk.array::<7>()?;
        let name = chunk.string()?;
        match ExternalKind::from_code(code) {
            Some(kind) if reserved == [0; 7] => entries.push(ExternalFile { id, kind, name }),
            _ => valid = false,
        }
    }
    let mut files = sprite.external_files().clone();
    if !valid
        || !chunk.remaining.is_empty()
        || entries
            .into_iter()
            .any(|entry| files.insert(entry).is_err())
    {
        return Ok(false);
    }
    *sprite.external_files_mut() = files;
    Ok(true)
}

/// Moves each Smart Object's property maps out of its user data into its
/// fields.
fn load_smart_objects(sprite: &mut Sprite) -> Result<()> {
    let files = sprite.external_files();
    let keys = [
        files.extension_id(PROPERTIES_EXTENSION),
        files.extension_id(OVERRIDES_EXTENSION),
    ];
    let layers: Vec<LayerId> = sprite
        .layers()
        .iter()
        .filter(|layer| layer.is_smart_object())
        .map(Layer::id)
        .collect();
    for id in layers {
        sprite.edit_layer(id, |layer| {
            let mut data = layer.user_data().clone();
            let [object, overrides] =
                keys.map(|key| key.and_then(|key| data.remove_property_map(key)));
            if let Some(slot) = layer.smart_object_data_mut() {
                *slot = SmartObject::from_properties(object.as_ref(), overrides.as_ref());
            }
            layer.set_user_data(data);
        })?;
    }
    Ok(())
}

/// The external files to save, with the extensions that hold Smart
/// Objects, and the keys of those two maps.
fn saved_extensions(sprite: &Sprite) -> Result<(ExternalFiles, [Option<u32>; 2])> {
    let mut files = sprite.external_files().clone();
    let objects: Vec<&SmartObject> = sprite
        .layers()
        .iter()
        .filter_map(Layer::smart_object_data)
        .collect();
    let object = match objects.is_empty() {
        true => None,
        false => Some(files.ensure_extension(PROPERTIES_EXTENSION)?),
    };
    let overrides = match objects
        .iter()
        .any(|object| !object.frame_overrides().is_empty())
    {
        true => Some(files.ensure_extension(OVERRIDES_EXTENSION)?),
        false => None,
    };
    Ok((files, [object, overrides]))
}

/// A warning for each property map whose key names no extension entry.
fn unresolved_extensions(sprite: &Sprite) -> Vec<String> {
    let mut data: Vec<(String, &UserData)> = vec![("the sprite".into(), &sprite.user_data)];
    for layer in sprite.layers() {
        data.push((format!("layer \"{}\"", layer.name()), layer.user_data()));
    }
    for (index, frame) in sprite.frames().iter().enumerate() {
        for (layer, cel) in frame.cels() {
            let name = sprite.layer(*layer).map_or("", Layer::name);
            data.push((
                format!("the cel of layer \"{name}\" in frame {}", index + 1),
                &cel.user_data,
            ));
        }
    }
    for tag in sprite.tags() {
        data.push((format!("tag \"{}\"", tag.name()), tag.user_data()));
    }
    for slice in sprite.slices() {
        data.push((format!("slice \"{}\"", slice.name()), slice.user_data()));
    }
    for tileset in sprite.tilesets() {
        data.push((
            format!("tileset \"{}\"", tileset.name()),
            tileset.user_data(),
        ));
        for (index, tile) in tileset.tiles().iter().enumerate() {
            data.push((
                format!("tile {index} of tileset \"{}\"", tileset.name()),
                tile.user_data(),
            ));
        }
    }
    let files = sprite.external_files();
    let mut warnings = Vec::new();
    for (owner, data) in data {
        for &key in data.properties().keys() {
            let named = files
                .get(key)
                .is_some_and(|entry| entry.kind == ExternalKind::Properties);
            if key != 0 && !named {
                warnings.push(format!(
                    "the properties of {owner} use extension {key}, which the file does not name"
                ));
            }
        }
    }
    warnings
}

/// A version 4 UUID for a layer saved without one, the same on every save
/// and different from every UUID in `taken`.
fn derived_uuid(layer: LayerId, taken: &BTreeSet<[u8; 16]>) -> [u8; 16] {
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&layer, &mut hasher);
    let mut state = std::hash::Hasher::finish(&hasher);
    loop {
        let mut uuid = [0; 16];
        for half in uuid.chunks_mut(8) {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            half.copy_from_slice(&(z ^ (z >> 31)).to_le_bytes());
        }
        uuid[6] = (uuid[6] & 0x0f) | 0x40;
        uuid[8] = (uuid[8] & 0x3f) | 0x80;
        if !taken.contains(&uuid) {
            return uuid;
        }
    }
}

fn read_cel(
    chunk: &mut Bytes<'_>,
    depth: Depth,
    total: &mut usize,
    scratch: &mut Vec<u8>,
) -> Result<(u16, Cel)> {
    let layer = chunk.u16()?;
    let x = chunk.i16()?;
    let y = chunk.i16()?;
    let opacity = chunk.u8()?;
    let kind = chunk.u16()?;
    let z = chunk.i16()?;
    chunk.skip(5)?;
    let data = match kind {
        1 => {
            let link = chunk.u16()?;
            if !chunk.remaining.is_empty() {
                return Err(Error::Invalid("trailing bytes in ASE linked cel"));
            }
            CelData::Link(link)
        }
        0 | 2 => {
            let width = chunk.u16()?;
            let height = chunk.u16()?;
            if width > pixelee_core::MAX_IMAGE_DIMENSION
                || height > pixelee_core::MAX_IMAGE_DIMENSION
            {
                return Err(Error::Invalid("ASE cel dimensions exceed the image limits"));
            }
            let length = usize::from(width) * usize::from(height) * depth.channels();
            if length > pixelee_core::MAX_IMAGE_BYTES || *total + length > MAX_DECODED_BYTES {
                return Err(Error::Invalid("ASE cel data exceeds the image limits"));
            }
            *total += length;
            let mut image = Image::blank(width, height, depth, 0)?;
            if kind == 0 {
                image.replace_bytes(chunk.take(length)?)?;
                if !chunk.remaining.is_empty() {
                    return Err(Error::Invalid("trailing bytes in ASE raw cel"));
                }
            } else {
                // Reserve one byte to distinguish an exact output from an overlong stream.
                let required = length + 1;
                if scratch.len() < required {
                    scratch.resize(required, 0);
                }
                let mut decoder = Decompress::new(true);
                let status = decoder
                    .decompress(
                        chunk.remaining,
                        &mut scratch[..required],
                        FlushDecompress::Finish,
                    )
                    .map_err(|_| Error::Invalid("invalid zlib stream in ASE cel"))?;
                if status != Status::StreamEnd || decoder.total_out() != length as u64 {
                    return Err(Error::Invalid("wrong decompressed size for ASE cel"));
                }
                image.replace_bytes(&scratch[..length])?;
            }
            CelData::Pixels(image)
        }
        3 => {
            let width = chunk.u16()?;
            let height = chunk.u16()?;
            let bits_per_tile = chunk.u16()?;
            let id_mask = chunk.u32()?;
            let x_mask = chunk.u32()?;
            let y_mask = chunk.u32()?;
            let d_mask = chunk.u32()?;
            chunk.skip(10)?;
            let masks = TileMasks::new(bits_per_tile, id_mask, x_mask, y_mask, d_mask)?;
            let bytes_per_tile = usize::from(bits_per_tile / 8);
            let count = usize::from(width) * usize::from(height);
            let length = count
                .checked_mul(bytes_per_tile)
                .ok_or(Error::Invalid("ASE tilemap dimensions overflow"))?;
            if length > pixelee_core::MAX_IMAGE_BYTES || *total + length > MAX_DECODED_BYTES {
                return Err(Error::Invalid("ASE tilemap data exceeds the image limits"));
            }
            *total += length;
            let required = length + 1;
            if scratch.len() < required {
                scratch.resize(required, 0);
            }
            let mut decoder = Decompress::new(true);
            let status = decoder
                .decompress(
                    chunk.remaining,
                    &mut scratch[..required],
                    FlushDecompress::Finish,
                )
                .map_err(|_| Error::Invalid("invalid zlib stream in ASE tilemap cel"))?;
            if status != Status::StreamEnd || decoder.total_out() != length as u64 {
                return Err(Error::Invalid(
                    "wrong decompressed size for ASE tilemap cel",
                ));
            }
            let mut entries = Vec::with_capacity(count);
            for raw in scratch[..length].chunks_exact(bytes_per_tile) {
                let word = match bytes_per_tile {
                    1 => u32::from(raw[0]),
                    2 => u32::from(u16::from_le_bytes([raw[0], raw[1]])),
                    4 => u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
                    _ => unreachable!("validated bits_per_tile"),
                };
                entries.push(masks.decode_word(word));
            }
            CelData::Tilemap(Tilemap::with_masks(width, height, masks, entries)?)
        }
        _ => {
            return Err(Error::Unsupported(format!(
                "unsupported ASE cel type {kind}"
            )));
        }
    };
    Ok((
        layer,
        Cel {
            x,
            y,
            z,
            opacity,
            data,
            user_data: UserData::default(),
        },
    ))
}

fn empty_entry() -> PaletteEntry {
    PaletteEntry {
        color: [0, 0, 0, 255],
        name: None,
    }
}

fn read_palette(chunk: &mut Bytes<'_>, entries: &mut Vec<PaletteEntry>) -> Result<()> {
    let size = chunk.u32()? as usize;
    let from = chunk.u32()? as usize;
    let to = chunk.u32()? as usize;
    chunk.skip(8)?;
    if size > MAX_PALETTE || from > to || to >= size || (to - from + 1) > chunk.remaining.len() / 6
    {
        return Err(Error::Invalid("invalid ASE palette range"));
    }
    entries.resize(size, empty_entry());
    for entry in &mut entries[from..=to] {
        let flags = chunk.u16()?;
        let color = chunk.array()?;
        let name = if flags & 1 != 0 {
            Some(chunk.string()?)
        } else {
            None
        };
        *entry = PaletteEntry { color, name };
    }
    Ok(())
}

fn read_old_palette(
    chunk: &mut Bytes<'_>,
    entries: &mut Vec<PaletteEntry>,
    six_bits: bool,
) -> Result<()> {
    let packets = chunk.u16()?;
    let mut index = 0;
    for _ in 0..packets {
        index += usize::from(chunk.u8()?);
        let length = match chunk.u8()? {
            0 => 256,
            count => usize::from(count),
        };
        let end = index + length;
        if end > 256 {
            return Err(Error::Invalid("invalid legacy ASE palette packet"));
        }
        if end > entries.len() {
            entries.resize(end, empty_entry());
        }
        for entry in &mut entries[index..end] {
            let [r, g, b] = chunk.array()?;
            let convert = |value: u8| {
                if six_bits {
                    (value.min(63) << 2) | (value.min(63) >> 4)
                } else {
                    value
                }
            };
            *entry = PaletteEntry {
                color: [convert(r), convert(g), convert(b), 255],
                name: None,
            };
        }
        index = end;
    }
    Ok(())
}

fn read_tags(chunk: &mut Bytes<'_>, frames: u16, tags: &mut Vec<Tag>) -> Result<()> {
    let count = chunk.u16()?;
    chunk.skip(8)?;
    for _ in 0..count {
        let from = chunk.u16()?;
        let to = chunk.u16()?;
        let direction = chunk.u8()?;
        let repeat = chunk.u16()?;
        chunk.skip(6)?;
        let color = chunk.array()?;
        chunk.skip(1)?;
        let name = chunk.string()?;
        let direction = ASE_DIRECTIONS
            .get(usize::from(direction))
            .copied()
            .ok_or(Error::Invalid("invalid ASE animation tag"))?;
        if to >= frames {
            return Err(Error::Invalid("invalid ASE animation tag"));
        }
        tags.push(Tag::new(name, from, to, direction, repeat, color)?);
    }
    Ok(())
}

fn read_slice(chunk: &mut Bytes<'_>) -> Result<Option<Slice>> {
    let count = chunk.u32()? as usize;
    let flags = chunk.u32()?;
    let reserved = chunk.u32()?;
    let name = chunk.string()?;
    if flags & !(SLICE_HAS_NINE_PATCH | SLICE_HAS_PIVOT) != 0 || reserved != 0 {
        return Ok(None);
    }
    let per_key = 20usize
        + if flags & SLICE_HAS_NINE_PATCH != 0 {
            16
        } else {
            0
        }
        + if flags & SLICE_HAS_PIVOT != 0 { 8 } else { 0 };
    if count.saturating_mul(per_key) > chunk.remaining.len() {
        return Err(Error::Invalid(
            "ASE slice key count exceeds remaining bytes",
        ));
    }
    let mut keys = Vec::with_capacity(count);
    for _ in 0..count {
        let frame = chunk.u32()?;
        let bounds = SliceBounds::new(chunk.i32()?, chunk.i32()?, chunk.u32()?, chunk.u32()?);
        let mut key = SliceKey::new(frame, bounds);
        if flags & SLICE_HAS_NINE_PATCH != 0 {
            key.set_center(Some(SliceCenter::new(
                chunk.i32()?,
                chunk.i32()?,
                chunk.u32()?,
                chunk.u32()?,
            )));
        }
        if flags & SLICE_HAS_PIVOT != 0 {
            key.set_pivot(Some(SlicePivot::new(chunk.i32()?, chunk.i32()?)));
        }
        keys.push(key);
    }
    if !chunk.remaining.is_empty() {
        return Ok(None);
    }
    Ok(Some(Slice::with_keys(name, keys)))
}

fn read_tileset(chunk: &mut Bytes<'_>, depth: Depth, total: &mut usize) -> Result<Option<Tileset>> {
    let id = chunk.u32()?;
    let flags = chunk.u32()?;
    let num_tiles = chunk.u32()?;
    let tile_width = chunk.u16()?;
    let tile_height = chunk.u16()?;
    let base_index = chunk.i16()?;
    let reserved = chunk.array::<14>()?;
    let name = chunk.string()?;
    if flags & !TILESET_KNOWN_FLAGS != 0 || reserved != [0; 14] {
        return Ok(None);
    }
    if tile_width == 0
        || tile_height == 0
        || tile_width > pixelee_core::MAX_IMAGE_DIMENSION
        || tile_height > pixelee_core::MAX_IMAGE_DIMENSION
    {
        return Err(Error::Invalid("ASE tileset tile size is out of bounds"));
    }
    let external = if flags & TILESET_FLAG_EXTERNAL != 0 {
        Some(ExternalTileset {
            file_id: chunk.u32()?,
            tileset_id: chunk.u32()?,
        })
    } else {
        None
    };
    let tiles = if flags & TILESET_FLAG_EMBEDDED != 0 {
        let compressed_len = chunk.u32()? as usize;
        let compressed = chunk.take(compressed_len)?;
        if !chunk.remaining.is_empty() {
            return Ok(None);
        }
        let tile_pixels_len = usize::from(tile_width) * usize::from(tile_height) * depth.channels();
        let tile_count = usize::try_from(num_tiles)
            .map_err(|_| Error::Invalid("ASE tileset count exceeds limits"))?;
        let total_len = tile_count
            .checked_mul(tile_pixels_len)
            .ok_or(Error::Invalid("ASE tileset exceeds size limits"))?;
        if total_len > pixelee_core::MAX_IMAGE_BYTES || *total + total_len > MAX_DECODED_BYTES {
            return Err(Error::Invalid("ASE tileset data exceeds the image limits"));
        }
        *total += total_len;
        let mut raw = vec![0u8; total_len + 1];
        let mut decoder = Decompress::new(true);
        let status = decoder
            .decompress(compressed, &mut raw, FlushDecompress::Finish)
            .map_err(|_| Error::Invalid("invalid zlib stream in ASE tileset"))?;
        if status != Status::StreamEnd || decoder.total_out() != total_len as u64 {
            return Err(Error::Invalid("wrong decompressed size for ASE tileset"));
        }
        let mut tiles = Vec::with_capacity(tile_count);
        for chunk_bytes in raw[..total_len].chunks_exact(tile_pixels_len) {
            let image = Image::from_bytes(tile_width, tile_height, depth, chunk_bytes.to_vec())?;
            tiles.push(Tile::new(image));
        }
        tiles
    } else {
        if !chunk.remaining.is_empty() {
            return Ok(None);
        }
        if num_tiles > MAX_EXTERNAL_TILES {
            return Err(Error::Invalid("ASE external tileset exceeds tile limit"));
        }
        (0..num_tiles).map(|_| Tile::metadata_only()).collect()
    };
    Ok(Some(Tileset::from_parts(
        id,
        name,
        flags,
        base_index,
        tile_width,
        tile_height,
        depth,
        external,
        tiles,
    )?))
}

fn read_user_data(chunk: &mut Bytes<'_>) -> Result<(UserData, bool)> {
    let flags = chunk.u32()?;
    let text = if flags & 1 != 0 {
        Some(chunk.string()?)
    } else {
        None
    };
    let color = if flags & 2 != 0 {
        Some(chunk.array()?)
    } else {
        None
    };
    let mut data = UserData::new(text, color);
    if flags & 4 != 0 {
        let block_size = chunk.u32()?;
        if block_size < 8 {
            return Err(Error::Invalid(
                "invalid ASE user data properties block size",
            ));
        }
        let mut block = Bytes::new(chunk.take((block_size - 4) as usize)?);
        let map_count = block.u32()?;
        if (map_count as usize).saturating_mul(8) > block.remaining.len() {
            return Err(Error::Invalid("ASE user data map count exceeds block size"));
        }
        let mut maps = PropertyMaps::new();
        for _ in 0..map_count {
            let key = block.u32()?;
            let map = read_property_map(&mut block, 0)?;
            if maps.insert(key, map).is_some() {
                return Err(Error::Invalid("duplicate ASE user data property map key"));
            }
        }
        if !block.remaining.is_empty() {
            return Err(Error::Invalid(
                "trailing bytes in ASE user data properties block",
            ));
        }
        data.set_properties(maps)?;
    }
    Ok((data, flags & !7 != 0 || !chunk.remaining.is_empty()))
}

fn read_property_map(bytes: &mut Bytes<'_>, depth: usize) -> Result<PropertyMap> {
    if depth > MAX_PROPERTY_DEPTH {
        return Err(Error::Invalid(
            "ASE user property nesting exceeds 128 levels",
        ));
    }
    let count = bytes.u32()?;
    if (count as usize).saturating_mul(4) > bytes.remaining.len() {
        return Err(Error::Invalid("ASE property count exceeds remaining bytes"));
    }
    let mut map = PropertyMap::new();
    for _ in 0..count {
        let name = bytes.string()?;
        let prop_type = bytes.u16()?;
        let value = read_property_value(bytes, prop_type, depth)?;
        if map.insert(name, value).is_some() {
            return Err(Error::Invalid("duplicate ASE property key in map"));
        }
    }
    Ok(map)
}

fn read_property_value(
    bytes: &mut Bytes<'_>,
    prop_type: u16,
    depth: usize,
) -> Result<PropertyValue> {
    match prop_type {
        0x0001 => Ok(PropertyValue::Bool(bytes.u8()? != 0)),
        0x0002 => Ok(PropertyValue::I8(bytes.i8()?)),
        0x0003 => Ok(PropertyValue::U8(bytes.u8()?)),
        0x0004 => Ok(PropertyValue::I16(bytes.i16()?)),
        0x0005 => Ok(PropertyValue::U16(bytes.u16()?)),
        0x0006 => Ok(PropertyValue::I32(bytes.i32()?)),
        0x0007 => Ok(PropertyValue::U32(bytes.u32()?)),
        0x0008 => Ok(PropertyValue::I64(bytes.i64()?)),
        0x0009 => Ok(PropertyValue::U64(bytes.u64()?)),
        0x000A => Ok(PropertyValue::Fixed(bytes.i32()?)),
        0x000B => Ok(PropertyValue::F32(f32::from_le_bytes(bytes.array()?))),
        0x000C => Ok(PropertyValue::F64(f64::from_le_bytes(bytes.array()?))),
        0x000D => Ok(PropertyValue::String(bytes.string()?)),
        0x000E => Ok(PropertyValue::Point(PropertyPoint {
            x: bytes.i32()?,
            y: bytes.i32()?,
        })),
        0x000F => Ok(PropertyValue::Size(PropertySize {
            w: bytes.i32()?,
            h: bytes.i32()?,
        })),
        0x0010 => Ok(PropertyValue::Rect(PropertyRect {
            x: bytes.i32()?,
            y: bytes.i32()?,
            w: bytes.i32()?,
            h: bytes.i32()?,
        })),
        0x0011 => {
            if depth >= MAX_PROPERTY_DEPTH {
                return Err(Error::Invalid(
                    "ASE user property nesting exceeds 128 levels",
                ));
            }
            let len = bytes.u32()? as usize;
            let elem_type = bytes.u16()?;
            if elem_type != 0 && !(0x0001..=0x0013).contains(&elem_type) {
                return Err(Error::Invalid("unknown ASE user property type"));
            }
            let min_item_bytes = if elem_type == 0 { 2usize } else { 1usize };
            if len.saturating_mul(min_item_bytes) > bytes.remaining.len() {
                return Err(Error::Invalid(
                    "ASE property vector length exceeds remaining bytes",
                ));
            }
            let mut items = Vec::with_capacity(len);
            for _ in 0..len {
                let item_type = if elem_type == 0 {
                    bytes.u16()?
                } else {
                    elem_type
                };
                items.push(read_property_value(bytes, item_type, depth + 1)?);
            }
            Ok(PropertyValue::Vector(items))
        }
        0x0012 => {
            if depth >= MAX_PROPERTY_DEPTH {
                return Err(Error::Invalid(
                    "ASE user property nesting exceeds 128 levels",
                ));
            }
            Ok(PropertyValue::Map(read_property_map(bytes, depth + 1)?))
        }
        0x0013 => Ok(PropertyValue::Uuid(bytes.array()?)),
        _ => Err(Error::Invalid("unknown ASE user property type")),
    }
}

pub fn encode(sprite: &Sprite, writer: &mut (impl Write + Seek)) -> Result<()> {
    encode_with_options(sprite, &AseOptions::default(), writer)
}

pub fn encode_with_options(
    sprite: &Sprite,
    options: &AseOptions,
    writer: &mut (impl Write + Seek),
) -> Result<()> {
    let frames = count16(sprite.frames().len())?;
    if frames == 0 || sprite.width == 0 || sprite.height == 0 {
        return Err(Error::Invalid("empty sprite"));
    }
    let start = writer.stream_position()?;
    let mut header = Vec::with_capacity(128);
    push32(&mut header, 0);
    push16(&mut header, MAGIC);
    push16(&mut header, frames);
    push16(&mut header, sprite.width);
    push16(&mut header, sprite.height);
    push16(&mut header, sprite.depth as u16);
    const GROUP_OPACITY_VALID: u32 = 2;
    push32(
        &mut header,
        u32::from(sprite.layer_opacity_valid)
            | if sprite.group_opacity_valid {
                GROUP_OPACITY_VALID
            } else {
                0
            }
            | if sprite.layer_uuids() { LAYER_UUIDS } else { 0 },
    );
    push16(&mut header, sprite.frames()[0].duration());
    header.extend_from_slice(&[0; 8]);
    header.extend_from_slice(&[sprite.transparent, 0, 0, 0]);
    push16(
        &mut header,
        u16::try_from(sprite.palette(0).len()).unwrap_or(0),
    );
    header.extend_from_slice(&sprite.pixel_ratio().as_array());
    let grid = sprite.grid();
    let grid_x =
        i16::try_from(grid.x()).map_err(|_| Error::Invalid("grid X outside ASE i16 range"))?;
    let grid_y =
        i16::try_from(grid.y()).map_err(|_| Error::Invalid("grid Y outside ASE i16 range"))?;
    push16(&mut header, grid_x as u16);
    push16(&mut header, grid_y as u16);
    push16(&mut header, grid.width());
    push16(&mut header, grid.height());
    header.resize(128, 0);
    writer.write_all(&header)?;

    let uuids = layer_uuids(sprite);
    let (files, keys) = saved_extensions(sprite)?;
    let layer_indices: BTreeMap<_, _> = sprite
        .layers()
        .iter()
        .enumerate()
        .map(|(index, layer)| Ok((layer.id(), count16(index)?)))
        .collect::<Result<_>>()?;
    for (index, frame) in sprite.frames().iter().enumerate() {
        let index = index as u16;
        let mut chunks = Chunks {
            bytes: Vec::new(),
            count: 0,
        };
        if index == 0 {
            if let Some(profile) = sprite.color_profile() {
                chunks.color_profile(profile)?;
            }
            if let Some(palette) = sprite.palettes.get(&index) {
                chunks.palette(palette)?;
            }
            chunks.user_data(&sprite.user_data, false)?;
            if !files.is_empty() {
                chunks.external_files(&files)?;
            }
            for tileset in sprite.tilesets() {
                chunks.tileset(tileset, sprite.depth)?;
            }
            for (layer, uuid) in sprite.layers().iter().zip(&uuids) {
                chunks.layer(layer, *uuid, keys)?;
            }
            if !sprite.tags().is_empty() {
                chunks.tags(sprite.tags())?;
            }
            for slice in sprite.slices() {
                chunks.slice(slice)?;
            }
        } else if let Some(palette) = sprite.palettes.get(&index) {
            chunks.palette(palette)?;
        }
        let mut ordered = Vec::with_capacity(frame.cels().len());
        for (layer, cel) in frame.cels() {
            let position = *layer_indices
                .get(layer)
                .ok_or(Error::Invalid("cel refers to a missing image layer"))?;
            ordered.push((position, cel, frame.cel_extra(*layer)));
        }
        ordered.sort_unstable_by_key(|(position, _, _)| *position);
        for (position, cel, extra) in ordered {
            chunks.cel(position, cel, extra, sprite.depth, options.raw_cels)?;
        }
        for unknown in frame.unknown_chunks() {
            if is_reserved_chunk_kind(unknown.kind()) {
                return Err(Error::Invalid(
                    "unknown ASE chunk uses a reserved chunk type",
                ));
            }
            chunks.push(unknown.kind(), unknown.data())?;
        }
        let mut frame_header = Vec::with_capacity(16);
        push32(&mut frame_header, count32(chunks.bytes.len() + 16)?);
        push16(&mut frame_header, FRAME_MAGIC);
        push16(
            &mut frame_header,
            u16::try_from(chunks.count).unwrap_or(u16::MAX),
        );
        push16(&mut frame_header, frame.duration());
        push16(&mut frame_header, 0);
        push32(&mut frame_header, chunks.count);
        writer.write_all(&frame_header)?;
        writer.write_all(&chunks.bytes)?;
    }
    let end = writer.stream_position()?;
    let length = u32::try_from(end - start)
        .map_err(|_| Error::Invalid("ASE exceeds the file format size limit"))?;
    writer.seek(SeekFrom::Start(start))?;
    writer.write_all(&length.to_le_bytes())?;
    writer.seek(SeekFrom::Start(end))?;
    Ok(())
}

/// The UUID each layer is saved with, in layer order, when the sprite uses
/// them.
fn layer_uuids(sprite: &Sprite) -> Vec<Option<[u8; 16]>> {
    if !sprite.layer_uuids() {
        return vec![None; sprite.layers().len()];
    }
    let mut taken: BTreeSet<[u8; 16]> = sprite.layers().iter().filter_map(Layer::uuid).collect();
    sprite
        .layers()
        .iter()
        .map(|layer| {
            Some(layer.uuid().unwrap_or_else(|| {
                let uuid = derived_uuid(layer.id(), &taken);
                taken.insert(uuid);
                uuid
            }))
        })
        .collect()
}

fn is_reserved_chunk_kind(kind: u16) -> bool {
    matches!(
        kind,
        0x0004
            | 0x000b
            | 0x0011
            | LAYER
            | CEL
            | CEL_EXTRA
            | COLOR_PROFILE
            | EXTERNAL_FILES
            | MASK_DEPRECATED
            | PATH_UNUSED
            | TAGS
            | PALETTE
            | USER_DATA
            | SLICE_DEPRECATED
            | SLICE
            | TILESET
    )
}

struct Chunks {
    bytes: Vec<u8>,
    count: u32,
}

impl Chunks {
    fn push(&mut self, kind: u16, bytes: &[u8]) -> Result<()> {
        push32(&mut self.bytes, count32(bytes.len() + 6)?);
        push16(&mut self.bytes, kind);
        self.bytes.extend_from_slice(bytes);
        self.count += 1;
        Ok(())
    }

    fn color_profile(&mut self, profile: &ColorProfile) -> Result<()> {
        let icc = profile.icc_bytes();
        let mut bytes = Vec::with_capacity(16 + icc.map_or(0, |bytes| 4 + bytes.len()));
        let kind = match profile.kind() {
            ColorProfileKind::Unspecified => 0,
            ColorProfileKind::Srgb => 1,
            ColorProfileKind::Icc => 2,
        };
        push16(&mut bytes, kind);
        let gamma = profile.fixed_gamma();
        push16(
            &mut bytes,
            if gamma.is_some() { FIXED_GAMMA_FLAG } else { 0 },
        );
        push32(
            &mut bytes,
            gamma.map_or(0, |value| (value * FIXED_GAMMA_SCALE) as u32),
        );
        bytes.extend_from_slice(&[0; 8]);
        if let Some(icc) = icc {
            push32(&mut bytes, count32(icc.len())?);
            bytes.extend_from_slice(icc);
        }
        self.push(COLOR_PROFILE, &bytes)
    }

    fn user_data(&mut self, data: &UserData, force: bool) -> Result<()> {
        let has_properties = !data.properties().is_empty();
        let flags = u32::from(data.text.is_some())
            | (u32::from(data.color.is_some()) << 1)
            | (u32::from(has_properties) << 2);
        if flags == 0 && !force {
            return Ok(());
        }
        let mut bytes = Vec::new();
        push32(&mut bytes, flags);
        if let Some(text) = &data.text {
            push_string(&mut bytes, text)?;
        }
        if let Some(color) = &data.color {
            bytes.extend_from_slice(color);
        }
        if has_properties {
            let mut maps_bytes = Vec::new();
            push32(&mut maps_bytes, count32(data.properties().len())?);
            for (&key, map) in data.properties() {
                push32(&mut maps_bytes, key);
                push_property_map(&mut maps_bytes, map, 0)?;
            }
            push32(
                &mut bytes,
                count32(4usize.saturating_add(maps_bytes.len()))?,
            );
            bytes.extend_from_slice(&maps_bytes);
        }
        self.push(USER_DATA, &bytes)
    }

    fn external_files(&mut self, files: &ExternalFiles) -> Result<()> {
        let mut bytes = Vec::new();
        push32(&mut bytes, count32(files.entries().len())?);
        bytes.extend_from_slice(&[0; 8]);
        for entry in files.entries() {
            push32(&mut bytes, entry.id);
            bytes.push(entry.kind.code());
            bytes.extend_from_slice(&[0; 7]);
            push_string(&mut bytes, &entry.name)?;
        }
        self.push(EXTERNAL_FILES, &bytes)
    }

    fn layer(
        &mut self,
        layer: &Layer,
        uuid: Option<[u8; 16]>,
        keys: [Option<u32>; 2],
    ) -> Result<()> {
        let mut bytes = Vec::new();
        push16(&mut bytes, layer.flags().bits());
        let layer_type = if layer.is_group() {
            1
        } else if layer.is_tilemap() {
            2
        } else {
            0
        };
        push16(&mut bytes, layer_type);
        push16(&mut bytes, layer.level());
        bytes.extend_from_slice(&[0; 4]);
        let blend = ASE_BLEND_MODES
            .iter()
            .position(|&mode| mode == layer.blend())
            .ok_or_else(|| Error::Unsupported("cannot encode layer blend mode".into()))?;
        push16(&mut bytes, blend as u16);
        bytes.extend_from_slice(&[layer.opacity(), 0, 0, 0]);
        push_string(&mut bytes, layer.name())?;
        if let Some(tileset_index) = layer.tileset() {
            push32(&mut bytes, tileset_index);
        }
        if let Some(uuid) = uuid {
            bytes.extend_from_slice(&uuid);
        }
        self.push(LAYER, &bytes)?;
        let Some(object) = layer.smart_object_data() else {
            return self.user_data(layer.user_data(), false);
        };
        let mut data = layer.user_data().clone();
        let maps = [
            Some(object.to_properties()),
            object.overrides_to_properties(),
        ];
        for (key, map) in keys.into_iter().zip(maps) {
            if let (Some(key), Some(map)) = (key, map) {
                data.set_property_map(key, map)?;
            }
        }
        self.user_data(&data, false)
    }

    fn palette(&mut self, palette: &[PaletteEntry]) -> Result<()> {
        if palette.is_empty() || palette.len() > MAX_PALETTE {
            return Err(Error::Invalid("invalid palette size"));
        }
        if palette.len() <= 256 {
            let mut legacy = Vec::with_capacity(4 + palette.len() * 3);
            push16(&mut legacy, 1);
            legacy.extend_from_slice(&[0, palette.len() as u8]);
            for entry in palette {
                legacy.extend_from_slice(&entry.color[..3]);
            }
            self.push(0x0004, &legacy)?;
        }
        let mut bytes = Vec::new();
        push32(&mut bytes, count32(palette.len())?);
        push32(&mut bytes, 0);
        push32(&mut bytes, count32(palette.len() - 1)?);
        bytes.extend_from_slice(&[0; 8]);
        for entry in palette {
            push16(&mut bytes, u16::from(entry.name.is_some()));
            bytes.extend_from_slice(&entry.color);
            if let Some(name) = &entry.name {
                push_string(&mut bytes, name)?;
            }
        }
        self.push(PALETTE, &bytes)
    }

    fn tags(&mut self, tags: &[Tag]) -> Result<()> {
        let mut bytes = Vec::new();
        push16(&mut bytes, count16(tags.len())?);
        bytes.extend_from_slice(&[0; 8]);
        for tag in tags {
            push16(&mut bytes, tag.from());
            push16(&mut bytes, tag.to());
            let direction = ASE_DIRECTIONS
                .iter()
                .position(|&mode| mode == tag.direction())
                .ok_or(Error::Invalid("cannot encode animation direction"))?;
            bytes.push(direction as u8);
            push16(&mut bytes, tag.repeat());
            bytes.extend_from_slice(&[0; 6]);
            bytes.extend_from_slice(&tag.legacy_color());
            bytes.push(0);
            push_string(&mut bytes, tag.name())?;
        }
        self.push(TAGS, &bytes)?;
        if let Some(last) = tags
            .iter()
            .rposition(|tag| *tag.user_data() != UserData::default())
        {
            for tag in &tags[..=last] {
                self.user_data(tag.user_data(), true)?;
            }
        }
        Ok(())
    }

    fn slice(&mut self, slice: &Slice) -> Result<()> {
        let has_center = slice.keys().iter().any(|key| key.center().is_some());
        let has_pivot = slice.keys().iter().any(|key| key.pivot().is_some());
        let flags = if has_center { SLICE_HAS_NINE_PATCH } else { 0 }
            | if has_pivot { SLICE_HAS_PIVOT } else { 0 };
        let mut bytes = Vec::new();
        push32(&mut bytes, count32(slice.keys().len())?);
        push32(&mut bytes, flags);
        push32(&mut bytes, 0);
        push_string(&mut bytes, slice.name())?;
        for key in slice.keys() {
            push32(&mut bytes, key.frame());
            let bounds = key.bounds();
            bytes.extend_from_slice(&bounds.x().to_le_bytes());
            bytes.extend_from_slice(&bounds.y().to_le_bytes());
            push32(&mut bytes, bounds.width());
            push32(&mut bytes, bounds.height());
            if has_center {
                let center = key.center().unwrap_or(SliceCenter::new(0, 0, 0, 0));
                bytes.extend_from_slice(&center.x().to_le_bytes());
                bytes.extend_from_slice(&center.y().to_le_bytes());
                push32(&mut bytes, center.width());
                push32(&mut bytes, center.height());
            }
            if has_pivot {
                let pivot = key.pivot().unwrap_or(SlicePivot::new(0, 0));
                bytes.extend_from_slice(&pivot.x().to_le_bytes());
                bytes.extend_from_slice(&pivot.y().to_le_bytes());
            }
        }
        self.push(SLICE, &bytes)?;
        self.user_data(slice.user_data(), false)
    }

    fn tileset(&mut self, tileset: &Tileset, depth: Depth) -> Result<()> {
        if tileset.depth() != depth {
            return Err(Error::Invalid(
                "ASE tileset depth differs from the sprite depth",
            ));
        }
        let mut bytes = Vec::new();
        push32(&mut bytes, tileset.id());
        push32(&mut bytes, tileset.flags());
        push32(&mut bytes, count32(tileset.tiles().len())?);
        push16(&mut bytes, tileset.tile_width());
        push16(&mut bytes, tileset.tile_height());
        bytes.extend_from_slice(&tileset.base_index().to_le_bytes());
        bytes.extend_from_slice(&[0; 14]);
        push_string(&mut bytes, tileset.name())?;
        if let Some(ext) = tileset.external() {
            push32(&mut bytes, ext.file_id);
            push32(&mut bytes, ext.tileset_id);
        }
        if tileset.flags() & TILESET_FLAG_EMBEDDED != 0 {
            let mut raw = Vec::new();
            for tile in tileset.tiles() {
                let img = tile.image().ok_or(Error::Invalid(
                    "embedded tileset requires pixel data on every tile",
                ))?;
                raw.extend_from_slice(&img.to_bytes());
            }
            let mut compressor = ZlibEncoder::new(Vec::new(), Compression::default());
            compressor.write_all(&raw)?;
            let compressed = compressor.finish()?;
            push32(&mut bytes, count32(compressed.len())?);
            bytes.extend_from_slice(&compressed);
        }
        self.push(TILESET, &bytes)?;
        let last_tile_ud = tileset
            .tiles()
            .iter()
            .rposition(|tile| *tile.user_data() != UserData::default());
        if last_tile_ud.is_some() || *tileset.user_data() != UserData::default() {
            self.user_data(tileset.user_data(), last_tile_ud.is_some())?;
            if let Some(last) = last_tile_ud {
                for tile in &tileset.tiles()[..=last] {
                    self.user_data(tile.user_data(), true)?;
                }
            }
        }
        Ok(())
    }

    fn cel_extra(&mut self, extra: &CelExtra) -> Result<()> {
        let mut bytes = Vec::with_capacity(36);
        push32(&mut bytes, extra.flags());
        bytes.extend_from_slice(&extra.precise_x().to_le_bytes());
        bytes.extend_from_slice(&extra.precise_y().to_le_bytes());
        bytes.extend_from_slice(&extra.precise_width().to_le_bytes());
        bytes.extend_from_slice(&extra.precise_height().to_le_bytes());
        bytes.extend_from_slice(&[0; 16]);
        self.push(CEL_EXTRA, &bytes)
    }

    fn cel(
        &mut self,
        layer: u16,
        cel: &Cel,
        extra: Option<&CelExtra>,
        depth: Depth,
        raw_cels: bool,
    ) -> Result<()> {
        let mut bytes = Vec::new();
        push16(&mut bytes, layer);
        bytes.extend_from_slice(&cel.x.to_le_bytes());
        bytes.extend_from_slice(&cel.y.to_le_bytes());
        bytes.push(cel.opacity);
        let kind = match &cel.data {
            CelData::Link(_) => 1,
            CelData::Pixels(_) if raw_cels => 0,
            CelData::Pixels(_) => 2,
            CelData::Tilemap(_) => 3,
        };
        push16(&mut bytes, kind);
        bytes.extend_from_slice(&cel.z.to_le_bytes());
        bytes.extend_from_slice(&[0; 5]);
        match &cel.data {
            CelData::Link(frame) => push16(&mut bytes, *frame),
            CelData::Pixels(image) => {
                if image.depth() != depth {
                    return Err(Error::Invalid(
                        "ASE cel depth differs from the sprite depth",
                    ));
                }
                push16(&mut bytes, image.width());
                push16(&mut bytes, image.height());
                if raw_cels {
                    bytes.extend_from_slice(&image.to_bytes());
                } else {
                    let mut compressor = ZlibEncoder::new(bytes, Compression::default());
                    compressor.write_all(&image.to_bytes())?;
                    bytes = compressor.finish()?;
                }
            }
            CelData::Tilemap(map) => {
                let masks = map.masks();
                push16(&mut bytes, map.width());
                push16(&mut bytes, map.height());
                push16(&mut bytes, masks.bits_per_tile());
                push32(&mut bytes, masks.id_mask());
                push32(&mut bytes, masks.x_mask());
                push32(&mut bytes, masks.y_mask());
                push32(&mut bytes, masks.d_mask());
                bytes.extend_from_slice(&[0; 10]);
                let mut raw = Vec::new();
                for &entry in map.tiles() {
                    let word = masks.encode_word(entry)?;
                    match masks.bits_per_tile() {
                        8 => raw.push(word as u8),
                        16 => raw.extend_from_slice(&(word as u16).to_le_bytes()),
                        32 => raw.extend_from_slice(&word.to_le_bytes()),
                        _ => unreachable!("validated bits_per_tile"),
                    }
                }
                let mut compressor = ZlibEncoder::new(bytes, Compression::default());
                compressor.write_all(&raw)?;
                bytes = compressor.finish()?;
            }
        }
        self.push(CEL, &bytes)?;
        if let Some(extra) = extra {
            self.cel_extra(extra)?;
        }
        self.user_data(&cel.user_data, false)
    }
}

fn property_type_id(prop_type: PropertyType) -> u16 {
    match prop_type {
        PropertyType::Bool => 0x0001,
        PropertyType::I8 => 0x0002,
        PropertyType::U8 => 0x0003,
        PropertyType::I16 => 0x0004,
        PropertyType::U16 => 0x0005,
        PropertyType::I32 => 0x0006,
        PropertyType::U32 => 0x0007,
        PropertyType::I64 => 0x0008,
        PropertyType::U64 => 0x0009,
        PropertyType::Fixed => 0x000A,
        PropertyType::F32 => 0x000B,
        PropertyType::F64 => 0x000C,
        PropertyType::String => 0x000D,
        PropertyType::Point => 0x000E,
        PropertyType::Size => 0x000F,
        PropertyType::Rect => 0x0010,
        PropertyType::Vector => 0x0011,
        PropertyType::Map => 0x0012,
        PropertyType::Uuid => 0x0013,
    }
}

fn push_property_map(bytes: &mut Vec<u8>, map: &PropertyMap, depth: usize) -> Result<()> {
    if depth > MAX_PROPERTY_DEPTH {
        return Err(Error::Invalid(
            "ASE user property nesting exceeds 128 levels",
        ));
    }
    push32(bytes, count32(map.len())?);
    for (name, value) in map {
        push_string(bytes, name)?;
        push16(bytes, property_type_id(value.property_type()));
        push_property_payload(bytes, value, depth)?;
    }
    Ok(())
}

fn push_property_payload(bytes: &mut Vec<u8>, value: &PropertyValue, depth: usize) -> Result<()> {
    match value {
        PropertyValue::Bool(v) => bytes.push(u8::from(*v)),
        PropertyValue::I8(v) => bytes.push(*v as u8),
        PropertyValue::U8(v) => bytes.push(*v),
        PropertyValue::I16(v) => bytes.extend_from_slice(&v.to_le_bytes()),
        PropertyValue::U16(v) => push16(bytes, *v),
        PropertyValue::I32(v) => bytes.extend_from_slice(&v.to_le_bytes()),
        PropertyValue::U32(v) => push32(bytes, *v),
        PropertyValue::I64(v) => bytes.extend_from_slice(&v.to_le_bytes()),
        PropertyValue::U64(v) => bytes.extend_from_slice(&v.to_le_bytes()),
        PropertyValue::Fixed(v) => bytes.extend_from_slice(&v.to_le_bytes()),
        PropertyValue::F32(v) => bytes.extend_from_slice(&v.to_le_bytes()),
        PropertyValue::F64(v) => bytes.extend_from_slice(&v.to_le_bytes()),
        PropertyValue::String(s) => push_string(bytes, s)?,
        PropertyValue::Point(p) => {
            bytes.extend_from_slice(&p.x.to_le_bytes());
            bytes.extend_from_slice(&p.y.to_le_bytes());
        }
        PropertyValue::Size(s) => {
            bytes.extend_from_slice(&s.w.to_le_bytes());
            bytes.extend_from_slice(&s.h.to_le_bytes());
        }
        PropertyValue::Rect(r) => {
            bytes.extend_from_slice(&r.x.to_le_bytes());
            bytes.extend_from_slice(&r.y.to_le_bytes());
            bytes.extend_from_slice(&r.w.to_le_bytes());
            bytes.extend_from_slice(&r.h.to_le_bytes());
        }
        PropertyValue::Vector(items) => {
            if depth >= MAX_PROPERTY_DEPTH {
                return Err(Error::Invalid(
                    "ASE user property nesting exceeds 128 levels",
                ));
            }
            push32(bytes, count32(items.len())?);
            let common = items
                .first()
                .map(PropertyValue::property_type)
                .filter(|first| items.iter().all(|item| item.property_type() == *first));
            match common {
                Some(ty) => {
                    push16(bytes, property_type_id(ty));
                    for item in items {
                        push_property_payload(bytes, item, depth + 1)?;
                    }
                }
                None => {
                    push16(bytes, 0);
                    for item in items {
                        push16(bytes, property_type_id(item.property_type()));
                        push_property_payload(bytes, item, depth + 1)?;
                    }
                }
            }
        }
        PropertyValue::Map(map) => {
            if depth >= MAX_PROPERTY_DEPTH {
                return Err(Error::Invalid(
                    "ASE user property nesting exceeds 128 levels",
                ));
            }
            push_property_map(bytes, map, depth + 1)?;
        }
        PropertyValue::Uuid(uuid) => bytes.extend_from_slice(uuid),
    }
    Ok(())
}

fn push_string(bytes: &mut Vec<u8>, string: &str) -> Result<()> {
    push16(bytes, count16(string.len())?);
    bytes.extend_from_slice(string.as_bytes());
    Ok(())
}

fn push16(bytes: &mut Vec<u8>, value: u16) {
    bytes.extend_from_slice(&value.to_le_bytes());
}
fn push32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn count16(size: usize) -> Result<u16> {
    u16::try_from(size).map_err(|_| Error::Invalid("ASE field exceeds its 16-bit size limit"))
}

fn count32(size: usize) -> Result<u32> {
    u32::try_from(size).map_err(|_| Error::Invalid("ASE field exceeds its 32-bit size limit"))
}
