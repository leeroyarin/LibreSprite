// SPDX-License-Identifier: GPL-2.0-only

use std::collections::BTreeMap;

use pixelee_codecs::Project;
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerFlag, Rect, Sprite};
use pixelee_editor::Document;
use pixelee_editor::state_json::{
    FNV1A_OFFSET_BASIS, FNV1A_PRIME, JsonValue, STATE_JSON_VERSION, StateLayer, StateLayerKind,
    StateReport, fnv1a_rect_hex, rect_pixel_stats,
};

#[derive(Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(i64),
    Float(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn parse(input: &str) -> Self {
        let mut parser = Parser {
            bytes: input.as_bytes(),
            pos: 0,
        };
        let value = parser.value();
        parser.skip_ws();
        assert_eq!(parser.pos, parser.bytes.len(), "trailing JSON bytes");
        value
    }

    fn obj(&self) -> &BTreeMap<String, Json> {
        match self {
            Self::Object(map) => map,
            other => panic!("expected object, got {other:?}"),
        }
    }

    fn arr(&self) -> &[Json] {
        match self {
            Self::Array(items) => items,
            other => panic!("expected array, got {other:?}"),
        }
    }

    fn field(&self, key: &str) -> &Json {
        self.obj()
            .get(key)
            .unwrap_or_else(|| panic!("missing key {key:?}"))
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> u8 {
        self.skip_ws();
        *self.bytes.get(self.pos).expect("unexpected EOF")
    }

    fn take(&mut self, byte: u8) {
        assert_eq!(self.peek(), byte);
        self.pos += 1;
    }

    fn value(&mut self) -> Json {
        match self.peek() {
            b'{' => {
                self.take(b'{');
                let mut map = BTreeMap::new();
                if self.peek() == b'}' {
                    self.pos += 1;
                    return Json::Object(map);
                }
                loop {
                    let key = self.string();
                    self.take(b':');
                    let value = self.value();
                    map.insert(key, value);
                    match self.peek() {
                        b',' => self.pos += 1,
                        b'}' => {
                            self.pos += 1;
                            return Json::Object(map);
                        }
                        other => panic!("unexpected byte {other:#x}"),
                    }
                }
            }
            b'[' => {
                self.take(b'[');
                let mut items = Vec::new();
                if self.peek() == b']' {
                    self.pos += 1;
                    return Json::Array(items);
                }
                loop {
                    items.push(self.value());
                    match self.peek() {
                        b',' => self.pos += 1,
                        b']' => {
                            self.pos += 1;
                            return Json::Array(items);
                        }
                        other => panic!("unexpected byte {other:#x}"),
                    }
                }
            }
            b'"' => Json::String(self.string()),
            b't' => {
                assert!(self.bytes[self.pos..].starts_with(b"true"));
                self.pos += 4;
                Json::Bool(true)
            }
            b'f' => {
                assert!(self.bytes[self.pos..].starts_with(b"false"));
                self.pos += 5;
                Json::Bool(false)
            }
            b'n' => {
                assert!(self.bytes[self.pos..].starts_with(b"null"));
                self.pos += 4;
                Json::Null
            }
            b'-' | b'0'..=b'9' => {
                let start = self.pos;
                if self.bytes[self.pos] == b'-' {
                    self.pos += 1;
                }
                while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    self.pos += 1;
                }
                let mut is_float = false;
                if self.bytes.get(self.pos) == Some(&b'.') {
                    is_float = true;
                    self.pos += 1;
                    while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                        self.pos += 1;
                    }
                }
                if self
                    .bytes
                    .get(self.pos)
                    .is_some_and(|b| matches!(b, b'e' | b'E'))
                {
                    is_float = true;
                    self.pos += 1;
                    if self
                        .bytes
                        .get(self.pos)
                        .is_some_and(|b| matches!(b, b'+' | b'-'))
                    {
                        self.pos += 1;
                    }
                    while self.bytes.get(self.pos).is_some_and(u8::is_ascii_digit) {
                        self.pos += 1;
                    }
                }
                let raw = std::str::from_utf8(&self.bytes[start..self.pos]).unwrap();
                if is_float {
                    Json::Float(raw.parse().unwrap())
                } else {
                    Json::Number(raw.parse().unwrap())
                }
            }
            other => panic!("unexpected byte {other:#x}"),
        }
    }

    fn string(&mut self) -> String {
        self.take(b'"');
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            match b {
                b'"' => return out,
                b'\\' => {
                    let esc = self.bytes[self.pos];
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex =
                                std::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).unwrap();
                            self.pos += 4;
                            let code = u32::from_str_radix(hex, 16).unwrap();
                            out.push(char::from_u32(code).unwrap());
                        }
                        other => panic!("unknown escape \\{}", other as char),
                    }
                }
                other => out.push(other as char),
            }
        }
        panic!("unterminated string");
    }
}

