// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::ase;
use pixelee_core::{
    Cel, CelData, ColorProfile, Depth, Image, Layer, MAX_PROPERTY_DEPTH, PaletteEntry, PropertyMap,
    PropertyMaps, PropertyPoint, PropertyRect, PropertySize, PropertyValue, Slice, SliceBounds,
    SliceKey, Sprite, Tag, TagDirection, Tileset, UserData,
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

    let mut group = Layer::group("Group");
    let mut group_ud = UserData::with_color([5, 6, 7, 8]);
    group_ud
        .set_user_property("folder", PropertyValue::U8(1))
        .unwrap();
    group.set_user_data(group_ud.clone());
    let group_id = sprite.add_layer(group, 0).unwrap();

    let mut cel_ud = UserData::with_color([11, 22, 33, 44]);
    cel_ud
        .set_user_property("frame_hp", PropertyValue::I16(99))
        .unwrap();
    sprite.set_cel_user_data(0, layer, cel_ud.clone()).unwrap();

    let frame1 = sprite.append_frame(100).unwrap();
    let mut link = Cel::image(Image::blank(1, 1, Depth::Rgba, 0).unwrap());
    link.data = CelData::Link(0);
    let mut link_ud = UserData::with_text("linked cel");
    link_ud
        .set_user_property("ghost", PropertyValue::Bool(false))
        .unwrap();
    link.user_data = link_ud.clone();
    sprite.set_cel(frame1, layer, link).unwrap();

    let mut tag = Tag::new("Idle", 0, 0, TagDirection::Forward, 0, [50, 60, 70]).unwrap();
    let mut tag_ud = UserData::new(Some("tag text".into()), Some([200, 150, 100, 255]));
    tag_ud
        .set_user_property("fps", PropertyValue::U8(12))
        .unwrap();
    tag.set_user_data(tag_ud.clone());
    sprite.add_tag(tag).unwrap();

    let mut slice = Slice::with_keys(
        "Hitbox",
        vec![SliceKey::new(0, SliceBounds::new(0, 0, 2, 2))],
    );
    let mut slice_ud = UserData::new(Some("slice text".into()), Some([77, 88, 99, 255]));
    slice_ud
        .set_user_property("damage", PropertyValue::U16(12))
        .unwrap();
    slice.set_user_data(slice_ud.clone());
    sprite.add_slice(slice);

    let mut tileset = Tileset::new(0, "Ground", 2, 2, Depth::Rgba).unwrap();
    let mut tile1 = Image::blank(2, 2, Depth::Rgba, 0).unwrap();
    tile1.replace_bytes(&[9; 16]).unwrap();
    tileset.push_tile(tile1).unwrap();
    let mut ts_ud = UserData::new(Some("tileset text".into()), Some([31, 41, 51, 255]));
    ts_ud
        .set_user_property("biome", PropertyValue::String("forest".into()))
        .unwrap();
    tileset.set_user_data(ts_ud.clone());
    let mut tile_ud = UserData::new(Some("tile1 text".into()), Some([61, 71, 81, 255]));
    tile_ud
        .set_user_property("walkable", PropertyValue::Bool(true))
        .unwrap();
    tileset.set_tile_user_data(1, tile_ud.clone()).unwrap();
    sprite.add_tileset(tileset).unwrap();

    let decoded = round_trip(&sprite);
    assert_eq!(decoded.user_data, sprite_ud);
    assert_eq!(decoded.layer(layer).unwrap().user_data(), &layer_ud);
    assert_eq!(decoded.layer(group_id).unwrap().user_data(), &group_ud);
    assert_eq!(decoded.cel(0, layer).unwrap().user_data, cel_ud);
    assert_eq!(decoded.cel(frame1, layer).unwrap().user_data, link_ud);
    assert_eq!(decoded.tags()[0].user_data(), &tag_ud);
    assert_eq!(decoded.tags()[0].color(), [200, 150, 100]);
    assert_eq!(decoded.tags()[0].legacy_color(), [50, 60, 70]);
    assert_eq!(decoded.slices()[0].user_data(), &slice_ud);
    assert_eq!(decoded.slices()[0].color(), Some([77, 88, 99, 255]));
    assert_eq!(decoded.tilesets()[0].user_data(), &ts_ud);
    assert_eq!(
        decoded.tilesets()[0].tiles()[0].user_data(),
        &UserData::default()
    );
    assert_eq!(decoded.tilesets()[0].tiles()[1].user_data(), &tile_ud);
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
    map.insert("01_bool_false".into(), PropertyValue::Bool(false));
    map.insert("01_bool_true".into(), PropertyValue::Bool(true));
    map.insert("02_i8_min".into(), PropertyValue::I8(i8::MIN));
    map.insert("02_i8_max".into(), PropertyValue::I8(i8::MAX));
    map.insert("03_u8_min".into(), PropertyValue::U8(u8::MIN));
    map.insert("03_u8_max".into(), PropertyValue::U8(u8::MAX));
    map.insert("04_i16_min".into(), PropertyValue::I16(i16::MIN));
    map.insert("04_i16_max".into(), PropertyValue::I16(i16::MAX));
    map.insert("05_u16_min".into(), PropertyValue::U16(u16::MIN));
    map.insert("05_u16_max".into(), PropertyValue::U16(u16::MAX));
    map.insert("06_i32_min".into(), PropertyValue::I32(i32::MIN));
    map.insert("06_i32_max".into(), PropertyValue::I32(i32::MAX));
    map.insert("07_u32_min".into(), PropertyValue::U32(u32::MIN));
    map.insert("07_u32_max".into(), PropertyValue::U32(u32::MAX));
    map.insert("08_i64_min".into(), PropertyValue::I64(i64::MIN));
    map.insert("08_i64_max".into(), PropertyValue::I64(i64::MAX));
    map.insert("09_u64_min".into(), PropertyValue::U64(u64::MIN));
    map.insert("09_u64_max".into(), PropertyValue::U64(u64::MAX));
    map.insert("10_fixed_min".into(), PropertyValue::Fixed(i32::MIN));
    map.insert("10_fixed_max".into(), PropertyValue::Fixed(i32::MAX));
    map.insert("11_f32_min".into(), PropertyValue::F32(f32::MIN));
    map.insert("11_f32_max".into(), PropertyValue::F32(f32::MAX));
    map.insert("11_f32_neg_zero".into(), PropertyValue::F32(-0.0));
    map.insert("11_f32_inf".into(), PropertyValue::F32(f32::INFINITY));
    map.insert("11_f32_nan".into(), PropertyValue::F32(f32::NAN));
    map.insert("12_f64_min".into(), PropertyValue::F64(f64::MIN));
    map.insert("12_f64_max".into(), PropertyValue::F64(f64::MAX));
    map.insert("12_f64_neg_zero".into(), PropertyValue::F64(-0.0));
    map.insert(
        "12_f64_neg_inf".into(),
        PropertyValue::F64(f64::NEG_INFINITY),
    );
    map.insert("12_f64_nan".into(), PropertyValue::F64(f64::NAN));
    map.insert(
        "13_string_empty".into(),
        PropertyValue::String(String::new()),
    );
    map.insert("13_string".into(), PropertyValue::String("pixelee".into()));
    map.insert(
        "14_point_ext".into(),
        PropertyValue::Point(PropertyPoint {
            x: i32::MIN,
            y: i32::MAX,
        }),
    );
    map.insert(
        "15_size_ext".into(),
        PropertyValue::Size(PropertySize {
            w: i32::MIN,
            h: i32::MAX,
        }),
    );
    map.insert(
        "16_rect_ext".into(),
        PropertyValue::Rect(PropertyRect {
            x: i32::MIN,
            y: i32::MAX,
            w: 0,
            h: i32::MAX,
        }),
    );
    map.insert(
        "17_vector".into(),
        PropertyValue::Vector(vec![PropertyValue::I32(1), PropertyValue::I32(2)]),
    );
    let mut inner = PropertyMap::new();
    inner.insert("sub".into(), PropertyValue::U8(9));
    map.insert("18_map".into(), PropertyValue::Map(inner));
    map.insert("19_uuid_zero".into(), PropertyValue::Uuid([0; 16]));
    map.insert("19_uuid_max".into(), PropertyValue::Uuid([0xff; 16]));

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

    let mut deep_vec = PropertyValue::Vector(vec![PropertyValue::U8(7)]);
    for _ in 1..MAX_PROPERTY_DEPTH {
        deep_vec = PropertyValue::Vector(vec![deep_vec]);
    }
    map.insert("max_vec_depth".into(), deep_vec);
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
    // 1. Sprite user data placed AFTER color profile and palette on frame 0 binds to sprite,
    //    tags bind in order across sparse 0x2020 placeholders without overwriting layer user data,
    //    and a palette mid-frame clears layer anchor so trailing user data stays unhandled.
    let mut color_profile_body = Vec::new();
    color_profile_body.extend_from_slice(&1u16.to_le_bytes()); // sRGB
    color_profile_body.extend_from_slice(&0u16.to_le_bytes());
    color_profile_body.extend_from_slice(&0u32.to_le_bytes());
    color_profile_body.extend_from_slice(&[0u8; 8]);

    let mut tags_body = Vec::new();
    tags_body.extend_from_slice(&3u16.to_le_bytes());
    tags_body.extend_from_slice(&[0u8; 8]);
    for (name, color) in [("T0", [1, 2, 3]), ("T1", [4, 5, 6]), ("T2", [7, 8, 9])] {
        tags_body.extend_from_slice(&0u16.to_le_bytes());
        tags_body.extend_from_slice(&0u16.to_le_bytes());
        tags_body.push(0);
        tags_body.extend_from_slice(&0u16.to_le_bytes());
        tags_body.extend_from_slice(&[0u8; 6]);
        tags_body.extend_from_slice(&color);
        tags_body.push(0);
        tags_body.extend_from_slice(&ase_string(name));
    }

    let mut cel_body = Vec::new();
    cel_body.extend_from_slice(&0u16.to_le_bytes());
    cel_body.extend_from_slice(&0i16.to_le_bytes());
    cel_body.extend_from_slice(&0i16.to_le_bytes());
    cel_body.push(255);
    cel_body.extend_from_slice(&0u16.to_le_bytes()); // raw cel
    cel_body.extend_from_slice(&0i16.to_le_bytes());
    cel_body.extend_from_slice(&[0u8; 5]);
    cel_body.extend_from_slice(&1u16.to_le_bytes());
    cel_body.extend_from_slice(&1u16.to_le_bytes());
    cel_body.extend_from_slice(&[10, 20, 30, 255]);

    let frame0 = [
        chunk(0x2007, &color_profile_body),
        palette_chunk([9, 8, 7, 255]),
        user_data_chunk(Some("sprite after palette"), None, None),
        layer_chunk("Hero"),
        user_data_chunk(Some("hero layer"), None, None),
        chunk(0x2018, &tags_body),
        user_data_chunk(Some("tag0"), None, None),
        user_data_chunk(None, None, None),
        user_data_chunk(Some("tag2"), Some([20, 30, 40, 255]), None),
        chunk(0x2005, &cel_body),
        user_data_chunk(Some("cel note"), None, None),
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
    assert_eq!(
        project.sprite.tags()[0].user_data().text.as_deref(),
        Some("tag0")
    );
    assert_eq!(project.sprite.tags()[1].user_data(), &UserData::default());
    assert_eq!(
        project.sprite.tags()[2].user_data().text.as_deref(),
        Some("tag2")
    );
    assert_eq!(project.sprite.tags()[2].color(), [20, 30, 40]);
    let layer_id = project.sprite.layer_id_at(0).unwrap();
    assert_eq!(
        project
            .sprite
            .cel(0, layer_id)
            .unwrap()
            .user_data
            .text
            .as_deref(),
        Some("cel note")
    );
    // Stray user data after mid-frame palette was not attached to cel/layer and is marked unhandled.
    let mut edited = project.sprite.clone();
    edited.set_frame_duration(0, 123).unwrap();
    assert!(project.to_bytes_sprite(&edited, "ase").is_err());

    // 2. Color profile after a layer clears layer anchor so a trailing user data chunk stays unhandled.
    let mid_profile_frame = [
        layer_chunk("Base"),
        chunk(0x2007, &color_profile_body),
        user_data_chunk(Some("stray after mid-frame color profile"), None, None),
    ];
    let mid_profile = ase::decode(build_ase(&[&mid_profile_frame])).unwrap();
    assert_eq!(
        mid_profile.sprite.layers()[0].user_data(),
        &UserData::default()
    );
    let mut mid_edited = mid_profile.sprite.clone();
    mid_edited.set_frame_duration(0, 123).unwrap();
    assert!(mid_profile.to_bytes_sprite(&mid_edited, "ase").is_err());

    // 3. Tileset user data attaches to the tileset first, then each tile in order.
    let mut ts_body = Vec::new();
    ts_body.extend_from_slice(&0u32.to_le_bytes()); // id
    ts_body.extend_from_slice(&4u32.to_le_bytes()); // flags (zero empty)
    ts_body.extend_from_slice(&2u32.to_le_bytes()); // num_tiles
    ts_body.extend_from_slice(&2u16.to_le_bytes()); // w
    ts_body.extend_from_slice(&2u16.to_le_bytes()); // h
    ts_body.extend_from_slice(&1i16.to_le_bytes()); // base_index
    ts_body.extend_from_slice(&[0u8; 14]);
    ts_body.extend_from_slice(&ase_string("Terrain"));
    let ts_frame = [
        chunk(0x2023, &ts_body),
        user_data_chunk(Some("tileset owner"), None, None),
        user_data_chunk(Some("tile 0"), None, None),
        user_data_chunk(Some("tile 1"), Some([1, 2, 3, 255]), None),
        layer_chunk("Base"),
    ];
    let ts_project = ase::decode(build_ase(&[&ts_frame])).unwrap();
    assert_eq!(
        ts_project.sprite.tilesets()[0].user_data().text.as_deref(),
        Some("tileset owner")
    );
    assert_eq!(
        ts_project.sprite.tilesets()[0].tiles()[0]
            .user_data()
            .text
            .as_deref(),
        Some("tile 0")
    );
    assert_eq!(
        ts_project.sprite.tilesets()[0].tiles()[1]
            .user_data()
            .text
            .as_deref(),
        Some("tile 1")
    );
    assert_eq!(
        ts_project.sprite.tilesets()[0].tiles()[1].user_data().color,
        Some([1, 2, 3, 255])
    );
    let mut ts_edited = ts_project.sprite.clone();
    ts_edited.set_frame_duration(0, 123).unwrap();
    assert!(ts_project.to_bytes_sprite(&ts_edited, "ase").is_ok());

    // Extra user data chunk beyond tile count does not overwrite previous tile and stays unhandled.
    let ts_overflow_frame = [
        chunk(0x2023, &ts_body),
        user_data_chunk(Some("tileset owner"), None, None),
        user_data_chunk(Some("tile 0"), None, None),
        user_data_chunk(Some("tile 1"), None, None),
        user_data_chunk(Some("stray after last tile"), None, None),
        layer_chunk("Base"),
    ];
    let ts_overflow = ase::decode(build_ase(&[&ts_overflow_frame])).unwrap();
    assert_eq!(
        ts_overflow.sprite.tilesets()[0].tiles()[1]
            .user_data()
            .text
            .as_deref(),
        Some("tile 1")
    );
    let mut ts_overflow_edited = ts_overflow.sprite.clone();
    ts_overflow_edited.set_frame_duration(0, 123).unwrap();
    assert!(
        ts_overflow
            .to_bytes_sprite(&ts_overflow_edited, "ase")
            .is_err()
    );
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

    // 6. Empty vector with unknown element type is rejected
    let mut bad_vec_payload = Vec::new();
    bad_vec_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 map
    bad_vec_payload.extend_from_slice(&0u32.to_le_bytes()); // key 0
    bad_vec_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 prop
    bad_vec_payload.extend_from_slice(&ase_string("v"));
    bad_vec_payload.extend_from_slice(&0x0011u16.to_le_bytes()); // Vector
    bad_vec_payload.extend_from_slice(&0u32.to_le_bytes()); // len 0
    bad_vec_payload.extend_from_slice(&0xFFFFu16.to_le_bytes()); // bogus elem_type
    let mut bad_vec_block = Vec::new();
    bad_vec_block.extend_from_slice(&((4 + bad_vec_payload.len()) as u32).to_le_bytes());
    bad_vec_block.extend_from_slice(&bad_vec_payload);
    let bad_vec = build_ase(&[&[user_data_chunk(None, None, Some(&bad_vec_block))]]);
    assert!(ase::decode(bad_vec).is_err());

    // 7. Nested vector > 128 levels rejected on decode
    let mut deep_vec_payload = Vec::new();
    deep_vec_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 map
    deep_vec_payload.extend_from_slice(&0u32.to_le_bytes()); // key 0
    deep_vec_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 prop
    deep_vec_payload.extend_from_slice(&ase_string("vv"));
    for _ in 0..=MAX_PROPERTY_DEPTH {
        deep_vec_payload.extend_from_slice(&0x0011u16.to_le_bytes()); // Vector
        deep_vec_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 element
        deep_vec_payload.extend_from_slice(&0u16.to_le_bytes()); // per-element type
    }
    deep_vec_payload.extend_from_slice(&0x0001u16.to_le_bytes()); // Bool at depth 129
    deep_vec_payload.push(1);
    let mut deep_vec_block = Vec::new();
    deep_vec_block.extend_from_slice(&((4 + deep_vec_payload.len()) as u32).to_le_bytes());
    deep_vec_block.extend_from_slice(&deep_vec_payload);
    let bad_deep_vec = build_ase(&[&[user_data_chunk(None, None, Some(&deep_vec_block))]]);
    assert!(ase::decode(bad_deep_vec).is_err());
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
