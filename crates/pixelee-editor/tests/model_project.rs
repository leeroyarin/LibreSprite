// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Depth, PropertyMap, PropertyValue, Sprite};
use pixelee_editor::Session;
use pixelee_editor::commands::model_project::{EDIT_SETUP, IMPORT_MODEL, new_asset_id};
use pixelee_editor::commands::sprite::duplicate_sprite;
use pixelee_model3d::glb::issue;
use pixelee_model3d::glb::{Light, MotionKey, Settings};
use pixelee_model3d::project::{
    self, BLOCK_SIZE, Import, ProjectState, Synced, decode_settings, encode_settings,
};

/// A one-triangle GLB whose buffer carries `pad` unused bytes, to make it span chunks.
fn glb(pad: usize) -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [[-0.5f32, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 0.0]] {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    for i in [0u32, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    bin.resize(48 + pad, 0);
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":12}}],"accessors":[{{"bufferView":0,"componentType":5126,"type":"VEC3","count":3}},{{"bufferView":1,"componentType":5125,"type":"SCALAR","count":3}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"nodes":[{{"mesh":0}}]}}"#,
        bin.len()
    )
    .into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut out = Vec::new();
    let total = 28 + json.len() + bin.len();
    for word in [
        0x4654_6c67u32,
        2,
        total as u32,
        json.len() as u32,
        0x4e4f_534a,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004e_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

fn session() -> Session {
    Session::new(Project::new(Sprite::blank(16, 16, Depth::Rgba).unwrap()))
}

fn imported(bytes: &[u8]) -> (Session, ProjectState) {
    let mut session = session();
    let mut state = ProjectState::default();
    let import = Import::new("robot.glb", bytes, new_asset_id(bytes)).unwrap();
    assert!(session.import_model(&mut state, import).unwrap().is_some());
    (session, state)
}

fn asset_of(sprite: &Sprite) -> PropertyMap {
    project::embedded_model(sprite).unwrap().unwrap().clone()
}

fn id_of(result: Result<Synced, issue::ModelIssue>) -> &'static str {
    result.err().map_or("ok", |issue| issue.id)
}

fn assert_reset(state: &ProjectState) {
    assert!(state.model().is_none());
    assert_eq!(state.asset_id(), None);
    assert_eq!(state.name(), "");
    assert_eq!(state.settings, Settings::default());
}

#[test]
fn model_asset_round_trips_and_invalid_state_resets() {
    // Version 1, UUID, name, size and 36 KiB chunks.
    let bytes = glb(2 * BLOCK_SIZE);
    let (session, state) = imported(&bytes);
    assert_eq!(session.undo_label(), Some(IMPORT_MODEL));
    assert!(project::has_embedded_model(session.sprite()));
    let asset = asset_of(session.sprite());
    assert_eq!(asset.get("version"), Some(&PropertyValue::I32(1)));
    assert_eq!(
        asset.get("name"),
        Some(&PropertyValue::String("robot.glb".into()))
    );
    assert_eq!(
        asset.get("size"),
        Some(&PropertyValue::I32(bytes.len() as i32))
    );
    let id = project::asset_id(&asset).unwrap();
    assert_eq!(state.asset_id(), Some(id));
    assert_eq!(id[6] >> 4, 4, "version 4 UUID");
    assert_eq!(id[8] >> 6, 2, "RFC 4122 variant");
    assert_ne!(new_asset_id(&bytes), new_asset_id(&bytes));
    let Some(PropertyValue::Vector(chunks)) = asset.get("glb") else {
        panic!("glb chunks");
    };
    let tail = bytes.len() - 2 * BLOCK_SIZE;
    let lengths: Vec<usize> = chunks
        .iter()
        .map(|c| match c {
            PropertyValue::String(s) => s.len(),
            _ => 0,
        })
        .collect();
    assert_eq!(lengths, [49_152, 49_152, 4 * tail.div_ceil(3)]);
    assert_eq!(project::decode_asset(&asset).unwrap(), bytes);

    // Chunk boundaries.
    for size in [
        20,
        BLOCK_SIZE - 1,
        BLOCK_SIZE,
        BLOCK_SIZE + 1,
        2 * BLOCK_SIZE,
    ] {
        let data: Vec<u8> = (0..size).map(|i| (i * 7 % 251) as u8).collect();
        let asset = project::encode_asset("a.glb", &data, [1; 16]);
        let Some(PropertyValue::Vector(chunks)) = asset.get("glb") else {
            panic!("glb chunks");
        };
        assert_eq!(chunks.len(), size.div_ceil(BLOCK_SIZE), "{size}");
        assert_eq!(project::decode_asset(&asset).unwrap(), data, "{size}");
    }

    // Integers of any stored width are read.
    let mut narrow = asset.clone();
    narrow.insert("version".into(), PropertyValue::U8(1));
    narrow.insert("size".into(), PropertyValue::I64(bytes.len() as i64));
    assert_eq!(project::decode_asset(&narrow).unwrap(), bytes);
    narrow.insert("size".into(), PropertyValue::U16(bytes.len() as u16));
    assert_eq!(
        project::decode_asset(&narrow).unwrap_err().id,
        issue::PROJECT
    );

    for (version, expected) in [
        (PropertyValue::U8(0), issue::ASSET_VERSION),
        (PropertyValue::I8(-1), issue::PROJECT),
        (PropertyValue::U32(0x8000_0000), issue::PROJECT),
    ] {
        let mut asset = asset.clone();
        asset.insert("version".into(), version);
        assert_eq!(project::decode_asset(&asset).unwrap_err().id, expected);
    }
    // Size limits, and a chunk past the end.
    let tiny = project::encode_asset("a.glb", &[1; 19], [1; 16]);
    assert_eq!(project::decode_asset(&tiny).unwrap_err().id, issue::PROJECT);
    let huge = project::encode_asset("a.glb", &vec![0; 32 * 1024 * 1024 + 1], [1; 16]);
    assert_eq!(project::decode_asset(&huge).unwrap_err().id, issue::PROJECT);
    let mut extra = asset.clone();
    if let Some(PropertyValue::Vector(chunks)) = extra.get_mut("glb") {
        chunks.push(PropertyValue::String(String::new()));
    }
    assert_eq!(
        project::decode_asset(&extra).unwrap_err().id,
        issue::PROJECT
    );
    // A scene alone is no embedded model.
    let mut scene_only = Sprite::blank(8, 8, Depth::Rgba).unwrap();
    project::set_scene(&mut scene_only, "{}".into()).unwrap();
    assert!(!project::has_embedded_model(&scene_only));
    assert_eq!(project::embedded_model(&scene_only), Ok(None));
    assert_eq!(project::saved_scene(&scene_only), "{}");
    // Import fits the model.
    assert_ne!(state.settings, Settings::default());

    // Save and reopen.
    let file = session.to_bytes("aseprite").unwrap().primary;
    let reopened = Session::from_bytes("aseprite", file).unwrap();
    let mut fresh = ProjectState::default();
    assert_eq!(
        fresh.sync(reopened.sprite(), reopened.revision(), false),
        Ok(Synced::Model)
    );
    assert_eq!(fresh.name(), "robot.glb");
    assert_eq!(fresh.asset_id(), Some(id));
    assert_eq!(fresh.settings, state.settings);
    assert_eq!(fresh.model().unwrap().bytes(), &bytes[..]);

    // Duplicate, and the copy a baked sprite gets.
    let copy = duplicate_sprite(session.sprite(), false).unwrap();
    assert_eq!(asset_of(&copy), asset);
    let mut baked = Sprite::blank(8, 8, Depth::Rgba).unwrap();
    project::copy_project(session.sprite(), &mut baked).unwrap();
    assert_eq!(asset_of(&baked), asset);
    assert_eq!(
        project::saved_scene(&baked),
        project::saved_scene(session.sprite())
    );
    let mut untouched = Sprite::blank(8, 8, Depth::Rgba).unwrap();
    project::copy_project(&untouched.clone(), &mut untouched).unwrap();
    assert!(!project::has_embedded_model(&untouched));
    assert_eq!(project::saved_scene(&untouched), "");

    // Each broken asset or scene resets the studio and reports its issue.
    let good = session.sprite().clone();
    let scene = project::saved_scene(&good).to_string();
    let with_asset = |change: &dyn Fn(&mut PropertyMap)| {
        let mut sprite = good.clone();
        let mut asset = asset.clone();
        change(&mut asset);
        project::set_asset(&mut sprite, asset).unwrap();
        sprite
    };
    let with_scene = |scene: String| {
        let mut sprite = good.clone();
        project::set_scene(&mut sprite, scene).unwrap();
        sprite
    };
    fn chunk(i: usize, f: fn(&str) -> PropertyValue) -> impl Fn(&mut PropertyMap) {
        move |asset: &mut PropertyMap| {
            if let Some(PropertyValue::Vector(chunks)) = asset.get_mut("glb")
                && let PropertyValue::String(s) = &chunks[i]
            {
                chunks[i] = f(s);
            }
        }
    }
    let set = |key: &'static str, value: PropertyValue| {
        move |asset: &mut PropertyMap| {
            asset.insert(key.into(), value.clone());
        }
    };
    let mut not_a_map = good.clone();
    let group = not_a_map
        .external_files()
        .extension_id(project::GROUP)
        .unwrap();
    not_a_map
        .user_data
        .set_extension_property(group, project::ASSET, PropertyValue::Bool(true))
        .unwrap();
    let mut corrupt = bytes.clone();
    corrupt[0] = b'X';
    let cases: Vec<(&str, Sprite, &str)> = vec![
        (
            "version 2",
            with_asset(&set("version", PropertyValue::I32(2))),
            issue::ASSET_VERSION,
        ),
        (
            "negative size",
            with_asset(&set("size", PropertyValue::I32(-1))),
            issue::PROJECT,
        ),
        (
            "huge size",
            with_asset(&set("size", PropertyValue::U64(u64::MAX))),
            issue::PROJECT,
        ),
        (
            "float size",
            with_asset(&set("size", PropertyValue::F64(20.0))),
            issue::PROJECT,
        ),
        (
            "size 19",
            with_asset(&set("size", PropertyValue::I32(19))),
            issue::PROJECT,
        ),
        (
            "size over 32 MiB",
            with_asset(&set("size", PropertyValue::I32(32 * 1024 * 1024 + 1))),
            issue::PROJECT,
        ),
        (
            "chunk missing",
            with_asset(&|a: &mut PropertyMap| {
                if let Some(PropertyValue::Vector(c)) = a.get_mut("glb") {
                    c.pop();
                }
            }),
            issue::PROJECT,
        ),
        (
            "glb not a list",
            with_asset(&set("glb", PropertyValue::String("x".into()))),
            issue::PROJECT,
        ),
        (
            "short chunk",
            with_asset(&chunk(2, |s| {
                PropertyValue::String(s[..s.len() - 4].into())
            })),
            issue::PROJECT,
        ),
        (
            "chunk with early padding",
            with_asset(&chunk(0, |s| {
                PropertyValue::String(format!("{}==", &s[..s.len() - 2]))
            })),
            issue::PROJECT,
        ),
        (
            "chunk with a bad character",
            with_asset(&chunk(1, |s| {
                PropertyValue::String(format!("!{}", &s[1..]))
            })),
            issue::PROJECT,
        ),
        (
            "chunk not text",
            with_asset(&chunk(0, |_| PropertyValue::I32(0))),
            issue::PROJECT,
        ),
        (
            "id not a UUID",
            with_asset(&set("id", PropertyValue::String("id".into()))),
            issue::PROJECT,
        ),
        (
            "name not text",
            with_asset(&set("name", PropertyValue::I32(1))),
            issue::PROJECT,
        ),
        ("asset not a map", not_a_map, issue::PROJECT),
        (
            "bytes not a GLB",
            {
                let mut sprite = good.clone();
                project::set_asset(
                    &mut sprite,
                    project::encode_asset("x.glb", &corrupt, [9; 16]),
                )
                .unwrap();
                sprite
            },
            issue::INCOMPLETE,
        ),
        ("scene not JSON", with_scene("{".into()), issue::PROJECT),
        ("scene missing", with_scene(String::new()), issue::PROJECT),
        (
            "scene version 2",
            with_scene(scene.replacen("\"version\": 1", "\"version\": 2", 1)),
            issue::SCENE_VERSION,
        ),
        (
            "scene the model refuses",
            with_scene(scene.replacen("\"width\": 64", "\"width\": 4", 1)),
            issue::OUTPUT_SIZE,
        ),
    ];
    let mut revision = 100;
    for (name, sprite, expected) in cases {
        // A loaded studio reads the asset again only when its id changes, so broken assets
        // with the same id are checked as a file being opened.
        let mut studio = ProjectState::default();
        if name.starts_with("scene") || name == "bytes not a GLB" {
            assert_eq!(
                studio.sync(&good, revision, false),
                Ok(Synced::Model),
                "{name}"
            );
            revision += 1;
        }
        let got = id_of(studio.sync(&sprite, revision, false));
        assert!(
            got == expected || got.starts_with(expected),
            "{name}: {got}"
        );
        assert_reset(&studio);
        // The same revision is not read again; a later good one loads the model again.
        assert_eq!(
            studio.sync(&sprite, revision, false),
            Ok(Synced::Unchanged),
            "{name}"
        );
        revision += 1;
        assert_eq!(
            studio.sync(&good, revision, false),
            Ok(Synced::Model),
            "{name}"
        );
        revision += 1;
    }
}

