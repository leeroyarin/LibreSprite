// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::ase;
use pixelee_core::{
    Cel, ColorProfile, Depth, Image, MAX_PROPERTY_DEPTH, PaletteEntry, PropertyMap, PropertyMaps,
    PropertyPoint, PropertyRect, PropertySize, PropertyValue, Sprite, Tag, TagDirection, UserData,
};
use std::io::Cursor;

fn round_trip(sprite: &Sprite) -> Sprite {
    let mut encoded = Cursor::new(Vec::new());
    ase::encode(sprite, &mut encoded).unwrap();
    let project = ase::decode(encoded.into_inner()).unwrap();
    let mut edited = project.sprite.clone();
    edited.set_frame_duration(0, 123).unwrap();
    assert!(project.to_bytes_sprite(&edited, "ase").is_ok());
    project.sprite
}

fn build_ase(frames: &[&[Vec<u8>]]) -> Vec<u8> {
    let mut frame_bytes = Vec::new();
    for chunks in frames {
        let joined: Vec<u8> = chunks.iter().flat_map(|c| c.iter().copied()).collect();
        let chunk_count = chunks.len() as u32;
        let frame_size = 16u32 + joined.len() as u32;
        frame_bytes.extend_from_slice(&frame_size.to_le_bytes());
        frame_bytes.extend_from_slice(&0xf1fau16.to_le_bytes());
        let old_count = u16::try_from(chunk_count).unwrap_or(u16::MAX);
        frame_bytes.extend_from_slice(&old_count.to_le_bytes());
        frame_bytes.extend_from_slice(&100u16.to_le_bytes());
        frame_bytes.extend_from_slice(&[0u8; 2]);
        frame_bytes.extend_from_slice(&chunk_count.to_le_bytes());
        frame_bytes.extend_from_slice(&joined);
    }

    let total_size = 128u32 + frame_bytes.len() as u32;
    let mut header = vec![0u8; 128];
    header[0..4].copy_from_slice(&total_size.to_le_bytes());
    header[4..6].copy_from_slice(&0xa5e0u16.to_le_bytes());
    header[6..8].copy_from_slice(&(frames.len() as u16).to_le_bytes());
    header[8..10].copy_from_slice(&2u16.to_le_bytes());
    header[10..12].copy_from_slice(&2u16.to_le_bytes());
    header[12..14].copy_from_slice(&32u16.to_le_bytes());
    header[14..18].copy_from_slice(&1u32.to_le_bytes());
    header[18..20].copy_from_slice(&100u16.to_le_bytes());
    header.extend_from_slice(&frame_bytes);
    header
}

fn chunk(kind: u16, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(6 + body.len());
    out.extend_from_slice(&((6 + body.len()) as u32).to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(body);
    out
}

fn ase_string(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + text.len());
    out.extend_from_slice(&(text.len() as u16).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out
}

fn layer_chunk(name: &str) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&3u16.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&[0u8; 4]);
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&[255, 0, 0, 0]);
    body.extend_from_slice(&ase_string(name));
    chunk(0x2004, &body)
}

fn palette_chunk(rgba: [u8; 4]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&1u32.to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&[0u8; 8]);
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&rgba);
    chunk(0x2019, &body)
}

fn user_data_chunk(
    text: Option<&str>,
    color: Option<[u8; 4]>,
    props_block: Option<&[u8]>,
) -> Vec<u8> {
    let flags = u32::from(text.is_some())
        | (u32::from(color.is_some()) << 1)
        | (u32::from(props_block.is_some()) << 2);
    let mut body = Vec::new();
    body.extend_from_slice(&flags.to_le_bytes());
    if let Some(t) = text {
        body.extend_from_slice(&ase_string(t));
    }
    if let Some(c) = color {
        body.extend_from_slice(&c);
    }
    if let Some(block) = props_block {
        body.extend_from_slice(block);
    }
    chunk(0x2020, &body)
}

