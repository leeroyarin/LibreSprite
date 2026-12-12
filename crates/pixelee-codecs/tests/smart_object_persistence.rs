// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::smart_object::{
    FrameTransform, OVERRIDES_EXTENSION, PROPERTIES_EXTENSION, SourceStamp, TimelineMapping,
    Transform,
};
use pixelee_core::{
    Cel, Depth, ExternalKind, Image, Layer, LayerFlag, LayerId, PropertyMap, PropertyValue,
    SmartObject, Sprite, UserData,
};

fn save(sprite: &Sprite) -> Vec<u8> {
    Project::new(sprite.clone())
        .to_bytes("ase")
        .unwrap()
        .primary
}

fn reopen(sprite: &Sprite) -> Sprite {
    Project::from_bytes("ase", save(sprite)).unwrap().sprite
}

fn absolute(name: &str) -> String {
    if cfg!(windows) {
        format!(r"C:\art\{name}")
    } else {
        format!("/art/{name}")
    }
}

fn pixel(red: u8) -> Image {
    Image::from_bytes(1, 1, Depth::Rgba, vec![red, 0, 0, 255]).unwrap()
}

fn object(sprite: &Sprite, layer: LayerId) -> &SmartObject {
    sprite.layer(layer).unwrap().smart_object_data().unwrap()
}

/// A two-frame host with a plain layer and a Smart Object on top.
fn host(smart: SmartObject) -> (Sprite, LayerId, LayerId) {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let plain = sprite.layer_id_at(0).unwrap();
    let layer = sprite
        .add_layer(Layer::smart_object("Object", smart), 0)
        .unwrap();
    (sprite, plain, layer)
}

/// A file layer flagged 0x80 carrying `maps` by extension name, as another
/// writer might store them.
fn flagged(maps: &[(&str, PropertyMap)]) -> (Sprite, LayerId) {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let mut data = UserData::default();
    for (name, map) in maps {
        let id = sprite.external_files_mut().ensure_extension(name).unwrap();
        data.set_property_map(id, map.clone()).unwrap();
    }
    let mut layer = Layer::image("Flagged");
    layer.set_flag(LayerFlag::SmartObject, true);
    layer.set_user_data(data);
    let id = sprite.add_layer(layer, 0).unwrap();
    (sprite, id)
}