/// Settings whose scene is exactly 60,000 bytes, and the same with one byte more.
fn sized() -> (Settings, Settings) {
    let base = encode_settings(&Settings::default()).unwrap().len();
    // Each key "[10000, [0, 0, 0]]" adds 18 bytes and a 2-byte separator.
    let count = (60_000 - base + 2) / 20;
    let mut s = Settings {
        position: (0..count)
            .map(|i| MotionKey {
                time: 10_000 + i as i32,
                value: [0.0; 3],
            })
            .collect(),
        ..Settings::default()
    };
    let short = 60_000 - encode_settings(&s).unwrap().len();
    // Writing 10 for 0 adds one byte.
    for i in 0..=short {
        s.position[i / 3].value[i % 3] = 10.0;
    }
    let over = s.clone();
    s.position[short / 3].value[short % 3] = 0.0;
    (s, over)
}

/// Settings unlike the defaults in every stored field, all exact in f32.
fn rich() -> Settings {
    let mut s = Settings {
        orientation: [90.0, -45.0, 12.5],
        heading: 30.0,
        model_scale: 2.5,
        base_pivot: true,
        yaw: -60.0,
        pitch: 20.0,
        target: [0.25, -0.5, 1.0],
        framing: 1.75,
        width: 96,
        height: 48,
        ambient: 0.5,
        shadow_strength: 0.25,
        ground_shadow: false,
        lights: vec![
            Light::default(),
            Light {
                enabled: false,
                point: true,
                color: [1.0, 0.5, 0.25],
                intensity: 2.0,
                position: [0.5, 2.0, -1.0],
                range: 4.5,
                azimuth: 10.0,
                elevation: -5.0,
            },
        ],
        shades_enabled: true,
        shades: 5,
        clip: Some(0),
        turntable: true,
        fit_sequence_on_bake: false,
        hold_position: [true, false, true],
        position: vec![MotionKey {
            time: 0,
            value: [0.0, 1.0, 0.0],
        }],
        rotation: vec![
            MotionKey {
                time: 0,
                value: [0.0; 3],
            },
            MotionKey {
                time: 500,
                value: [0.0, 90.0, 0.0],
            },
        ],
        scale: vec![MotionKey {
            time: 250,
            value: [1.5, 0.0, 0.0],
        }],
        ..Settings::default()
    };
    s.outline.enabled = true;
    s.outline.width = 3;
    s.outline.color = [10, 20, 30, 200];
    s.outline.separate_layer = true;
    s.timing.start = 120.0;
    s.timing.end = 840.0;
    s.timing.speed = 1.5;
    s.timing.fps = 8;
    s.timing.export_frames = 24;
    s.timing.looping = false;
    s.pose.posture = -20.0;
    s.pose.guard = 15.0;
    s.pose.arm_space = 5.0;
    s.pose.stance = -100.0;
    s.pose.activity = 150.0;
    s
}