#[test]
fn user_data_round_trips_on_every_object() {
    let mut sprite = Sprite::from_image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()).unwrap();
    sprite.set_color_profile(Some(ColorProfile::srgb()));
    sprite.palettes.insert(
        0,
        vec![PaletteEntry {
            color: [10, 20, 30, 255],
            name: None,
        }],
    );

    let mut sprite_ud = UserData::new(Some("sprite text".into()), Some([1, 2, 3, 4]));
    sprite_ud
        .set_user_property("world", PropertyValue::String("overworld".into()))
        .unwrap();
    sprite.user_data = sprite_ud.clone();

    let layer = sprite.layer_id_at(0).unwrap();
    let mut layer_ud = UserData::with_text("layer text");
    layer_ud
        .set_user_property("solid", PropertyValue::Bool(true))
        .unwrap();
    sprite
        .edit_layer(layer, |l| l.set_user_data(layer_ud.clone()))
        .unwrap();

    let mut cel_ud = UserData::with_color([11, 22, 33, 44]);
    cel_ud
        .set_user_property("frame_hp", PropertyValue::I16(99))
        .unwrap();
    sprite.set_cel_user_data(0, layer, cel_ud.clone()).unwrap();

    let mut tag = Tag::new("Idle", 0, 0, TagDirection::Forward, 0, [50, 60, 70]).unwrap();
    let mut tag_ud = UserData::new(Some("tag text".into()), Some([200, 150, 100, 255]));
    tag_ud
        .set_user_property("fps", PropertyValue::U8(12))
        .unwrap();
    tag.set_user_data(tag_ud.clone());
    sprite.add_tag(tag).unwrap();

    let decoded = round_trip(&sprite);
    assert_eq!(decoded.user_data, sprite_ud);
    assert_eq!(decoded.layer(layer).unwrap().user_data(), &layer_ud);
    assert_eq!(decoded.cel(0, layer).unwrap().user_data, cel_ud);
    assert_eq!(decoded.tags()[0].user_data(), &tag_ud);
    assert_eq!(decoded.tags()[0].color(), [200, 150, 100]);
    assert_eq!(decoded.tags()[0].legacy_color(), [50, 60, 70]);
}

#[test]
fn user_data_flag_combinations() {
    for flags in 0u32..8 {
        let mut sprite = Sprite::from_image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()).unwrap();
        let layer = sprite.layer_id_at(0).unwrap();
        let text = if flags & 1 != 0 {
            Some(format!("text-{flags}"))
        } else {
            None
        };
        let color = if flags & 2 != 0 {
            Some([flags as u8, 20, 30, 255])
        } else {
            None
        };
        let mut ud = UserData::new(text, color);
        if flags & 4 != 0 {
            ud.set_user_property("flag_prop", PropertyValue::U16(flags as u16))
                .unwrap();
        }
        sprite
            .edit_layer(layer, |l| l.set_user_data(ud.clone()))
            .unwrap();
        let decoded = round_trip(&sprite);
        assert_eq!(decoded.layer(layer).unwrap().user_data(), &ud);
    }
}

#[test]
fn user_properties_every_type_round_trips() {
    let mut sprite = Sprite::from_image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()).unwrap();
    let mut map = PropertyMap::new();
    map.insert("01_bool".into(), PropertyValue::Bool(true));
    map.insert("02_i8".into(), PropertyValue::I8(-123));
    map.insert("03_u8".into(), PropertyValue::U8(245));
    map.insert("04_i16".into(), PropertyValue::I16(-31_000));
    map.insert("05_u16".into(), PropertyValue::U16(61_000));
    map.insert("06_i32".into(), PropertyValue::I32(-2_000_000_000));
    map.insert("07_u32".into(), PropertyValue::U32(4_000_000_000));
    map.insert("08_i64".into(), PropertyValue::I64(-9_000_000_000_000));
    map.insert("09_u64".into(), PropertyValue::U64(18_000_000_000_000));
    map.insert("10_fixed".into(), PropertyValue::Fixed(0x0002_4000));
    map.insert("11_f32".into(), PropertyValue::F32(3.25));
    map.insert("12_f64".into(), PropertyValue::F64(-128.625));
    map.insert("13_string".into(), PropertyValue::String("pixelee".into()));
    map.insert(
        "14_point".into(),
        PropertyValue::Point(PropertyPoint { x: -10, y: 25 }),
    );
    map.insert(
        "15_size".into(),
        PropertyValue::Size(PropertySize { w: 64, h: 128 }),
    );
    map.insert(
        "16_rect".into(),
        PropertyValue::Rect(PropertyRect {
            x: -5,
            y: 6,
            w: 32,
            h: 48,
        }),
    );
    map.insert(
        "17_vector".into(),
        PropertyValue::Vector(vec![PropertyValue::I32(1), PropertyValue::I32(2)]),
    );
    let mut inner = PropertyMap::new();
    inner.insert("sub".into(), PropertyValue::U8(9));
    map.insert("18_map".into(), PropertyValue::Map(inner));
    map.insert(
        "19_uuid".into(),
        PropertyValue::Uuid([
            0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66,
            0x77, 0x88,
        ]),
    );

    sprite.user_data.set_property_map(0, map).unwrap();
    let decoded = round_trip(&sprite);
    assert_eq!(decoded.user_data, sprite.user_data);
}

