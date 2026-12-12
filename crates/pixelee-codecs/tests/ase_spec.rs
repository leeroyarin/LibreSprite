// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::{Error, Project, ase};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

fn spec_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spec")
}

#[derive(Debug)]
enum Json {
    Null,
    Bool,
    Number(i64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn as_obj(&self) -> &BTreeMap<String, Json> {
        match self {
            Self::Object(map) => map,
            other => panic!("expected JSON object, got {other:?}"),
        }
    }

    fn as_array(&self) -> &[Json] {
        match self {
            Self::Array(items) => items,
            other => panic!("expected JSON array, got {other:?}"),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Self::String(text) => text,
            other => panic!("expected JSON string, got {other:?}"),
        }
    }

    fn as_u32(&self) -> u32 {
        match self {
            Self::Number(value) => u32::try_from(*value).expect("expected non-negative integer"),
            other => panic!("expected JSON integer, got {other:?}"),
        }
    }

    fn field(&self, key: &str) -> &Json {
        self.as_obj()
            .get(key)
            .unwrap_or_else(|| panic!("missing JSON field {key:?}"))
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(input: &'a str) -> Json {
        let mut parser = Self {
            bytes: input.as_bytes(),
            pos: 0,
        };
        let value = parser.value();
        parser.skip_ws();
        assert_eq!(parser.pos, parser.bytes.len(), "trailing JSON data");
        value
    }

    fn skip_ws(&mut self) {
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|byte| byte.is_ascii_whitespace())
        {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> u8 {
        self.skip_ws();
        *self.bytes.get(self.pos).expect("unexpected EOF in JSON")
    }

    fn expect(&mut self, byte: u8) {
        assert_eq!(self.peek(), byte);
        self.pos += 1;
    }

    fn value(&mut self) -> Json {
        match self.peek() {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Json::String(self.string()),
            b't' => {
                assert!(self.bytes[self.pos..].starts_with(b"true"));
                self.pos += 4;
                Json::Bool
            }
            b'f' => {
                assert!(self.bytes[self.pos..].starts_with(b"false"));
                self.pos += 5;
                Json::Bool
            }
            b'n' => {
                assert!(self.bytes[self.pos..].starts_with(b"null"));
                self.pos += 4;
                Json::Null
            }
            b'-' | b'0'..=b'9' => Json::Number(self.number()),
            other => panic!("unexpected JSON byte {other:#x} at {}", self.pos),
        }
    }

    fn object(&mut self) -> Json {
        self.expect(b'{');
        let mut map = BTreeMap::new();
        if self.peek() == b'}' {
            self.pos += 1;
            return Json::Object(map);
        }
        loop {
            let key = self.string();
            self.expect(b':');
            let value = self.value();
            map.insert(key, value);
            match self.peek() {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Json::Object(map);
                }
                other => panic!("expected ',' or '}}', got {other:#x}"),
            }
        }
    }

    fn array(&mut self) -> Json {
        self.expect(b'[');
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
                other => panic!("expected ',' or ']', got {other:#x}"),
            }
        }
    }

    fn string(&mut self) -> String {
        self.expect(b'"');
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let byte = self.bytes[self.pos];
            self.pos += 1;
            match byte {
                b'"' => return out,
                b'\\' => {
                    let escaped = self.bytes[self.pos];
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
                                .expect("utf-8");
                            self.pos += 4;
                            let code = u32::from_str_radix(hex, 16).expect("hex escape");
                            out.push(char::from_u32(code).expect("scalar"));
                        }
                        other => panic!("unsupported JSON escape \\{}", other as char),
                    }
                }
                _ => {
                    let start = self.pos - 1;
                    while self.pos < self.bytes.len()
                        && self.bytes[self.pos] != b'"'
                        && self.bytes[self.pos] != b'\\'
                    {
                        self.pos += 1;
                    }
                    out.push_str(std::str::from_utf8(&self.bytes[start..self.pos]).expect("utf-8"));
                }
            }
        }
        panic!("unterminated JSON string");
    }

    fn number(&mut self) -> i64 {
        let start = self.pos;
        if self.bytes[self.pos] == b'-' {
            self.pos += 1;
        }
        while self
            .bytes
            .get(self.pos)
            .is_some_and(|byte| byte.is_ascii_digit())
        {
            self.pos += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .expect("ascii")
            .parse()
            .expect("i64")
    }
}