fn map(entries: Vec<(&str, PropertyValue)>) -> PropertyMap {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// Every persisted field set away from its default.
fn full_object() -> SmartObject {
    let mut object = SmartObject::new(absolute("source.aseprite"));
    object.set_relative_path("../art/source.aseprite");
    object
        .set_transform(Transform {
            frame: FrameTransform {
                position: (3.25, -1.5),
                scale: (2.0, -0.5),
                angle: 33.5,
                flip_h: true,
                flip_v: true,
            },
            pivot: (0.25, 0.75),
        })
        .unwrap();
    object.set_mapping(TimelineMapping::Hold);
    object.set_animation_states("1-1H=Idle;2=Attack");
    object.set_source_size((40, 30));
    object.set_source_stamp(SourceStamp {
        seconds: 1_700_000_123,
        nanos: 456_789,
        length: 4096,
    });
    object.set_had_cels(true);
    object
        .set_frame_override(
            1,
            Some(FrameTransform {
                position: (1.0, 2.0),
                scale: (1.5, 1.5),
                angle: -90.0,
                flip_h: true,
                flip_v: false,
            }),
        )
        .unwrap();
    object
}

#[test]
fn smart_object_flag_round_trips_with_baked_pixels() {
    let (mut sprite, plain, layer) = host(SmartObject::new(absolute("missing.aseprite")));
    sprite.set_cel(0, layer, Cel::image(pixel(10))).unwrap();
    sprite.set_cel(1, layer, Cel::image(pixel(20))).unwrap();
    sprite.set_cel(0, plain, Cel::image(pixel(99))).unwrap();
    let reopened = reopen(&sprite);
    let info = reopened.layer(layer).unwrap();
    assert!(info.is_smart_object());
    assert!(info.flags().contains(LayerFlag::SmartObject));
    assert_eq!(
        object(&reopened, layer).filepath(),
        absolute("missing.aseprite")
    );
    for (frame, red) in [(0, 10), (1, 20)] {
        assert_eq!(
            reopened.image(frame, layer).unwrap().pixel(0, 0).unwrap()[0],
            red
        );
    }
    // The ordinary layer keeps its type.
    let plain_info = reopened.layer(plain).unwrap();
    assert!(!plain_info.is_smart_object());
    assert!(!plain_info.flags().contains(LayerFlag::SmartObject));
    assert_eq!(
        reopened.image(0, plain).unwrap().pixel(0, 0).unwrap()[0],
        99
    );
    assert_eq!(reopened.layers(), sprite.layers());

    // A group with the flag stays a group.
    let mut grouped = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    let mut group = Layer::group("Group");
    group.set_flag(LayerFlag::SmartObject, true);
    let id = grouped.add_layer(group, 0).unwrap();
    let reopened = reopen(&grouped);
    assert!(reopened.layer(id).unwrap().is_group());
    assert!(!reopened.layer(id).unwrap().is_smart_object());
}

#[test]
fn smart_object_named_map_round_trips_all_properties() {
    let (mut sprite, _, layer) = host(full_object());
    let mut data = UserData::with_text("note");
    data.set_property_map(0, map(vec![("mine", PropertyValue::I32(7))]))
        .unwrap();
    sprite
        .edit_layer(layer, |info| info.set_user_data(data.clone()))
        .unwrap();
    let bytes = save(&sprite);
    let project = Project::from_bytes("ase", bytes.clone()).unwrap();
    assert!(project.warnings().is_empty(), "{:?}", project.warnings());
    let reopened = project.sprite;
    assert_eq!(object(&reopened, layer), &full_object());
    // The fields do not show up as user data; the user's own data stays.
    assert_eq!(reopened.layer(layer).unwrap().user_data(), &data);
    let files = reopened.external_files();
    for name in [PROPERTIES_EXTENSION, OVERRIDES_EXTENSION] {
        let id = files.extension_id(name).unwrap();
        assert_eq!(files.get(id).unwrap().kind, ExternalKind::Properties);
    }
    // Saving again changes nothing.
    assert_eq!(save(&reopened), bytes);

    // The stored map uses aseprite2's keys and types.
    let stored = full_object().to_properties();
    let expect = [
        (
            "filepath",
            PropertyValue::String(absolute("source.aseprite")),
        ),
        (
            "relative_path",
            PropertyValue::String("../art/source.aseprite".into()),
        ),
        ("pos_x", PropertyValue::F64(3.25)),
        ("pos_y", PropertyValue::F64(-1.5)),
        ("scale_x", PropertyValue::F64(2.0)),
        ("scale_y", PropertyValue::F64(-0.5)),
        ("angle", PropertyValue::F64(33.5)),
        ("flip_h", PropertyValue::Bool(true)),
        ("flip_v", PropertyValue::Bool(true)),
        ("pivot_x", PropertyValue::F64(0.25)),
        ("pivot_y", PropertyValue::F64(0.75)),
        ("timeline_mapping", PropertyValue::String("Hold".into())),
        (
            "animation_states",
            PropertyValue::String("1-1H=Idle;2=Attack".into()),
        ),
        ("src_w", PropertyValue::I32(40)),
        ("src_h", PropertyValue::I32(30)),
        ("last_modified", PropertyValue::I64(1_700_000_123)),
        ("last_modified_nanos", PropertyValue::U32(456_789)),
        ("file_size", PropertyValue::U64(4096)),
        ("had_cels", PropertyValue::Bool(true)),
    ];
    assert_eq!(stored, map(expect.to_vec()));

    // No sidecar is written next to the file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host.aseprite");
    Project::new(sprite).save(&path).unwrap();
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["host.aseprite"]);
}

#[test]
fn smart_object_timeline_mapping_reads_legacy_integers() {
    let cases = [
        (PropertyValue::String("Loop".into()), TimelineMapping::Loop),
        (PropertyValue::String("Hold".into()), TimelineMapping::Hold),
        (
            PropertyValue::String("Fixed".into()),
            TimelineMapping::Fixed,
        ),
        (PropertyValue::I32(0), TimelineMapping::Loop),
        (PropertyValue::I32(1), TimelineMapping::Hold),
        (PropertyValue::I32(2), TimelineMapping::Fixed),
        (PropertyValue::U8(2), TimelineMapping::Fixed),
        (PropertyValue::I64(1), TimelineMapping::Hold),
        (PropertyValue::I32(3), TimelineMapping::Loop),
        (PropertyValue::String("fixed".into()), TimelineMapping::Loop),
    ];
    for (value, expected) in cases {
        let (sprite, layer) = flagged(&[(
            PROPERTIES_EXTENSION,
            map(vec![("timeline_mapping", value.clone())]),
        )]);
        assert_eq!(
            object(&reopen(&sprite), layer).mapping(),
            expected,
            "{value:?}"
        );
    }
    // The mapping is written back as its name.
    for mapping in [
        TimelineMapping::Loop,
        TimelineMapping::Hold,
        TimelineMapping::Fixed,
    ] {
        let mut smart = SmartObject::new("x");
        smart.set_mapping(mapping);
        let (sprite, _, layer) = host(smart);
        assert_eq!(object(&reopen(&sprite), layer).mapping(), mapping);
    }

    // 32-bit and 64-bit timestamps are both kept.
    for (value, seconds) in [
        (PropertyValue::I32(1_600_000_000), 1_600_000_000),
        (PropertyValue::I64(5_000_000_000), 5_000_000_000),
        (PropertyValue::U32(4_000_000_000), 4_000_000_000),
    ] {
        let (sprite, layer) =
            flagged(&[(PROPERTIES_EXTENSION, map(vec![("last_modified", value)]))]);
        let reopened = reopen(&sprite);
        let stamp = object(&reopened, layer).source_stamp();
        assert_eq!(
            stamp,
            SourceStamp {
                seconds,
                nanos: 0,
                length: 0
            }
        );
        assert_eq!(object(&reopen(&reopened), layer).last_modified(), seconds);
    }
}