#[test]
fn user_properties_vectors_and_nested_maps() {
    let mut sprite = Sprite::from_image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()).unwrap();
    let mut map = PropertyMap::new();
    map.insert("empty_vec".into(), PropertyValue::Vector(vec![]));
    map.insert(
        "homogeneous_vec".into(),
        PropertyValue::Vector(vec![
            PropertyValue::String("a".into()),
            PropertyValue::String("b".into()),
        ]),
    );
    map.insert(
        "heterogeneous_vec".into(),
        PropertyValue::Vector(vec![
            PropertyValue::Bool(false),
            PropertyValue::I16(-7),
            PropertyValue::String("mix".into()),
            PropertyValue::Vector(vec![PropertyValue::U8(3), PropertyValue::F32(0.5)]),
        ]),
    );

    let mut deep_leaf = PropertyMap::new();
    deep_leaf.insert("end".into(), PropertyValue::I32(128));
    let mut deep_val = PropertyValue::Map(deep_leaf);
    for _ in 1..MAX_PROPERTY_DEPTH {
        let mut parent = PropertyMap::new();
        parent.insert("n".into(), deep_val);
        deep_val = PropertyValue::Map(parent);
    }
    map.insert("max_depth".into(), deep_val);
    sprite.user_data.set_property_map(0, map).unwrap();

    let decoded = round_trip(&sprite);
    assert_eq!(decoded.user_data, sprite.user_data);
}

#[test]
fn user_properties_extension_keyed_maps() {
    let mut sprite = Sprite::from_image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()).unwrap();
    let mut maps = PropertyMaps::new();
    let mut user_map = PropertyMap::new();
    user_map.insert("hp".into(), PropertyValue::U16(10));
    maps.insert(0, user_map);

    let mut ext1 = PropertyMap::new();
    ext1.insert("shader".into(), PropertyValue::String("outline".into()));
    maps.insert(1, ext1);

    let mut ext42 = PropertyMap::new();
    ext42.insert("priority".into(), PropertyValue::I32(-4));
    maps.insert(42, ext42);

    sprite.user_data.set_properties(maps).unwrap();
    let decoded = round_trip(&sprite);
    assert_eq!(decoded.user_data, sprite.user_data);
}

#[test]
fn user_data_association_order() {
    // Sprite user data placed AFTER color profile and palette on frame 0 still binds to sprite,
    // while a palette mid-frame clears layer anchor so trailing user data stays unhandled.
    let mut color_profile_body = Vec::new();
    color_profile_body.extend_from_slice(&1u16.to_le_bytes()); // sRGB
    color_profile_body.extend_from_slice(&0u16.to_le_bytes());
    color_profile_body.extend_from_slice(&0u32.to_le_bytes());
    color_profile_body.extend_from_slice(&[0u8; 8]);

    let frame0 = [
        chunk(0x2007, &color_profile_body),
        palette_chunk([9, 8, 7, 255]),
        user_data_chunk(Some("sprite after palette"), None, None),
        layer_chunk("Hero"),
        user_data_chunk(Some("hero layer"), None, None),
        palette_chunk([1, 2, 3, 255]),
        user_data_chunk(Some("stray after palette"), None, None),
    ];
    let bytes = build_ase(&[&frame0]);

    let project = ase::decode(bytes).unwrap();
    assert_eq!(
        project.sprite.user_data.text.as_deref(),
        Some("sprite after palette")
    );
    assert_eq!(
        project.sprite.layers()[0].user_data().text.as_deref(),
        Some("hero layer")
    );
    // Stray user data after mid-frame palette was not attached to layer and is marked unhandled.
    let mut edited = project.sprite.clone();
    edited.set_frame_duration(0, 123).unwrap();
    assert!(project.to_bytes_sprite(&edited, "ase").is_err());
}

#[test]
fn tag_color_prefers_user_data_in_ase() {
    let mut sprite = Sprite::from_image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()).unwrap();
    let mut tag = Tag::new("Jump", 0, 0, TagDirection::Forward, 0, [10, 20, 30]).unwrap();
    tag.set_user_data(UserData::with_color([111, 222, 33, 200]));
    sprite.add_tag(tag).unwrap();

    let decoded = round_trip(&sprite);
    let tag = &decoded.tags()[0];
    assert_eq!(tag.color(), [111, 222, 33]);
    assert_eq!(tag.rgba(), [111, 222, 33, 200]);
    assert_eq!(tag.legacy_color(), [10, 20, 30]);
}

