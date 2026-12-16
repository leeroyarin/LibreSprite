// SPDX-License-Identifier: GPL-2.0-only

//! Machine-readable document-state JSON (schema version 1) and FNV-1a
//! pixel-rectangle hashing for headless checks and the UI test harness.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::Document;
use pixelee_core::{Depth, Layer, LayerId, Rect, Sprite};

pub const STATE_JSON_VERSION: u32 = 1;
pub const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
pub const FNV1A_PRIME: u64 = 0x0100_0000_01b3;

const RESERVED_SECTIONS: [&str; 6] = [
    "version",
    "uiAvailable",
    "sprite",
    "layers",
    "activeLayer",
    "tool",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateLayerKind {
    Group,
    Image,
    Other,
}

impl StateLayerKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Group => "group",
            Self::Image => "image",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateLayer {
    pub name: String,
    pub kind: StateLayerKind,
    pub visible: bool,
    pub editable: bool,
    pub active: bool,
    pub cel: Option<Rect>,
}

impl StateLayer {
    pub fn from_layer(sprite: &Sprite, frame: u16, layer: &Layer, active: bool) -> Self {
        let kind = if layer.is_group() {
            StateLayerKind::Group
        } else {
            StateLayerKind::Image
        };
        let cel = if kind == StateLayerKind::Image {
            sprite.cel(frame, layer.id()).and_then(|cel| {
                sprite.image(frame, layer.id()).map(|image| Rect {
                    x: i32::from(cel.x),
                    y: i32::from(cel.y),
                    w: image.width(),
                    h: image.height(),
                })
            })
        } else {
            None
        };
        Self {
            name: layer.name().to_owned(),
            kind,
            visible: layer.visible(),
            editable: layer.editable(),
            active,
            cel,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateSprite {
    pub width: u16,
    pub height: u16,
    pub frames: usize,
    pub frame: u16,
    pub filename: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    pub fn write_to(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Int(value) => {
                let _ = write!(out, "{value}");
            }
            Self::Float(value) => {
                if value.is_finite() {
                    let _ = write!(out, "{value}");
                } else {
                    out.push_str("null");
                }
            }
            Self::String(value) => push_json_string(out, value),
            Self::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    item.write_to(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (index, (key, value)) in map.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    push_json_string(out, key);
                    out.push(':');
                    value.write_to(out);
                }
                out.push('}');
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StateReport {
    pub version: u32,
    pub ui_available: bool,
    pub sprite: Option<StateSprite>,
    pub layers: Vec<StateLayer>,
    pub active_layer: String,
    pub tool: Option<String>,
    sections: BTreeMap<String, JsonValue>,
}

impl StateReport {
    pub fn empty(ui_available: bool, tool: Option<&str>) -> Self {
        Self {
            version: STATE_JSON_VERSION,
            ui_available,
            sprite: None,
            layers: Vec::new(),
            active_layer: String::new(),
            tool: tool.map(str::to_owned),
            sections: BTreeMap::new(),
        }
    }

    pub fn from_document(
        doc: &Document,
        filename: impl Into<String>,
        ui_available: bool,
        tool: Option<&str>,
    ) -> Self {
        Self::from_sprite(
            doc.sprite(),
            doc.frame(),
            doc.layer(),
            filename,
            ui_available,
            tool,
        )
    }

    pub fn from_sprite(
        sprite: &Sprite,
        frame: u16,
        active_layer: Option<LayerId>,
        filename: impl Into<String>,
        ui_available: bool,
        tool: Option<&str>,
    ) -> Self {
        let clamped_frame = if sprite.frames().is_empty() {
            0
        } else {
            frame.min((sprite.frames().len() - 1) as u16)
        };
        let layers = sprite
            .layers()
            .iter()
            .map(|layer| {
                let is_active = active_layer == Some(layer.id());
                StateLayer::from_layer(sprite, clamped_frame, layer, is_active)
            })
            .collect();
        let active_name = active_layer
            .and_then(|id| sprite.layer(id))
            .map(|layer| layer.name().to_owned())
            .unwrap_or_default();
        Self {
            version: STATE_JSON_VERSION,
            ui_available,
            sprite: Some(StateSprite {
                width: sprite.width,
                height: sprite.height,
                frames: sprite.frames().len(),
                frame: clamped_frame,
                filename: filename.into(),
            }),
            layers,
            active_layer: active_name,
            tool: tool.map(str::to_owned),
            sections: BTreeMap::new(),
        }
    }

    pub fn add_section(
        &mut self,
        key: impl Into<String>,
        value: JsonValue,
    ) -> Result<(), &'static str> {
        let key = key.into();
        if RESERVED_SECTIONS.contains(&key.as_str()) {
            return Err("extension section cannot overwrite a generic state key");
        }
        self.sections.insert(key, value);
        Ok(())
    }

    pub fn sections(&self) -> &BTreeMap<String, JsonValue> {
        &self.sections
    }

    pub fn to_json(&self) -> String {
        let mut out = String::from("{");
        let _ = write!(
            out,
            "\"version\":{},\"uiAvailable\":{}",
            self.version, self.ui_available
        );
        out.push_str(",\"sprite\":");
        match &self.sprite {
            Some(sprite) => {
                let _ = write!(
                    out,
                    "{{\"width\":{},\"height\":{},\"frames\":{},\"frame\":{},\"filename\":",
                    sprite.width, sprite.height, sprite.frames, sprite.frame
                );
                push_json_string(&mut out, &sprite.filename);
                out.push('}');
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"layers\":[");
        for (index, layer) in self.layers.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_string(&mut out, &layer.name);
            out.push_str(",\"kind\":");
            push_json_string(&mut out, layer.kind.as_str());
            let _ = write!(
                out,
                ",\"visible\":{},\"editable\":{},\"active\":{}",
                layer.visible, layer.editable, layer.active
            );
            if layer.kind == StateLayerKind::Image {
                let _ = write!(out, ",\"hasCel\":{}", layer.cel.is_some());
                if let Some(cel) = layer.cel {
                    let _ = write!(out, ",\"cel\":[{},{},{},{}]", cel.x, cel.y, cel.w, cel.h);
                }
            } else if let Some(cel) = layer.cel {
                let _ = write!(out, ",\"cel\":[{},{},{},{}]", cel.x, cel.y, cel.w, cel.h);
            }
            out.push('}');
        }
        out.push_str("],\"activeLayer\":");
        push_json_string(&mut out, &self.active_layer);
        out.push_str(",\"tool\":");
        match &self.tool {
            Some(tool) => push_json_string(&mut out, tool),
            None => out.push_str("null"),
        }
        for (key, value) in &self.sections {
            out.push(',');
            push_json_string(&mut out, key);
            out.push(':');
            value.write_to(&mut out);
        }
        out.push('}');
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RectPixelStats {
    pub opaque: u64,
    pub sum: u64,
    pub hash: u64,
}

impl RectPixelStats {
    pub fn hash_hex(&self) -> String {
        format!("{:016x}", self.hash)
    }
}

/// Computes opaque count, RGB sum, and 64-bit FNV-1a hash over `rect` on
/// `(frame, layer)`. Pixels outside the cel count as 0, and the cel's
/// `(x, y)` offset is applied.
pub fn rect_pixel_stats(sprite: &Sprite, frame: u16, layer: LayerId, rect: Rect) -> RectPixelStats {
    let mut hash = FNV1A_OFFSET_BASIS;
    let mut opaque = 0_u64;
    let mut sum = 0_u64;
    let cel = sprite.cel(frame, layer);
    let image = sprite.image(frame, layer);
    let palette = sprite.palette(frame);

    for y in rect.y..rect.y + i32::from(rect.h) {
        for x in rect.x..rect.x + i32::from(rect.w) {
            let mut px = 0_u32;
            if let (Some(cel), Some(image)) = (cel, image) {
                let ix = x - i32::from(cel.x);
                let iy = y - i32::from(cel.y);
                if let (Ok(u), Ok(v)) = (u16::try_from(ix), u16::try_from(iy))
                    && let Some(bytes) = image.pixel(u, v)
                {
                    match sprite.depth {
                        Depth::Rgba => {
                            let [r, g, b, a] = [bytes[0], bytes[1], bytes[2], bytes[3]];
                            px = u32::from_le_bytes([r, g, b, a]);
                            if a > 0 {
                                opaque += 1;
                                sum += u64::from(r) + u64::from(g) + u64::from(b);
                            }
                        }
                        Depth::Grayscale => {
                            let [v, a] = [bytes[0], bytes[1]];
                            px = u32::from_le_bytes([v, a, 0, 0]);
                            if a > 0 {
                                opaque += 1;
                                sum += u64::from(v) * 3;
                            }
                        }
                        Depth::Indexed => {
                            let idx = bytes[0];
                            px = u32::from(idx);
                            if idx != sprite.transparent {
                                opaque += 1;
                                if let Some(entry) = palette.get(usize::from(idx)) {
                                    sum += u64::from(entry.color[0])
                                        + u64::from(entry.color[1])
                                        + u64::from(entry.color[2]);
                                }
                            }
                        }
                    }
                }
            }
            hash ^= u64::from(px);
            hash = hash.wrapping_mul(FNV1A_PRIME);
        }
    }

    RectPixelStats { opaque, sum, hash }
}

pub fn fnv1a_rect_hex(sprite: &Sprite, frame: u16, layer: LayerId, rect: Rect) -> String {
    rect_pixel_stats(sprite, frame, layer, rect).hash_hex()
}

pub(crate) fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