#[test]
fn smart_object_property_defaults_preserve_valid_fields() {
    // A flagged layer without user data opens as an empty Smart Object.
    let (sprite, layer) = flagged(&[]);
    let reopened = reopen(&sprite);
    assert_eq!(object(&reopened, layer), &SmartObject::new(""));
    assert!(reopened.layer(layer).unwrap().user_data().is_empty());

    // Wrong types and non-finite numbers fall back alone; any numeric
    // variant is read for doubles and ints, any integer for bools.
    let (sprite, layer) = flagged(&[(
        PROPERTIES_EXTENSION,
        map(vec![
            ("filepath", PropertyValue::I32(5)),
            (
                "relative_path",
                PropertyValue::String("rel.aseprite".into()),
            ),
            ("pos_x", PropertyValue::String("3".into())),
            ("pos_y", PropertyValue::I16(-4)),
            ("scale_x", PropertyValue::F64(f64::NAN)),
            ("scale_y", PropertyValue::F32(2.5)),
            ("angle", PropertyValue::Fixed(45 << 16)),
            ("flip_h", PropertyValue::U8(1)),
            ("flip_v", PropertyValue::String("yes".into())),
            ("pivot_x", PropertyValue::F64(f64::INFINITY)),
            ("pivot_y", PropertyValue::U16(1)),
            ("animation_states", PropertyValue::Bool(true)),
            ("src_w", PropertyValue::F64(16.0)),
            ("src_h", PropertyValue::F64(2.5)),
            ("last_modified", PropertyValue::String("now".into())),
            ("last_modified_nanos", PropertyValue::U32(2_000_000_000)),
            ("file_size", PropertyValue::I32(-1)),
            ("had_cels", PropertyValue::I64(2)),
            ("unknown", PropertyValue::I32(1)),
        ]),
    )]);
    let reopened = reopen(&sprite);
    let read = object(&reopened, layer);
    assert_eq!(read.filepath(), "");
    assert_eq!(read.relative_path(), "rel.aseprite");
    let transform = read.transform();
    assert_eq!(transform.frame.position, (0.0, -4.0));
    assert_eq!(transform.frame.scale, (1.0, 2.5));
    assert_eq!(transform.frame.angle, 45.0);
    assert!(transform.frame.flip_h && !transform.frame.flip_v);
    assert_eq!(transform.pivot, (0.5, 1.0));
    assert_eq!(read.animation_states(), "");
    assert_eq!(read.source_size(), (16, 0));
    assert_eq!(read.source_stamp(), SourceStamp::default());
    assert!(read.had_cels());
    // The unknown key is not kept.
    assert!(
        !object(&reopened, layer)
            .to_properties()
            .contains_key("unknown")
    );
    assert_eq!(read.mapping(), TimelineMapping::Loop);
}