const OPTIONAL: [&str; 17] = [
    "shadowStrength",
    "groundShadow",
    "shadesEnabled",
    "shades",
    "outlineEnabled",
    "outlineWidth",
    "outlineColor",
    "outlineSeparateLayer",
    "exportFrames",
    "holdPositionX",
    "holdPositionY",
    "holdPositionZ",
    "fitSequenceOnBake",
    "posture",
    "guard",
    "armSpace",
    "stance",
];

const REQUIRED: [&str; 23] = [
    "version",
    "orientation",
    "heading",
    "modelScale",
    "basePivot",
    "yaw",
    "pitch",
    "target",
    "framing",
    "width",
    "height",
    "ambient",
    "lights",
    "clip",
    "start",
    "end",
    "fps",
    "speed",
    "loop",
    "turntable",
    "position",
    "rotation",
    "scale",
];

/// The scene text without `key` and its value.
fn without(scene: &str, key: &str) -> String {
    let mut json = serde_like::parse(scene);
    json.retain(|(k, _)| k != key);
    serde_like::write(&json)
}

/// Just enough JSON object handling to drop top-level keys from a scene.
mod serde_like {
    pub type Object = Vec<(String, String)>;

    pub fn parse(text: &str) -> Object {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let (mut i, mut depth, mut start, mut key) = (1, 0, 1, String::new());
        while i < bytes.len() - 1 {
            match bytes[i] {
                b'[' | b'{' => depth += 1,
                b']' | b'}' => depth -= 1,
                b'"' if depth == 0 && key.is_empty() => {
                    let end = text[i + 1..].find('"').unwrap() + i + 1;
                    key = text[i + 1..end].into();
                    i = end + 2;
                    start = i + 1;
                }
                b',' if depth == 0 => {
                    out.push((std::mem::take(&mut key), text[start..i].trim().into()));
                }
                _ => {}
            }
            i += 1;
        }
        out.push((key, text[start..bytes.len() - 1].trim().into()));
        out
    }