#[test]
fn state_json_generic_schema() {
    let mut sprite = Sprite::empty(12, 8, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    let base = sprite.add_layer(Layer::image("Base"), 0).unwrap();
    let empty_layer = sprite.add_layer(Layer::image("Ink"), 0).unwrap();
    sprite.set_layer_visible(empty_layer, false).unwrap();
    sprite
        .edit_layer(empty_layer, |layer| {
            layer.set_flag(LayerFlag::Editable, false)
        })
        .unwrap();

    let img = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
    let mut cel = Cel::image(img);
    cel.x = 4;
    cel.y = -1;
    sprite.set_cel(0, base, cel).unwrap();
    let mut link = Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap());
    link.data = CelData::Link(0);
    link.x = 5;
    link.y = 2;
    sprite.set_cel(1, base, link).unwrap();

    let mut doc = Document::new(Project::new(sprite));
    doc.set_frame(1);
    doc.set_layer(empty_layer);

    let json =
        StateReport::from_document(&doc, "folder\\hero \"v1\".ase", true, Some("pencil")).to_json();
    let parsed = Json::parse(&json);

    assert_eq!(
        *parsed.field("version"),
        Json::Number(i64::from(STATE_JSON_VERSION))
    );
    assert_eq!(*parsed.field("uiAvailable"), Json::Bool(true));
    assert_eq!(*parsed.field("activeLayer"), Json::String("Ink".into()));
    assert_eq!(*parsed.field("tool"), Json::String("pencil".into()));

    let spr = parsed.field("sprite");
    assert_eq!(*spr.field("width"), Json::Number(12));
    assert_eq!(*spr.field("height"), Json::Number(8));
    assert_eq!(*spr.field("frames"), Json::Number(2));
    assert_eq!(*spr.field("frame"), Json::Number(1));
    assert_eq!(
        *spr.field("filename"),
        Json::String("folder\\hero \"v1\".ase".into())
    );

    let layers = parsed.field("layers").arr();
    assert_eq!(layers.len(), 2);
    assert_eq!(*layers[0].field("name"), Json::String("Base".into()));
    assert_eq!(*layers[0].field("kind"), Json::String("image".into()));
    assert_eq!(*layers[0].field("visible"), Json::Bool(true));
    assert_eq!(*layers[0].field("editable"), Json::Bool(true));
    assert_eq!(*layers[0].field("active"), Json::Bool(false));
    assert_eq!(*layers[0].field("hasCel"), Json::Bool(true));
    assert_eq!(
        layers[0].field("cel").arr(),
        [
            Json::Number(5),
            Json::Number(2),
            Json::Number(3),
            Json::Number(2)
        ]
    );

    assert_eq!(*layers[1].field("name"), Json::String("Ink".into()));
    assert_eq!(*layers[1].field("visible"), Json::Bool(false));
    assert_eq!(*layers[1].field("editable"), Json::Bool(false));
    assert_eq!(*layers[1].field("active"), Json::Bool(true));
    assert_eq!(*layers[1].field("hasCel"), Json::Bool(false));
    assert!(!layers[1].obj().contains_key("cel"));
}

#[test]
fn state_json_without_document() {
    let json = StateReport::empty(false, None).to_json();
    let parsed = Json::parse(&json);
    assert_eq!(*parsed.field("version"), Json::Number(1));
    assert_eq!(*parsed.field("uiAvailable"), Json::Bool(false));
    assert_eq!(*parsed.field("sprite"), Json::Null);
    assert_eq!(parsed.field("layers").arr(), &[]);
    assert_eq!(*parsed.field("activeLayer"), Json::String(String::new()));
    assert_eq!(*parsed.field("tool"), Json::Null);
}