#[test]
fn smart_object_override_map_round_trips_by_frame() {
    let (sprite, _, layer) = host(full_object());
    let reopened = reopen(&sprite);
    assert_eq!(
        object(&reopened, layer).frame_overrides(),
        full_object().frame_overrides()
    );
    let flipped = FrameTransform {
        position: (0.0, 0.0),
        scale: (1.0, 1.0),
        angle: 0.0,
        flip_h: false,
        flip_v: true,
    };
    let mut smart = SmartObject::new("x");
    smart.set_frame_override(0, Some(flipped)).unwrap();
    smart
        .set_frame_override(
            1,
            Some(FrameTransform {
                flip_h: true,
                ..flipped
            }),
        )
        .unwrap();
    let (sprite, _, layer) = host(smart.clone());
    assert_eq!(object(&reopen(&sprite), layer), &smart);
    let stored = smart.overrides_to_properties().unwrap();
    assert_eq!(
        stored["1"],
        PropertyValue::Vector(
            [0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0]
                .map(PropertyValue::F64)
                .to_vec()
        )
    );
    // Without overrides the map is not written.
    assert_eq!(SmartObject::new("x").overrides_to_properties(), None);
    let (sprite, _, _) = host(SmartObject::new("x"));
    assert_eq!(
        reopen(&sprite)
            .external_files()
            .extension_id(OVERRIDES_EXTENSION),
        None
    );

    // Each malformed entry is skipped on its own.
    let good = |x: f64| {
        PropertyValue::Vector(
            [x, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0]
                .map(PropertyValue::F64)
                .to_vec(),
        )
    };
    let mut short = match good(9.0) {
        PropertyValue::Vector(items) => items,
        _ => unreachable!(),
    };
    short.pop();
    let mut typed = match good(9.0) {
        PropertyValue::Vector(items) => items,
        _ => unreachable!(),
    };
    typed[2] = PropertyValue::I32(1);
    let mut infinite = match good(9.0) {
        PropertyValue::Vector(items) => items,
        _ => unreachable!(),
    };
    infinite[4] = PropertyValue::F64(f64::NAN);
    let overrides = map(vec![
        ("0", good(4.0)),
        ("2", good(6.0)),
        ("01", good(9.0)),
        ("-1", good(9.0)),
        ("+3", good(9.0)),
        ("x", good(9.0)),
        ("70000", good(9.0)),
        ("3", PropertyValue::Vector(short)),
        ("4", PropertyValue::Vector(typed)),
        ("5", PropertyValue::Vector(infinite)),
        ("6", PropertyValue::F64(1.0)),
    ]);
    let (sprite, layer) = flagged(&[
        (
            PROPERTIES_EXTENSION,
            map(vec![("filepath", PropertyValue::String("x".into()))]),
        ),
        (OVERRIDES_EXTENSION, overrides),
    ]);
    let reopened = reopen(&sprite);
    let read = object(&reopened, layer).frame_overrides();
    assert_eq!(read.keys().copied().collect::<Vec<_>>(), [0, 2]);
    assert_eq!(read[&0].position.0, 4.0);
    assert_eq!(read[&2].position.0, 6.0);
    assert!(read[&2].flip_v && !read[&2].flip_h);
}

#[test]
fn smart_object_had_cels_survives_property_replacement() {
    let mut smart = SmartObject::new(absolute("source.aseprite"));
    assert!(!smart.to_properties().contains_key("had_cels"));
    smart.set_had_cels(true);
    assert_eq!(smart.to_properties()["had_cels"], PropertyValue::Bool(true));

    // A saved object whose cels were all cleared stays empty.
    let (sprite, _, layer) = host(smart);
    let mut reopened = reopen(&sprite);
    assert!(object(&reopened, layer).had_cels());
    assert!(reopened.cel(0, layer).is_none());

    // Replacing the layer's user data keeps had_cels.
    reopened
        .edit_layer(layer, |info| info.set_user_data(UserData::with_text("new")))
        .unwrap();
    let reopened = reopen(&reopened);
    assert!(object(&reopened, layer).had_cels());
    assert_eq!(
        reopened.layer(layer).unwrap().user_data(),
        &UserData::with_text("new")
    );

    // Syncing with a source does not bring the cleared cels back.
    let mut source = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let source_layer = source.layer_id_at(0).unwrap();
    source
        .set_cel(0, source_layer, Cel::image(pixel(50)))
        .unwrap();
    let mut synced = reopened.clone();
    synced.sync_smart_object_timeline(layer, &source).unwrap();
    assert!(synced.cel(0, layer).is_none() && synced.cel(1, layer).is_none());

    // A never-populated object still initializes.
    let (sprite, _, layer) = host(SmartObject::new(absolute("source.aseprite")));
    let mut fresh = reopen(&sprite);
    assert!(!object(&fresh, layer).had_cels());
    fresh.sync_smart_object_timeline(layer, &source).unwrap();
    assert!(fresh.cel(0, layer).is_some());
}

#[test]
fn smart_object_source_path_is_saved_only_when_available() {
    // The stored absolute path and a relative path written for a saved
    // host both round-trip.
    let mut smart = SmartObject::new(absolute("source.aseprite"));
    smart.set_relative_path("sub/source.aseprite");
    let (sprite, _, layer) = host(smart);
    let reopened = reopen(&sprite);
    assert_eq!(
        object(&reopened, layer).filepath(),
        absolute("source.aseprite")
    );
    assert_eq!(
        object(&reopened, layer).relative_path(),
        "sub/source.aseprite"
    );

    // An unsaved host has no relative path, and none is written.
    let smart = SmartObject::new(absolute("source.aseprite"));
    assert!(!smart.to_properties().contains_key("relative_path"));
    let (sprite, _, layer) = host(smart);
    let reopened = reopen(&sprite);
    assert_eq!(object(&reopened, layer).relative_path(), "");
    assert_eq!(
        object(&reopened, layer).filepath(),
        absolute("source.aseprite")
    );
}
