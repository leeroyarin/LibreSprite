// SPDX-License-Identifier: GPL-2.0-only
// Format references include the original ASE specification, copyright 2001-2015 David Capello.

use crate::{Error, Project, Result};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::ZlibEncoder};
use pixelee_core::{
    BlendMode, Cel, CelData, ColorProfile, ColorProfileKind, Depth, Image, Layer, LayerFlags,
    LayerId, PaletteEntry, Sprite, Tag, TagDirection, UserData,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Seek, SeekFrom, Write};

const MAGIC: u16 = 0xa5e0;
const FRAME_MAGIC: u16 = 0xf1fa;
const LAYER: u16 = 0x2004;
const CEL: u16 = 0x2005;
const COLOR_PROFILE: u16 = 0x2007;
const FIXED_GAMMA_FLAG: u16 = 1;
const FIXED_GAMMA_SCALE: f64 = 65_536.0;
const TAGS: u16 = 0x2018;
const PALETTE: u16 = 0x2019;
const USER_DATA: u16 = 0x2020;
const MAX_PALETTE: usize = 65_536;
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
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.array()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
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
    let pixel_ratio = source.array()?;
    let grid = [source.u16()?, source.u16()?, source.u16()?, source.u16()?];
    source.skip(84)?;

    let mut sprite = Sprite::empty(width, height, depth)?;
    let mut tags = Vec::new();
    sprite.transparent = transparent;
    sprite.pixel_ratio = pixel_ratio.map(|ratio| ratio.max(1));
    sprite.grid = grid;
    sprite.layer_opacity_valid = flags & 1 != 0;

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
                    let (layer, level) = read_layer(&mut chunk)?;
                    anchor = Anchor::Layer(sprite.add_layer(layer, level)?);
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
                }
                COLOR_PROFILE => {
                    if sprite.color_profile().is_none()
                        && let Some(profile) = read_color_profile(&mut chunk)?
                    {
                        sprite.set_color_profile(Some(profile));
                    } else {
                        unhandled.insert(kind);
                        anchor = Anchor::Opaque;
                    }
                }
                TAGS => {
                    let start = tags.len();
                    read_tags(&mut chunk, frames, &mut tags)?;
                    anchor = if tags.len() > start {
                        Anchor::Tag(start)
                    } else {
                        Anchor::Opaque
                    };
                }
                USER_DATA => {
                    let (data, has_properties) = read_user_data(&mut chunk)?;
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
                        Anchor::Opaque => {
                            unhandled.insert(kind);
                        }
                    }
                    if has_properties {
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
                }
                0x0004 | 0x000b | 0x0011 => {}
                _ => {
                    unhandled.insert(kind);
                    anchor = Anchor::Opaque;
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
    Ok(Project {
        source: Some(Source {
            original: sprite.clone(),
            bytes,
            unhandled,
        }),
        source_palette: Vec::new(),
        sprite,
    })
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

fn read_layer(chunk: &mut Bytes<'_>) -> Result<(Layer, u16)> {
    let flags = chunk.u16()?;
    let group = match chunk.u16()? {
        0 => false,
        1 => true,
        kind => {
            return Err(Error::Unsupported(format!(
                "unsupported ASE layer type {kind}"
            )));
        }
    };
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
    let mut layer = if group {
        Layer::group(name)
    } else {
        Layer::image(name)
    };
    layer.set_flags(LayerFlags::from_bits_retain(flags));
    layer.set_blend(blend);
    layer.set_opacity(opacity);
    Ok((layer, level))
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
        1 => CelData::Link(chunk.u16()?),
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
    Ok((
        UserData { text, color },
        flags & !3 != 0 || !chunk.remaining.is_empty(),
    ))
}

pub fn encode(sprite: &Sprite, writer: &mut (impl Write + Seek)) -> Result<()> {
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
    push32(&mut header, u32::from(sprite.layer_opacity_valid));
    push16(&mut header, sprite.frames()[0].duration());
    header.extend_from_slice(&[0; 8]);
    header.extend_from_slice(&[sprite.transparent, 0, 0, 0]);
    push16(
        &mut header,
        u16::try_from(sprite.palette(0).len()).unwrap_or(0),
    );
    header.extend_from_slice(&sprite.pixel_ratio);
    for value in sprite.grid {
        push16(&mut header, value);
    }
    header.resize(128, 0);
    writer.write_all(&header)?;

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
            chunks.user_data(&sprite.user_data, false)?;
            if let Some(profile) = sprite.color_profile() {
                chunks.color_profile(profile)?;
            }
            for layer in sprite.layers() {
                chunks.layer(layer)?;
            }
            if !sprite.tags().is_empty() {
                chunks.tags(sprite.tags())?;
            }
        }
        if let Some(palette) = sprite.palettes.get(&index) {
            chunks.palette(palette)?;
        }
        let mut ordered = Vec::with_capacity(frame.cels().len());
        for (layer, cel) in frame.cels() {
            let position = *layer_indices
                .get(layer)
                .ok_or(Error::Invalid("cel refers to a missing image layer"))?;
            ordered.push((position, cel));
        }
        ordered.sort_unstable_by_key(|(position, _)| *position);
        for (position, cel) in ordered {
            chunks.cel(position, cel, sprite.depth)?;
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
        let flags = u32::from(data.text.is_some()) | (u32::from(data.color.is_some()) << 1);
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
        self.push(USER_DATA, &bytes)
    }

    fn layer(&mut self, layer: &Layer) -> Result<()> {
        let mut bytes = Vec::new();
        push16(&mut bytes, layer.flags().bits());
        push16(&mut bytes, u16::from(layer.is_group()));
        push16(&mut bytes, layer.level());
        bytes.extend_from_slice(&[0; 4]);
        let blend = ASE_BLEND_MODES
            .iter()
            .position(|&mode| mode == layer.blend())
            .ok_or_else(|| Error::Unsupported("cannot encode layer blend mode".into()))?;
        push16(&mut bytes, blend as u16);
        bytes.extend_from_slice(&[layer.opacity(), 0, 0, 0]);
        push_string(&mut bytes, layer.name())?;
        self.push(LAYER, &bytes)?;
        self.user_data(layer.user_data(), false)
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
            bytes.extend_from_slice(&tag.color());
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

    fn cel(&mut self, layer: u16, cel: &Cel, depth: Depth) -> Result<()> {
        let mut bytes = Vec::new();
        push16(&mut bytes, layer);
        bytes.extend_from_slice(&cel.x.to_le_bytes());
        bytes.extend_from_slice(&cel.y.to_le_bytes());
        bytes.push(cel.opacity);
        push16(
            &mut bytes,
            if matches!(cel.data, CelData::Link(_)) {
                1
            } else {
                2
            },
        );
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
                let mut compressor = ZlibEncoder::new(bytes, Compression::default());
                compressor.write_all(&image.to_bytes())?;
                bytes = compressor.finish()?;
            }
        }
        self.push(CEL, &bytes)?;
        self.user_data(&cel.user_data, false)
    }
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