#[test]
fn state_json_layer_kinds() {
    let mut sprite = Sprite::empty(4, 4, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let g_outer = sprite.add_layer(Layer::group("Outer"), 0).unwrap();
    let child = sprite.add_layer(Layer::image("Child"), 1).unwrap();
    let top = sprite.add_layer(Layer::image("Top"), 0).unwrap();

    let mut report = StateReport::from_sprite(&sprite, 0, Some(g_outer), "nested.ase", false, None);
    report.layers.push(StateLayer {
        name: "CustomTile".into(),
        kind: StateLayerKind::Other,
        visible: true,
        editable: true,
        active: false,
        cel: None,
    });

    let parsed = Json::parse(&report.to_json());
    let layers = parsed.field("layers").arr();
    assert_eq!(layers.len(), 4);

    assert_eq!(*layers[0].field("name"), Json::String("Outer".into()));
    assert_eq!(*layers[0].field("kind"), Json::String("group".into()));
    assert_eq!(*layers[0].field("active"), Json::Bool(true));
    assert!(!layers[0].obj().contains_key("hasCel"));

    assert_eq!(*layers[1].field("name"), Json::String("Child".into()));
    assert_eq!(*layers[1].field("kind"), Json::String("image".into()));
    assert_eq!(*layers[1].field("hasCel"), Json::Bool(false));
    assert!(sprite.layer(child).unwrap().level() == 1);

    assert_eq!(*layers[2].field("name"), Json::String("Top".into()));
    assert_eq!(*layers[2].field("kind"), Json::String("image".into()));
    assert!(sprite.layer(top).unwrap().level() == 0);

    assert_eq!(*layers[3].field("name"), Json::String("CustomTile".into()));
    assert_eq!(*layers[3].field("kind"), Json::String("other".into()));
    assert!(!layers[3].obj().contains_key("hasCel"));
}

#[test]
fn state_json_pixel_hash_is_fnv1a() {
    let mut sprite = Sprite::empty(6, 6, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let layer = sprite.add_layer(Layer::image("Paint"), 0).unwrap();
    // 2x2 cel at offset (1, 1) inside a 3x2 query rect (0, 0, 3, 2).
    // Row y=0: (0,0)=0, (1,0)=0, (2,0)=0
    // Row y=1: (0,1)=0, (1,1)=[10,20,30,255], (2,1)=[0,0,0,0] (transparent pixel still hashed!)
    let mut img = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    img.set_pixel(0, 0, &[10, 20, 30, 255]);
    img.set_pixel(1, 0, &[0, 0, 0, 0]);
    img.set_pixel(0, 1, &[99, 99, 99, 255]); // outside rect y=2, must not be included
    let mut cel = Cel::image(img);
    cel.x = 1;
    cel.y = 1;
    sprite.set_cel(0, layer, cel).unwrap();

    let rect = Rect {
        x: 0,
        y: 0,
        w: 3,
        h: 2,
    };
    let stats = rect_pixel_stats(&sprite, 0, layer, rect);
    let mut expected = FNV1A_OFFSET_BASIS;
    let px_vals = [
        0_u32,
        0_u32,
        0_u32,
        0_u32,
        u32::from_le_bytes([10, 20, 30, 255]),
        0_u32,
    ];
    for px in px_vals {
        expected ^= u64::from(px);
        expected = expected.wrapping_mul(FNV1A_PRIME);
    }
    assert_eq!(stats.opaque, 1);
    assert_eq!(stats.sum, 60);
    assert_eq!(stats.hash, expected);
    assert_eq!(stats.hash_hex(), format!("{expected:016x}"));
    assert_eq!(stats.hash_hex().len(), 16);
    assert_eq!(fnv1a_rect_hex(&sprite, 0, layer, rect), stats.hash_hex());

    // An empty cel still hashes 0 for each pixel in the rect.
    let empty_layer = sprite.add_layer(Layer::image("Empty"), 0).unwrap();
    let mut zero_hash = FNV1A_OFFSET_BASIS;
    for _ in 0..6 {
        zero_hash = zero_hash.wrapping_mul(FNV1A_PRIME);
    }
    assert_eq!(
        fnv1a_rect_hex(&sprite, 0, empty_layer, rect),
        format!("{zero_hash:016x}")
    );
}

#[test]
fn state_json_accepts_extension_sections() {
    let sprite = Sprite::blank(4, 4, Depth::Rgba).unwrap();
    let doc = Document::new(Project::new(sprite));
    let mut report = StateReport::from_document(&doc, "scene.ase", false, None);
    let generic_before = Json::parse(&report.to_json());

    // Extension sections cannot clobber generic top-level keys.
    assert!(report.add_section("sprite", JsonValue::Null).is_err());
    assert!(report.add_section("layers", JsonValue::Null).is_err());

    let mut studio = BTreeMap::new();
    studio.insert("open".into(), JsonValue::Bool(true));
    studio.insert("zoom".into(), JsonValue::Float(2.5));
    report
        .add_section("studio", JsonValue::Object(studio))
        .unwrap();
    report
        .add_section("hasSurfaces", JsonValue::Bool(true))
        .unwrap();

    let parsed = Json::parse(&report.to_json());
    assert_eq!(parsed.field("version"), generic_before.field("version"));
    assert_eq!(parsed.field("sprite"), generic_before.field("sprite"));
    assert_eq!(parsed.field("layers"), generic_before.field("layers"));
    assert_eq!(
        parsed.field("activeLayer"),
        generic_before.field("activeLayer")
    );
    assert_eq!(*parsed.field("hasSurfaces"), Json::Bool(true));
    assert_eq!(*parsed.field("studio").field("open"), Json::Bool(true));
    assert_eq!(*parsed.field("studio").field("zoom"), Json::Float(2.5));
}

#[test]
fn state_json_grayscale_indexed_negative_offset_and_escaping() {
    let mut gray = Sprite::empty(4, 4, Depth::Grayscale).unwrap();
    gray.append_frame(100).unwrap();
    let gl = gray.add_layer(Layer::image("G\n\t\x07"), 0).unwrap();
    let mut gimg = Image::blank(2, 1, Depth::Grayscale, 0).unwrap();
    gimg.set_pixel(0, 0, &[120, 255]);
    gimg.set_pixel(1, 0, &[50, 0]);
    let mut gcel = Cel::image(gimg);
    gcel.x = -1;
    gcel.y = 0;
    gray.set_cel(0, gl, gcel).unwrap();

    // Rect (0,0,2,1) samples cel local (1,0)=[50,0] and (2,0)=outside(0).
    let gstats = rect_pixel_stats(
        &gray,
        0,
        gl,
        Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 1,
        },
    );
    assert_eq!(gstats.opaque, 0);
    assert_eq!(gstats.sum, 0);
    let mut g_exp = FNV1A_OFFSET_BASIS;
    for px in [u32::from_le_bytes([50, 0, 0, 0]), 0_u32] {
        g_exp ^= u64::from(px);
        g_exp = g_exp.wrapping_mul(FNV1A_PRIME);
    }
    assert_eq!(gstats.hash, g_exp);

    // Indexed transparent index is hashed into FNV-1a, excluded from opaque count and RGB sum.
    let mut idx = Sprite::empty(2, 1, Depth::Indexed).unwrap();
    idx.transparent = 1;
    idx.append_frame(100).unwrap();
    idx.set_palette(
        0,
        vec![
            pixelee_core::PaletteEntry {
                color: [0, 0, 0, 255],
                name: None,
            },
            pixelee_core::PaletteEntry {
                color: [100, 150, 200, 255],
                name: None,
            },
            pixelee_core::PaletteEntry {
                color: [10, 20, 30, 255],
                name: None,
            },
        ],
    );
    let il = idx.add_layer(Layer::image("I"), 0).unwrap();
    let iimg = Image::from_bytes(2, 1, Depth::Indexed, vec![1, 2]).unwrap();
    idx.set_cel(0, il, Cel::image(iimg)).unwrap();
    let istats = rect_pixel_stats(
        &idx,
        0,
        il,
        Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 1,
        },
    );
    assert_eq!(istats.opaque, 1);
    assert_eq!(istats.sum, 60);
    let mut i_exp = FNV1A_OFFSET_BASIS;
    for px in [1_u32, 2_u32] {
        i_exp ^= u64::from(px);
        i_exp = i_exp.wrapping_mul(FNV1A_PRIME);
    }
    assert_eq!(istats.hash, i_exp);

    // Non-finite float serializes as null, and control characters escape cleanly.
    let mut report = StateReport::from_sprite(&gray, 99, Some(gl), "a\nb", false, None);
    report
        .add_section("nanCheck", JsonValue::Float(f64::NAN))
        .unwrap();
    let parsed = Json::parse(&report.to_json());
    assert_eq!(*parsed.field("sprite").field("frame"), Json::Number(0));
    assert_eq!(
        *parsed.field("sprite").field("filename"),
        Json::String("a\nb".into())
    );
    assert_eq!(
        *parsed.field("layers").arr()[0].field("name"),
        Json::String("G\n\t\x07".into())
    );
    assert_eq!(*parsed.field("nanCheck"), Json::Null);
}