#[test]
fn malformed_user_data_properties_are_rejected() {
    // 1. block_size < 8
    let small_block = 4u32.to_le_bytes();
    let bad_small = build_ase(&[&[user_data_chunk(None, None, Some(&small_block))]]);
    assert!(ase::decode(bad_small).is_err());

    // 2. Duplicate property map keys
    let mut dup_maps = Vec::new();
    let mut payload = Vec::new();
    payload.extend_from_slice(&2u32.to_le_bytes()); // num_maps = 2
    for _ in 0..2 {
        payload.extend_from_slice(&0u32.to_le_bytes()); // duplicate map key 0
        payload.extend_from_slice(&0u32.to_le_bytes()); // 0 entries
    }
    dup_maps.extend_from_slice(&((4 + payload.len()) as u32).to_le_bytes());
    dup_maps.extend_from_slice(&payload);
    let bad_dup_map = build_ase(&[&[user_data_chunk(None, None, Some(&dup_maps))]]);
    assert!(ase::decode(bad_dup_map).is_err());

    // 3. Unknown property type 0x0000
    let mut bad_type_payload = Vec::new();
    bad_type_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 map
    bad_type_payload.extend_from_slice(&0u32.to_le_bytes()); // key 0
    bad_type_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 prop
    bad_type_payload.extend_from_slice(&ase_string("k"));
    bad_type_payload.extend_from_slice(&0x0000u16.to_le_bytes());
    let mut bad_type_block = Vec::new();
    bad_type_block.extend_from_slice(&((4 + bad_type_payload.len()) as u32).to_le_bytes());
    bad_type_block.extend_from_slice(&bad_type_payload);
    let bad_type = build_ase(&[&[user_data_chunk(None, None, Some(&bad_type_block))]]);
    assert!(ase::decode(bad_type).is_err());

    // 4. Depth > 128 rejected on decode
    let mut deep_payload = Vec::new();
    deep_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 map
    deep_payload.extend_from_slice(&0u32.to_le_bytes()); // key 0
    for _ in 0..=MAX_PROPERTY_DEPTH {
        deep_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 prop
        deep_payload.extend_from_slice(&ase_string("a"));
        deep_payload.extend_from_slice(&0x0012u16.to_le_bytes()); // Map
    }
    deep_payload.extend_from_slice(&0u32.to_le_bytes()); // empty leaf map (level 129)
    let mut deep_block = Vec::new();
    deep_block.extend_from_slice(&((4 + deep_payload.len()) as u32).to_le_bytes());
    deep_block.extend_from_slice(&deep_payload);
    let bad_deep = build_ase(&[&[user_data_chunk(None, None, Some(&deep_block))]]);
    assert!(ase::decode(bad_deep).is_err());

    // 5. Huge property count rejected cleanly (OOM guard)
    let mut huge_payload = Vec::new();
    huge_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 map
    huge_payload.extend_from_slice(&0u32.to_le_bytes()); // key 0
    huge_payload.extend_from_slice(&u32::MAX.to_le_bytes()); // bogus count
    let mut huge_block = Vec::new();
    huge_block.extend_from_slice(&((4 + huge_payload.len()) as u32).to_le_bytes());
    huge_block.extend_from_slice(&huge_payload);
    let bad_huge = build_ase(&[&[user_data_chunk(None, None, Some(&huge_block))]]);
    assert!(ase::decode(bad_huge).is_err());
}

#[test]
fn tag_with_only_properties_user_data_round_trips() {
    let mut sprite = Sprite::from_image(Image::blank(2, 2, Depth::Rgba, 0).unwrap()).unwrap();
    let tag0 = Tag::new("A", 0, 0, TagDirection::Forward, 0, [1, 2, 3]).unwrap();
    let mut tag1 = Tag::new("B", 0, 0, TagDirection::Forward, 0, [4, 5, 6]).unwrap();
    let mut ud = UserData::default();
    ud.set_user_property("trigger", PropertyValue::Bool(true))
        .unwrap();
    tag1.set_user_data(ud.clone());
    sprite.add_tag(tag0).unwrap();
    sprite.add_tag(tag1).unwrap();

    let decoded = round_trip(&sprite);
    assert_eq!(decoded.tags()[0].user_data(), &UserData::default());
    assert_eq!(decoded.tags()[1].user_data(), &ud);
    assert!(
        Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap())
            .user_data
            .is_empty()
    );
}
