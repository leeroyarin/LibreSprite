// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{
    MAX_PROPERTY_DEPTH, PropertyMap, PropertyMaps, PropertyPoint, PropertyRect, PropertySize,
    PropertyType, PropertyValue, Tag, TagDirection, UserData,
};

#[test]
fn tag_color_prefers_user_data() {
    let mut tag = Tag::new("Run", 0, 0, TagDirection::Forward, 0, [10, 20, 30]).unwrap();
    assert_eq!(tag.color(), [10, 20, 30]);
    assert_eq!(tag.legacy_color(), [10, 20, 30]);
    assert_eq!(tag.rgba(), [10, 20, 30, 255]);

    tag.set_user_data(UserData::with_color([200, 100, 50, 128]));
    assert_eq!(tag.color(), [200, 100, 50]);
    assert_eq!(tag.legacy_color(), [10, 20, 30]);
    assert_eq!(tag.rgba(), [200, 100, 50, 128]);
}

#[test]
fn property_value_depth_limit_and_mutation_helpers() {
    let mut data = UserData::new(Some("note".into()), Some([1, 2, 3, 4]));
    assert!(data.is_empty().eq(&false));

    data.set_user_property("hp", PropertyValue::I16(42))
        .unwrap();
    assert_eq!(
        data.user_properties().and_then(|map| map.get("hp")),
        Some(&PropertyValue::I16(42))
    );
    assert_eq!(
        data.remove_user_property("hp"),
        Some(PropertyValue::I16(42))
    );
    assert!(data.properties().is_empty());

    // 128 nested map levels inside the root map succeeds.
    let mut ok_leaf = PropertyMap::new();
    ok_leaf.insert("v".into(), PropertyValue::Bool(true));
    let mut ok_value = PropertyValue::Map(ok_leaf);
    for _ in 1..MAX_PROPERTY_DEPTH {
        let mut parent = PropertyMap::new();
        parent.insert("child".into(), ok_value);
        ok_value = PropertyValue::Map(parent);
    }
    let mut ok_root = PropertyMap::new();
    ok_root.insert("deep".into(), ok_value);
    assert!(data.set_property_map(0, ok_root).is_ok());

    // 129 nested levels inside the root map is rejected without clobbering existing data.
    let before = data.clone();
    let mut too_deep = PropertyValue::Map(PropertyMap::new());
    for _ in 0..MAX_PROPERTY_DEPTH {
        let mut parent = PropertyMap::new();
        parent.insert("child".into(), too_deep);
        too_deep = PropertyValue::Map(parent);
    }
    let mut bad_root = PropertyMap::new();
    bad_root.insert("too_deep".into(), too_deep);
    assert!(data.set_property_map(0, bad_root).is_err());
    assert_eq!(data, before);

    // Vector nesting counts toward depth limit as well.
    let mut vec_deep = PropertyValue::Vector(vec![PropertyValue::U8(1)]);
    for _ in 0..MAX_PROPERTY_DEPTH {
        vec_deep = PropertyValue::Vector(vec![vec_deep]);
    }
    assert!(data.set_user_property("vec", vec_deep).is_err());
    assert_eq!(data, before);
}

#[test]
fn property_value_variants_report_matching_types_and_bit_exact_equality() {
    let cases = [
        (PropertyValue::Bool(true), PropertyType::Bool),
        (PropertyValue::I8(-5), PropertyType::I8),
        (PropertyValue::U8(5), PropertyType::U8),
        (PropertyValue::I16(-300), PropertyType::I16),
        (PropertyValue::U16(300), PropertyType::U16),
        (PropertyValue::I32(-70_000), PropertyType::I32),
        (PropertyValue::U32(70_000), PropertyType::U32),
        (PropertyValue::I64(-9_000_000_000), PropertyType::I64),
        (PropertyValue::U64(9_000_000_000), PropertyType::U64),
        (PropertyValue::Fixed(0x0001_8000), PropertyType::Fixed),
        (PropertyValue::F32(1.5), PropertyType::F32),
        (PropertyValue::F64(-2.25), PropertyType::F64),
        (PropertyValue::String("hi".into()), PropertyType::String),
        (
            PropertyValue::Point(PropertyPoint { x: -1, y: 2 }),
            PropertyType::Point,
        ),
        (
            PropertyValue::Size(PropertySize { w: 16, h: 32 }),
            PropertyType::Size,
        ),
        (
            PropertyValue::Rect(PropertyRect {
                x: 1,
                y: 2,
                w: 3,
                h: 4,
            }),
            PropertyType::Rect,
        ),
        (PropertyValue::Vector(vec![]), PropertyType::Vector),
        (PropertyValue::Map(PropertyMap::new()), PropertyType::Map),
        (PropertyValue::Uuid([7; 16]), PropertyType::Uuid),
    ];
    for (value, expected) in cases {
        assert_eq!(value.property_type(), expected);
        assert!(value.validate().is_ok());
    }

    assert_eq!(PropertyValue::F32(f32::NAN), PropertyValue::F32(f32::NAN));
    assert_ne!(PropertyValue::F64(0.0), PropertyValue::F64(-0.0));

    let mut maps = PropertyMaps::new();
    maps.insert(9, PropertyMap::new());
    let mut ud = UserData::default();
    ud.set_properties(maps).unwrap();
    assert!(ud.property_map(9).is_some());
}