    pub fn write(object: &Object) -> String {
        let items: Vec<String> = object
            .iter()
            .map(|(k, v)| format!("\"{k}\": {v}"))
            .collect();
        format!("{{{}}}", items.join(", "))
    }
}

#[test]
fn model_scene_round_trips_and_resyncs_after_history() {
    // Every stored field survives the scene text.
    let s = rich();
    let scene = encode_settings(&s).unwrap();
    assert_eq!(decode_settings(&scene).unwrap(), s);
    assert!(scene.contains("\"clip\": 0") && scene.contains("\"speed\": 1.5"));
    assert!(scene.contains("\"outlineColor\": [10, 20, 30, 200]"));
    assert!(scene.contains("\"scale\": [[250, [1.5, 0, 0]]]"));
    let rest = Settings::default();
    let rest_scene = encode_settings(&rest).unwrap();
    assert!(rest_scene.contains("\"clip\": -1"));
    assert_eq!(decode_settings(&rest_scene).unwrap(), rest);

    // Legacy scenes without the later fields keep their defaults.
    let mut legacy = scene.clone();
    for key in OPTIONAL.iter().chain(&["activity"]) {
        legacy = without(&legacy, key);
    }
    let old = decode_settings(&legacy).unwrap();
    let expected = Settings {
        shadow_strength: rest.shadow_strength,
        ground_shadow: rest.ground_shadow,
        shades_enabled: rest.shades_enabled,
        shades: rest.shades,
        outline: rest.outline.clone(),
        fit_sequence_on_bake: rest.fit_sequence_on_bake,
        hold_position: rest.hold_position,
        pose: rest.pose,
        timing: pixelee_model3d::glb::Timing {
            export_frames: 0,
            ..s.timing
        },
        ..s.clone()
    };
    assert_eq!(old, expected);
    for key in REQUIRED {
        assert_eq!(
            decode_settings(&without(&scene, key)).unwrap_err().id,
            issue::PROJECT,
            "{key}"
        );
    }

    // The 60,000 byte limit, for reading and writing.
    let padded = format!("{scene:<60000}");
    assert_eq!(decode_settings(&padded).unwrap(), s);
    assert_eq!(
        decode_settings(&format!("{padded} ")).unwrap_err().id,
        issue::PROJECT
    );
    let mut long = s.clone();
    long.position = (0..2000)
        .map(|time| MotionKey {
            time,
            value: [0.123_456_79; 3],
        })
        .collect();
    assert_eq!(encode_settings(&long).unwrap_err().id, issue::SCENE_SIZE);
    let (fits, over) = sized();
    assert_eq!(encode_settings(&fits).unwrap().len(), 60_000);
    assert_eq!(encode_settings(&over).unwrap_err().id, issue::SCENE_SIZE);

    // Field checks: number range, whole integers, colours, lights and keys.
    for (from, to) in [
        ("\"yaw\": -60", "\"yaw\": 1e16"),
        ("\"yaw\": -60", "\"yaw\": \"-60\""),
        ("\"width\": 96", "\"width\": 96.5"),
        ("\"width\": 96", "\"width\": -96"),
        ("\"fps\": 8", "\"fps\": 10000001"),
        ("\"clip\": 0", "\"clip\": -2"),
        ("\"shades\": 5", "\"shades\": -1"),
        (
            "\"outlineColor\": [10, 20, 30, 200]",
            "\"outlineColor\": [10, 20, 30, 256]",
        ),
        (
            "\"outlineColor\": [10, 20, 30, 200]",
            "\"outlineColor\": [10, 20, 30]",
        ),
        (
            "\"outlineColor\": [10, 20, 30, 200]",
            "\"outlineColor\": [10, 20, 30, 200, 1]",
        ),
        ("\"target\": [0.25, -0.5, 1]", "\"target\": [0.25, -0.5]"),
        ("\"basePivot\": true", "\"basePivot\": 1"),
        ("\"posture\": -20", "\"posture\": \"x\""),
        ("\"range\": 4.5", "\"reach\": 4.5"),
        (
            "\"scale\": [[250, [1.5, 0, 0]]]",
            "\"scale\": [[250, [1.5, 0, 0], 1]]",
        ),
        ("\"scale\": [[250, [1.5, 0, 0]]]", "\"scale\": {}"),
        ("\"lights\": [", "\"lights\": [1, "),
    ] {
        assert!(scene.contains(from), "{from}");
        assert_eq!(
            decode_settings(&scene.replacen(from, to, 1))
                .unwrap_err()
                .id,
            issue::PROJECT,
            "{to}"
        );
    }
    let five = format!("\"lights\": [{0}, {0}, {0}, {0}, {0}]", {
        let start = scene.find("\"lights\": [").unwrap() + 11;
        let end = scene[start..].find('}').unwrap() + start + 1;
        scene[start..end].to_string()
    });
    let mut many = scene.clone();
    let start = many.find("\"lights\": [").unwrap();
    let end = many[start..].find("}]").unwrap() + start + 2;
    many.replace_range(start..end, &five);
    assert_eq!(decode_settings(&many).unwrap_err().id, issue::PROJECT);
    let many_keys = format!(
        "\"position\": [{}]",
        (0..257)
            .map(|t| format!("[{t}, [0, 0, 0]]"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let keys = scene.replacen("\"position\": [[0, [0, 1, 0]]]", &many_keys, 1);
    assert_eq!(decode_settings(&keys).unwrap_err().id, issue::PROJECT);
    // Times are written as whole milliseconds, and a non-finite number as null.
    let mut odd = s.clone();
    odd.timing.start = 120.4;
    odd.timing.end = 840.6;
    let text = encode_settings(&odd).unwrap();
    assert!(text.contains("\"start\": 120") && text.contains("\"end\": 841"));
    odd.timing.start = f64::NAN;
    odd.timing.end = f64::INFINITY;
    odd.yaw = f32::INFINITY;
    let text = encode_settings(&odd).unwrap();
    assert!(text.contains("\"start\": null") && text.contains("\"yaw\": null"));
    assert!(text.contains("\"end\": null"));
    assert_eq!(decode_settings(&text).unwrap_err().id, issue::PROJECT);

    // Undo labels and the studio following history.
    let (mut session, mut state) = imported(&glb(0));
    let imported_settings = state.settings.clone();
    let after_import = session.revision();
    assert_eq!(
        state.sync(session.sprite(), after_import, false),
        Ok(Synced::Unchanged)
    );
    assert_eq!(session.commit_model(&mut state).unwrap().map(|_| ()), None);
    assert_eq!(state.commit(), Ok(None));
    // Storing the same asset and scene records nothing.
    let stored = asset_of(session.sprite());
    let scene = state.serialized().to_string();
    assert!(
        session
            .set_model_project(stored, scene, IMPORT_MODEL)
            .unwrap()
            .is_none()
    );
    let committed = session.committed();
    state.settings.yaw = 10.0;
    state.settings.lights[0].intensity = 1.5;
    state.settings.shades_enabled = true;
    state.settings.outline.enabled = true;
    state.settings.timing.fps = 8;
    state.settings.timing.export_frames = 24;
    state.settings.model_scale = 3.0;
    let edited = state.settings.clone();
    assert!(session.commit_model(&mut state).unwrap().is_some());
    assert_eq!(session.committed(), committed + 1);
    assert_eq!(session.undo_label(), Some(EDIT_SETUP));
    assert_eq!(state.serialized(), project::saved_scene(session.sprite()));
    assert_eq!(
        state.sync(session.sprite(), session.revision(), false),
        Ok(Synced::Unchanged)
    );
    // Storing the same scene again records nothing.
    assert!(
        session
            .set_model_scene(state.serialized().into())
            .unwrap()
            .is_none()
    );
    assert_eq!(session.committed(), committed + 1);
    // A refused change keeps the settings and stores nothing.
    let mut bad = edited.clone();
    bad.width = 4;
    assert_eq!(state.apply(bad).unwrap_err().id, issue::OUTPUT_SIZE);
    assert_eq!(state.settings, edited);
    let mut bad = edited.clone();
    // Valid settings whose scene is too long to store.
    bad.rotation = (0..256)
        .map(|time| MotionKey {
            time,
            value: [1.234_567_9e-30; 3],
        })
        .collect();
    bad.position = bad.rotation.clone();
    assert_eq!(state.apply(bad.clone()).unwrap_err().id, issue::SCENE_SIZE);
    assert_eq!(state.settings, edited);
    state.settings = bad;
    assert_eq!(state.commit().unwrap_err().id, issue::SCENE_SIZE);
    state.settings = edited.clone();
    state.settings.width = 4;
    assert!(session.commit_model(&mut state).is_err());
    assert_eq!(state.commit().unwrap_err().id, issue::OUTPUT_SIZE);
    assert_eq!(session.committed(), committed + 1);
    let mut next = edited.clone();
    next.ambient = 1.0;
    let scene = state.apply(next.clone()).unwrap().unwrap();
    assert_eq!(state.settings, next);
    assert_eq!(
        state.apply(next.clone()).unwrap().as_deref(),
        Some(&scene[..])
    );
    state.settings = edited.clone();

    session.undo().unwrap();
    assert_eq!(session.redo_label(), Some(EDIT_SETUP));
    assert_eq!(
        state.sync(session.sprite(), session.revision(), false),
        Ok(Synced::Settings)
    );
    assert_eq!(state.settings, imported_settings);
    assert!(state.model().is_some());
    // A later revision with the same project changes nothing.
    assert_eq!(
        state.sync(session.sprite(), session.revision() + 1000, false),
        Ok(Synced::Unchanged)
    );
    session.redo().unwrap();
    assert_eq!(
        state.sync(session.sprite(), session.revision(), false),
        Ok(Synced::Settings)
    );
    assert_eq!(state.settings, edited);
    assert_eq!(
        state.sync(session.sprite(), session.revision(), true),
        Ok(Synced::Settings)
    );

    session.undo().unwrap();
    session.undo().unwrap();
    assert_eq!(
        state.sync(session.sprite(), session.revision(), false),
        Ok(Synced::Model)
    );
    assert!(state.model().is_none());
    assert_eq!(state.settings, Settings::default());
    assert_eq!(state.commit().unwrap(), None);
    session.redo().unwrap();
    assert_eq!(
        state.sync(session.sprite(), session.revision(), false),
        Ok(Synced::Model)
    );
    assert_eq!(state.name(), "robot.glb");
    assert_eq!(state.settings, imported_settings);

    // Swapping in another GLB with its settings is one step under its own label.
    let other = glb(64);
    let swapped = Import::new("other.glb", &other, new_asset_id(&other)).unwrap();
    session
        .set_model_project(swapped.asset.clone(), swapped.scene.clone(), "Remove Clip")
        .unwrap()
        .unwrap();
    assert_eq!(session.undo_label(), Some("Remove Clip"));
    assert_eq!(
        state.sync(session.sprite(), session.revision(), false),
        Ok(Synced::Model)
    );
    assert_eq!(state.name(), "other.glb");
    assert_eq!(state.model().unwrap().bytes(), &other[..]);
    // Storing the same asset with a new scene changes only the scene.
    let mut moved = swapped.settings.clone();
    moved.yaw = 0.0;
    let scene = encode_settings(&moved).unwrap();
    session
        .set_model_project(swapped.asset.clone(), scene, "Edit")
        .unwrap()
        .unwrap();
    assert_eq!(
        state.sync(session.sprite(), session.revision(), false),
        Ok(Synced::Settings)
    );
    assert_eq!(state.settings, moved);
}