fn load_manifest() -> Json {
    let path = spec_dir().join("manifest.json");
    let raw = fs::read_to_string(&path).expect("read spec manifest.json");
    JsonParser::parse(&raw)
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

struct AseInspection {
    header_flags: u32,
    depth: u16,
    layer_types: BTreeSet<u16>,
    layer_flags: BTreeSet<u16>,
    cel_types: BTreeSet<u16>,
    chunks: BTreeSet<u16>,
}

fn inspect_ase_structure(bytes: &[u8]) -> AseInspection {
    assert!(bytes.len() >= 128, "ASE shorter than 128-byte header");
    assert_eq!(read_u32(bytes, 0) as usize, bytes.len());
    assert_eq!(read_u16(bytes, 4), 0xa5e0);
    let frames = read_u16(bytes, 6);
    let depth = read_u16(bytes, 12);
    let header_flags = read_u32(bytes, 14);

    let mut layer_types = BTreeSet::new();
    let mut layer_flags = BTreeSet::new();
    let mut cel_types = BTreeSet::new();
    let mut chunks = BTreeSet::new();

    let mut pos = 128;
    for _ in 0..frames {
        let frame_size = read_u32(bytes, pos) as usize;
        assert_eq!(read_u16(bytes, pos + 4), 0xf1fa);
        let old_count = read_u16(bytes, pos + 6);
        let ext_count = read_u32(bytes, pos + 12);
        let count = if old_count == u16::MAX && ext_count > 0 {
            ext_count
        } else {
            u32::from(old_count)
        };
        let frame_end = pos + frame_size;
        let mut cpos = pos + 16;
        for _ in 0..count {
            let chunk_size = read_u32(bytes, cpos) as usize;
            let chunk_kind = read_u16(bytes, cpos + 4);
            let payload = &bytes[cpos + 6..cpos + chunk_size];
            chunks.insert(chunk_kind);
            if chunk_kind == 0x2004 {
                layer_flags.insert(read_u16(payload, 0));
                layer_types.insert(read_u16(payload, 2));
            } else if chunk_kind == 0x2005 {
                cel_types.insert(read_u16(payload, 7));
            }
            cpos += chunk_size;
        }
        assert_eq!(cpos, frame_end);
        pos = frame_end;
    }
    assert_eq!(pos, bytes.len());

    AseInspection {
        header_flags,
        depth,
        layer_types,
        layer_flags,
        cel_types,
        chunks,
    }
}

fn parse_hex_u16(text: &str) -> u16 {
    let hex = text.strip_prefix("0x").expect("0x prefix");
    u16::from_str_radix(hex, 16).expect("hex u16")
}

#[test]
fn spec_corpus_covers_every_chunk_and_flag() {
    let manifest = load_manifest();
    let root = spec_dir();
    let valid = manifest.field("valid").as_array();
    assert!(!valid.is_empty());

    let mut seen_header_flags = 0_u32;
    let mut seen_layer_types = BTreeSet::new();
    let mut seen_layer_flags = 0_u16;
    let mut seen_cel_types = BTreeSet::new();
    let mut seen_chunks = BTreeSet::new();
    let mut seen_depths = BTreeSet::new();
    let mut seen_files = BTreeSet::new();

    for entry in valid {
        let rel = entry.field("file").as_str();
        let description = entry.field("description").as_str();
        assert!(!description.trim().is_empty(), "{rel} lacks description");
        assert!(seen_files.insert(rel.to_owned()), "duplicate {rel}");

        let path = root.join(rel);
        let bytes = fs::read(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
        let actual = inspect_ase_structure(&bytes);

        for flag in entry.field("header_flags").as_array() {
            let bit = flag.as_u32();
            assert_ne!(
                actual.header_flags & bit,
                0,
                "{rel} missing declared header flag {bit}"
            );
            seen_header_flags |= bit;
        }
        for kind in entry.field("layer_types").as_array() {
            let kind = u16::try_from(kind.as_u32()).unwrap();
            assert!(
                actual.layer_types.contains(&kind),
                "{rel} missing declared layer type {kind}"
            );
            seen_layer_types.insert(kind);
        }
        for kind in entry.field("cel_types").as_array() {
            let kind = u16::try_from(kind.as_u32()).unwrap();
            assert!(
                actual.cel_types.contains(&kind),
                "{rel} missing declared cel type {kind}"
            );
            seen_cel_types.insert(kind);
        }
        for chunk in entry.field("chunks").as_array() {
            let kind = parse_hex_u16(chunk.as_str());
            assert!(
                actual.chunks.contains(&kind),
                "{rel} missing declared chunk {kind:#06x}"
            );
            seen_chunks.insert(kind);
        }
        for flag in &actual.layer_flags {
            seen_layer_flags |= *flag;
        }
        seen_depths.insert(actual.depth);
    }

    for bit in [1_u32, 2, 4] {
        assert_ne!(seen_header_flags & bit, 0, "missing header flag {bit}");
    }
    for kind in [0_u16, 1, 2] {
        assert!(
            seen_layer_types.contains(&kind),
            "missing layer type {kind}"
        );
    }
    for bit in [1_u16, 2, 4, 8, 16, 32, 64] {
        assert_ne!(seen_layer_flags & bit, 0, "missing layer flag {bit}");
    }
    for kind in [0_u16, 1, 2, 3] {
        assert!(seen_cel_types.contains(&kind), "missing cel type {kind}");
    }
    for depth in [8_u16, 16, 32] {
        assert!(seen_depths.contains(&depth), "missing depth {depth}");
    }
    for chunk in [
        0x0004_u16, 0x0011, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2016, 0x2017, 0x2018, 0x2019,
        0x2020, 0x2021, 0x2022, 0x2023,
    ] {
        assert!(seen_chunks.contains(&chunk), "missing chunk {chunk:#06x}");
    }
}

#[test]
fn spec_corpus_round_trips() {
    let manifest = load_manifest();
    let root = spec_dir();
    let dir = tempfile::tempdir().unwrap();

    for (index, entry) in manifest.field("valid").as_array().iter().enumerate() {
        let rel = entry.field("file").as_str();
        let mode = entry.field("round_trip_mode").as_str();
        let path = root.join(rel);
        let bytes = fs::read(&path).unwrap();

        match mode {
            "unsupported_on_open" => {
                assert!(
                    matches!(
                        Project::from_bytes("ase", bytes.clone()),
                        Err(Error::Unsupported(_))
                    ),
                    "{rel}: expected Error::Unsupported on open"
                );
                assert!(
                    matches!(Project::open(&path), Err(Error::Unsupported(_))),
                    "{rel}: expected Error::Unsupported on Project::open"
                );
            }
            "editable" => {
                let project = Project::from_bytes("ase", bytes.clone())
                    .unwrap_or_else(|err| panic!("{rel}: open failed: {err}"));
                let opened = Project::open(&path).unwrap();
                assert_eq!(project.sprite, opened.sprite, "{rel}");

                let unchanged = project.to_bytes("ase").unwrap();
                assert_eq!(
                    unchanged.primary, bytes,
                    "{rel}: unchanged save altered bytes"
                );
                let reopened_unchanged = Project::from_bytes("ase", unchanged.primary).unwrap();
                assert_eq!(reopened_unchanged.sprite, project.sprite, "{rel}");

                let mut edited = project.sprite.clone();
                let next_duration = edited.frames()[0].duration().saturating_add(15).max(1);
                edited.set_frame_duration(0, next_duration).unwrap();

                let saved_path = dir.path().join(format!("edited-{index}.aseprite"));
                project.save_sprite(&edited, &saved_path).unwrap();
                let reopened_edited = Project::open(&saved_path).unwrap();
                assert_eq!(reopened_edited.sprite, edited, "{rel}: edited round-trip");
                assert_eq!(
                    reopened_edited.sprite.render(0, None, false).unwrap(),
                    edited.render(0, None, false).unwrap(),
                    "{rel}: rendered frame 0"
                );
            }
            "preserve_unhandled_on_edit" => {
                let project = Project::from_bytes("ase", bytes.clone())
                    .unwrap_or_else(|err| panic!("{rel}: open failed: {err}"));
                let saved_path = dir.path().join(format!("preserve-{index}.aseprite"));
                project.save(&saved_path).unwrap();
                assert_eq!(fs::read(&saved_path).unwrap(), bytes, "{rel}");
                let reopened = Project::open(&saved_path).unwrap();
                assert_eq!(reopened.sprite, project.sprite, "{rel}");

                let mut edited = project.sprite.clone();
                let next_duration = edited.frames()[0].duration().saturating_add(15).max(1);
                edited.set_frame_duration(0, next_duration).unwrap();
                let err = project.save_sprite(&edited, &saved_path).unwrap_err();
                assert!(
                    matches!(err, Error::Unsupported(_)),
                    "{rel}: expected Error::Unsupported when editing unhandled chunks, got {err:?}"
                );
                assert_eq!(
                    fs::read(&saved_path).unwrap(),
                    bytes,
                    "{rel}: failed edited save corrupted destination"
                );
            }
            "preserve_header_flag_only" => {
                let project = Project::from_bytes("ase", bytes.clone())
                    .unwrap_or_else(|err| panic!("{rel}: open failed: {err}"));
                let saved_path = dir.path().join(format!("header-flag-{index}.aseprite"));
                project.save(&saved_path).unwrap();
                assert_eq!(fs::read(&saved_path).unwrap(), bytes, "{rel}");
                let reopened = Project::open(&saved_path).unwrap();
                assert_eq!(reopened.sprite, project.sprite, "{rel}");
            }
            other => panic!("{rel}: unknown round_trip_mode {other:?}"),
        }
    }
}

fn build_minimal_valid_ase() -> Vec<u8> {
    let path = spec_dir().join("valid/header-flag-1-layer-opacity.aseprite");
    fs::read(path).unwrap()
}

fn mutate_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn mutate_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn spec_corpus_rejects_malformed_chunks() {
    let manifest = load_manifest();
    let root = spec_dir();

    for entry in manifest.field("malformed").as_array() {
        let rel = entry.field("file").as_str();
        let category = entry.field("category").as_str();
        assert!(
            !entry.field("description").as_str().trim().is_empty(),
            "{rel}"
        );
        let bytes = fs::read(root.join(rel)).unwrap();

        if category == "unknown_chunk_type" {
            let project = ase::decode(bytes.clone()).unwrap();
            let mut edited = project.sprite.clone();
            edited.set_frame_duration(0, 123).unwrap();
            let saved = project.to_bytes_sprite(&edited, "ase").unwrap();
            let reopened = ase::decode(saved.primary).unwrap();
            assert_eq!(reopened.sprite, edited, "{rel}");
            assert_eq!(reopened.sprite.unknown_chunks(0).len(), 1);
            assert_eq!(reopened.sprite.unknown_chunks(0)[0].kind(), 0x7fff);
            assert_eq!(
                reopened.sprite.unknown_chunks(0)[0].data(),
                &[0xde, 0xad, 0xbe, 0xef]
            );
        } else {
            assert!(
                ase::decode(bytes.clone()).is_err(),
                "{rel} ({category}): expected decode error"
            );
            assert!(
                Project::from_bytes("ase", bytes).is_err(),
                "{rel} ({category}): expected Project::from_bytes error"
            );
        }
    }

    let valid = build_minimal_valid_ase();

    // Truncations across header, frame header, and chunk body.
    for len in [0_usize, 1, 6, 127, 128, 144, 150, valid.len() - 1] {
        let slice = valid[..len].to_vec();
        assert!(
            ase::decode(slice).is_err(),
            "truncation len {len} should fail"
        );
    }

    // Header anomalies: bad file size, bad magic, zero frames, zero width, invalid depth.
    let mut bad = valid.clone();
    mutate_u32(&mut bad, 0, valid.len() as u32 + 1);
    assert!(ase::decode(bad).is_err());

    let mut bad = valid.clone();
    mutate_u16(&mut bad, 4, 0xa5e1);
    assert!(ase::decode(bad).is_err());

    let mut bad = valid.clone();
    mutate_u16(&mut bad, 6, 0);
    assert!(ase::decode(bad).is_err());

    let mut bad = valid.clone();
    mutate_u16(&mut bad, 8, 0);
    assert!(ase::decode(bad).is_err());

    for invalid_depth in [0_u16, 1, 4, 24, 64] {
        let mut bad = valid.clone();
        mutate_u16(&mut bad, 12, invalid_depth);
        assert!(
            ase::decode(bad).is_err(),
            "depth {invalid_depth} should fail"
        );
    }

    // Frame header anomalies: bad frame magic, frame size < 16, trailing garbage after frames.
    let mut bad = valid.clone();
    mutate_u16(&mut bad, 132, 0xf1fb);
    assert!(ase::decode(bad).is_err());

    let mut bad = valid.clone();
    mutate_u32(&mut bad, 128, 3);
    assert!(ase::decode(bad).is_err());

    let mut bad = valid.clone();
    bad.extend_from_slice(&[0xaa, 0xbb]);
    let bad_len = bad.len() as u32;
    mutate_u32(&mut bad, 0, bad_len);
    assert!(ase::decode(bad).is_err());

    // Chunk size < 6 and chunk size past frame end.
    for small in [0_u32, 1, 5] {
        let mut bad = valid.clone();
        mutate_u32(&mut bad, 144, small);
        assert!(ase::decode(bad).is_err(), "chunk size {small} should fail");
    }
    let mut bad = valid.clone();
    mutate_u32(&mut bad, 144, 5000);
    assert!(ase::decode(bad).is_err());

    // Duplicate cel on same frame and layer.
    let cel_offset = {
        let first_chunk_size = read_u32(&valid, 144) as usize;
        144 + first_chunk_size
    };
    let cel_chunk = valid[cel_offset..].to_vec();
    let mut dup = valid.clone();
    dup.extend_from_slice(&cel_chunk);
    let new_total = dup.len() as u32;
    mutate_u32(&mut dup, 0, new_total);
    let old_frame_size = read_u32(&dup, 128);
    mutate_u32(&mut dup, 128, old_frame_size + cel_chunk.len() as u32);
    mutate_u16(&mut dup, 134, 3);
    mutate_u32(&mut dup, 140, 3);
    assert!(ase::decode(dup).is_err());

    // Out-of-range legacy 0x0004 palette (skip=250 + count=10 > 256).
    let mut overflow_pal_full = valid.clone();
    let mut packet = vec![1, 0, 250, 10];
    packet.extend(std::iter::repeat_n(0_u8, 30));
    let chunk_hdr = [
        ((6 + packet.len()) as u32).to_le_bytes().as_slice(),
        0x0004_u16.to_le_bytes().as_slice(),
        packet.as_slice(),
    ]
    .concat();
    overflow_pal_full.extend_from_slice(&chunk_hdr);
    let pal_len = overflow_pal_full.len() as u32;
    mutate_u32(&mut overflow_pal_full, 0, pal_len);
    let fs_before = read_u32(&overflow_pal_full, 128);
    mutate_u32(
        &mut overflow_pal_full,
        128,
        fs_before + chunk_hdr.len() as u32,
    );
    mutate_u16(&mut overflow_pal_full, 134, 3);
    mutate_u32(&mut overflow_pal_full, 140, 3);
    assert!(ase::decode(overflow_pal_full).is_err());
}
