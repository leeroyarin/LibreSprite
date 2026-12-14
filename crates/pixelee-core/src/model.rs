// SPDX-License-Identifier: GPL-2.0-only

mod layer_edit;
mod palette_edit;
mod timeline_edit;

use std::collections::BTreeMap;

use crate::smart_object::SmartObject;
use crate::{Error, Image, Result, Rgba, Tilemap, UserData};

/// Opaque identity for a layer in one sprite.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct LayerId(pub(crate) u32);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlendMode {
    #[default]
    Normal,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    Addition,
    Subtract,
    Divide,
}

impl BlendMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Multiply => "multiply",
            Self::Screen => "screen",
            Self::Overlay => "overlay",
            Self::Darken => "darken",
            Self::Lighten => "lighten",
            Self::ColorDodge => "color_dodge",
            Self::ColorBurn => "color_burn",
            Self::HardLight => "hard_light",
            Self::SoftLight => "soft_light",
            Self::Difference => "difference",
            Self::Exclusion => "exclusion",
            Self::Hue => "hsl_hue",
            Self::Saturation => "hsl_saturation",
            Self::Color => "hsl_color",
            Self::Luminosity => "hsl_luminosity",
            Self::Addition => "addition",
            Self::Subtract => "subtract",
            Self::Divide => "divide",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayerFlag {
    Visible = 1,
    Editable = 2,
    LockMovement = 4,
    Background = 8,
    PreferLinkedCels = 16,
    Collapsed = 32,
    Reference = 64,
    /// The layer shows a [`SmartObject`]'s rendered source.
    SmartObject = 128,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayerFlags(u16);

impl LayerFlags {
    /// Retains uninterpreted flags when importing a document.
    pub fn from_bits_retain(bits: u16) -> Self {
        Self(bits)
    }

    pub fn bits(self) -> u16 {
        self.0
    }

    pub fn contains(self, flag: LayerFlag) -> bool {
        self.0 & flag as u16 != 0
    }

    pub fn set(&mut self, flag: LayerFlag, value: bool) {
        self.0 = (self.0 & !(flag as u16)) | if value { flag as u16 } else { 0 };
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layer {
    pub(crate) id: LayerId,
    name: String,
    flags: LayerFlags,
    group: bool,
    tileset: Option<u32>,
    level: u16,
    blend: BlendMode,
    opacity: u8,
    user_data: UserData,
    smart_object: Option<Box<SmartObject>>,
    uuid: Option<[u8; 16]>,
}

impl Layer {
    pub fn image(name: impl Into<String>) -> Self {
        let mut flags = LayerFlags(0);
        flags.set(LayerFlag::Visible, true);
        flags.set(LayerFlag::Editable, true);
        Self {
            id: LayerId(0),
            name: name.into(),
            flags,
            group: false,
            tileset: None,
            level: 0,
            blend: BlendMode::Normal,
            opacity: 255,
            user_data: UserData::default(),
            smart_object: None,
            uuid: None,
        }
    }

    /// An image layer whose cels show `smart_object`'s rendered source.
    pub fn smart_object(name: impl Into<String>, smart_object: SmartObject) -> Self {
        let mut layer = Self::image(name);
        layer.flags.set(LayerFlag::SmartObject, true);
        layer.smart_object = Some(Box::new(smart_object));
        layer
    }

    /// An image layer flagged as a non-exported reference guide (`LayerFlag::Reference`).
    pub fn reference(name: impl Into<String>) -> Self {
        let mut layer = Self::image(name);
        layer.flags.set(LayerFlag::Reference, true);
        layer
    }

    pub fn group(name: impl Into<String>) -> Self {
        Self {
            group: true,
            ..Self::image(name)
        }
    }

    pub fn tilemap(name: impl Into<String>, tileset: u32) -> Self {
        Self {
            tileset: Some(tileset),
            ..Self::image(name)
        }
    }

    pub fn id(&self) -> LayerId {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    pub fn flags(&self) -> LayerFlags {
        self.flags
    }

    pub fn set_flags(&mut self, flags: LayerFlags) {
        self.flags = flags;
    }

    pub fn set_flag(&mut self, flag: LayerFlag, value: bool) {
        self.flags.set(flag, value);
    }

    pub fn visible(&self) -> bool {
        self.flags.contains(LayerFlag::Visible)
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.set_flag(LayerFlag::Visible, visible);
    }

    pub fn editable(&self) -> bool {
        self.flags.contains(LayerFlag::Editable)
    }

    pub fn background(&self) -> bool {
        self.flags.contains(LayerFlag::Background)
    }

    pub fn is_group(&self) -> bool {
        self.group
    }

    pub fn is_tilemap(&self) -> bool {
        self.tileset.is_some()
    }

    pub fn tileset(&self) -> Option<u32> {
        self.tileset
    }

    pub fn set_tileset(&mut self, tileset: u32) -> Result<()> {
        if self.tileset.is_none() {
            return Err(Error::Invalid("layer is not a tilemap"));
        }
        self.tileset = Some(tileset);
        Ok(())
    }

    pub(crate) fn make_tilemap(&mut self, tileset: u32) {
        self.tileset = Some(tileset);
    }

    /// The Smart Object data of a Smart Object layer.
    pub fn smart_object_data(&self) -> Option<&SmartObject> {
        self.smart_object.as_deref()
    }

    pub fn smart_object_data_mut(&mut self) -> Option<&mut SmartObject> {
        self.smart_object.as_deref_mut()
    }

    pub fn is_smart_object(&self) -> bool {
        self.smart_object.is_some()
    }

    pub fn is_reference(&self) -> bool {
        self.flags.contains(LayerFlag::Reference)
    }

    pub fn level(&self) -> u16 {
        self.level
    }

    pub(crate) fn set_level(&mut self, level: u16) {
        self.level = level;
    }

    pub fn blend(&self) -> BlendMode {
        self.blend
    }

    pub fn set_blend(&mut self, blend: BlendMode) {
        self.blend = blend;
    }

    pub fn opacity(&self) -> u8 {
        self.opacity
    }

    pub fn set_opacity(&mut self, opacity: u8) {
        self.opacity = opacity;
    }

    pub fn user_data(&self) -> &UserData {
        &self.user_data
    }

    pub fn set_user_data(&mut self, data: UserData) {
        self.user_data = data;
    }

    /// The layer's UUID, if it has one.
    pub fn uuid(&self) -> Option<[u8; 16]> {
        self.uuid
    }

    pub fn set_uuid(&mut self, uuid: Option<[u8; 16]>) {
        self.uuid = uuid;
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CelData {
    Pixels(Image),
    Tilemap(Tilemap),
    Link(u16),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cel {
    pub x: i16,
    pub y: i16,
    pub z: i16,
    pub opacity: u8,
    pub data: CelData,
    pub user_data: UserData,
}

impl Cel {
    pub fn image(image: Image) -> Self {
        Self {
            x: 0,
            y: 0,
            z: 0,
            opacity: 255,
            data: CelData::Pixels(image),
            user_data: UserData::default(),
        }
    }

    pub fn tilemap(tilemap: Tilemap) -> Self {
        Self {
            x: 0,
            y: 0,
            z: 0,
            opacity: 255,
            data: CelData::Tilemap(tilemap),
            user_data: UserData::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CelExtra {
    flags: u32,
    precise_x: i32,
    precise_y: i32,
    precise_width: i32,
    precise_height: i32,
}

impl CelExtra {
    pub fn new(
        flags: u32,
        precise_x: i32,
        precise_y: i32,
        precise_width: i32,
        precise_height: i32,
    ) -> Result<Self> {
        if flags & !1 != 0 {
            return Err(Error::Invalid("unsupported ASE cel extra flags"));
        }
        Ok(Self {
            flags,
            precise_x,
            precise_y,
            precise_width,
            precise_height,
        })
    }

    pub fn precise_bounds(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            flags: 1,
            precise_x: x,
            precise_y: y,
            precise_width: width,
            precise_height: height,
        }
    }

    pub fn flags(&self) -> u32 {
        self.flags
    }

    pub fn has_precise_bounds(&self) -> bool {
        self.flags & 1 != 0
    }

    pub fn precise_x(&self) -> i32 {
        self.precise_x
    }

    pub fn precise_y(&self) -> i32 {
        self.precise_y
    }

    pub fn precise_width(&self) -> i32 {
        self.precise_width
    }

    pub fn precise_height(&self) -> i32 {
        self.precise_height
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnknownChunk {
    kind: u16,
    data: Vec<u8>,
}

impl UnknownChunk {
    pub fn new(kind: u16, data: Vec<u8>) -> Result<Self> {
        if data
            .len()
            .checked_add(6)
            .and_then(|size| u32::try_from(size).ok())
            .is_none()
        {
            return Err(Error::Invalid("unknown ASE chunk exceeds 32-bit size"));
        }
        Ok(Self { kind, data })
    }

    pub fn kind(&self) -> u16 {
        self.kind
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Frame {
    pub(crate) duration: u16,
    pub(crate) cels: BTreeMap<LayerId, Cel>,
    pub(crate) cel_extras: BTreeMap<LayerId, CelExtra>,
    pub(crate) unknown_chunks: Vec<UnknownChunk>,
}

impl Frame {
    pub fn with_duration(duration: u16) -> Self {
        Self {
            duration,
            cels: BTreeMap::new(),
            cel_extras: BTreeMap::new(),
            unknown_chunks: Vec::new(),
        }
    }

    pub fn duration(&self) -> u16 {
        self.duration
    }

    pub fn cels(&self) -> &BTreeMap<LayerId, Cel> {
        &self.cels
    }

    pub fn cel(&self, layer: LayerId) -> Option<&Cel> {
        self.cels.get(&layer)
    }

    pub fn cel_extra(&self, layer: LayerId) -> Option<&CelExtra> {
        self.cel_extras.get(&layer)
    }

    pub fn unknown_chunks(&self) -> &[UnknownChunk] {
        &self.unknown_chunks
    }
}

impl Default for Frame {
    fn default() -> Self {
        Self::with_duration(100)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaletteEntry {
    pub color: Rgba,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TagDirection {
    Forward,
    Reverse,
    PingPong,
    PingPongReverse,
}

impl TagDirection {
    pub fn name(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Reverse => "reverse",
            Self::PingPong => "pingpong",
            Self::PingPongReverse => "pingpong_reverse",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tag {
    name: String,
    from: u16,
    to: u16,
    direction: TagDirection,
    repeat: u16,
    color: [u8; 3],
    user_data: UserData,
}

impl Tag {
    pub fn new(
        name: impl Into<String>,
        from: u16,
        to: u16,
        direction: TagDirection,
        repeat: u16,
        color: [u8; 3],
    ) -> Result<Self> {
        if from > to {
            return Err(Error::Invalid("invalid animation tag range"));
        }
        Ok(Self {
            name: name.into(),
            from,
            to,
            direction,
            repeat,
            color,
            user_data: UserData::default(),
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn from(&self) -> u16 {
        self.from
    }
    pub fn to(&self) -> u16 {
        self.to
    }
    pub fn direction(&self) -> TagDirection {
        self.direction
    }
    pub fn repeat(&self) -> u16 {
        self.repeat
    }
    pub fn color(&self) -> [u8; 3] {
        match self.user_data.color {
            Some([r, g, b, _]) => [r, g, b],
            None => self.color,
        }
    }
    pub fn legacy_color(&self) -> [u8; 3] {
        self.color
    }
    pub fn rgba(&self) -> Rgba {
        self.user_data
            .color
            .unwrap_or([self.color[0], self.color[1], self.color[2], 255])
    }
    pub fn user_data(&self) -> &UserData {
        &self.user_data
    }
    pub fn set_user_data(&mut self, data: UserData) {
        self.user_data = data;
    }
}
