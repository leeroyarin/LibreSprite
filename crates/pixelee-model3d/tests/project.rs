// SPDX-License-Identifier: GPL-2.0-only

use std::io::{self, Cursor, Read};
use std::path::Path;

use pixelee_model3d::glb::issue;
use pixelee_model3d::glb::{Light, Model, MotionKey, Settings};
use pixelee_model3d::project::{
    CONFIG_FILE_LIMIT, READ_FAILED, apply_config, config_dir, config_file_name, config_save_path,
    encode_config, encode_settings, paste_config, read_config,
};

const DEFAULT_CONFIG: &str = r#"{
  "camera": {
    "framing": 1,
    "pitch": 30,
    "target": [0, 0, 0],
    "yaw": 45
  },
  "lighting": {
    "ambient": 0.35,
    "groundShadow": true,
    "lights": [
      {
        "azimuth": 35,
        "color": [1, 1, 1],
        "elevation": 50,
        "enabled": true,
        "intensity": 0.8,
        "point": false,
        "position": [1, 1, 1],
        "range": 3
      }
    ],
    "shades": 3,
    "shadesEnabled": false,
    "shadowStrength": 1
  },
  "model": {
    "basePivot": false,
    "heading": 0,
    "modelScale": 1,
    "orientation": [0, 0, 0]
  },
  "motion": {
    "holdPositionX": false,
    "holdPositionY": false,
    "holdPositionZ": false
  },
  "output": {
    "exportFrames": 0,
    "fitSequenceOnBake": true,
    "fps": 12,
    "height": 64,
    "outlineColor": [0, 0, 0, 255],
    "outlineEnabled": false,
    "outlineSeparateLayer": false,
    "outlineWidth": 1,
    "width": 64
  },
  "version": 1
}
"#;

/// A project with a clip, a range, timing and motion keys a config must not touch.
fn animated() -> Settings {
    let mut s = Settings {
        clip: Some(2),
        turntable: true,
        position: vec![MotionKey {
            time: 0,
            value: [0.0, 1.0, 0.0],
        }],
        rotation: vec![MotionKey {
            time: 100,
            value: [0.0, 45.0, 0.0],
        }],
        scale: vec![MotionKey {
            time: 200,
            value: [2.0, 0.0, 0.0],
        }],
        ..Settings::default()
    };
    s.timing.start = 250.0;
    s.timing.end = 750.0;
    s.timing.speed = 2.0;
    s.timing.looping = false;
    s
}

/// Settings from another model, unlike the defaults in every config field.
fn styled() -> Settings {
    let mut s = Settings {
        orientation: [90.0, 0.0, 0.0],
        heading: 15.0,
        model_scale: 2.5,
        base_pivot: true,
        yaw: 10.0,
        pitch: -20.0,
        target: [0.5, 0.25, 0.0],
        framing: 3.0,
        width: 128,
        height: 32,
        ambient: 0.75,
        shadow_strength: 0.5,
        ground_shadow: false,
        shades_enabled: true,
        shades: 6,
        hold_position: [false, true, false],
        fit_sequence_on_bake: false,
        lights: vec![
            Light {
                point: true,
                intensity: 1.5,
                ..Light::default()
            },
            Light::default(),
        ],
        ..Settings::default()
    };
    s.timing.fps = 24;
    s.timing.export_frames = 16;
    s.outline.enabled = true;
    s.outline.width = 2;
    s.outline.color = [255, 0, 0, 128];
    s.outline.separate_layer = true;
    s
}

/// Only the fields a config carries.
fn shared(s: &Settings) -> String {
    encode_config(s).unwrap()
}

fn err(result: issue::Result<Settings>) -> &'static str {
    result.err().map_or("ok", |issue| issue.id)
}

#[test]
fn model_configs_preserve_animation_state() {
    assert_eq!(encode_config(&Settings::default()).unwrap(), DEFAULT_CONFIG);

    // Copy one model's look onto another project: the look moves, the animation stays.
    let config = shared(&styled());
    let current = animated();
    let next = apply_config(&current, &config).unwrap();
    assert_eq!(shared(&next), config);
    assert_eq!(next.clip, current.clip);
    assert_eq!(next.timing.start, 250.0);
    assert_eq!(next.timing.end, 750.0);
    assert_eq!(next.timing.speed, 2.0);
    assert!(!next.timing.looping);
    assert!(next.turntable);
    assert_eq!(
        (&next.position, &next.rotation, &next.scale),
        (&current.position, &current.rotation, &current.scale)
    );
    assert_eq!((next.timing.fps, next.timing.export_frames), (24, 16));
    assert_eq!(next.lights.len(), 2);
    assert_eq!(next.model_scale, 2.5);

    // Partial sections change only what they hold.
    let partial = apply_config(&current, r#"{"lighting": {"ambient": 1.5}, "model": {}}"#).unwrap();
    assert_eq!(
        partial,
        Settings {
            ambient: 1.5,
            ..current.clone()
        }
    );
    let output = apply_config(
        &current,
        r#"{"output": {"width": 32, "outlineColor": [1, 2, 3, 4]}, "motion": {"holdPositionZ": true}}"#,
    )
    .unwrap();
    let mut expected = current.clone();
    expected.width = 32;
    expected.outline.color = [1, 2, 3, 4];
    expected.hold_position[2] = true;
    assert_eq!(output, expected);
    let camera = apply_config(&current, r#"{"camera": {"target": [1, 2, 3]}}"#).unwrap();
    assert_eq!(
        camera,
        Settings {
            target: [1.0, 2.0, 3.0],
            ..current.clone()
        }
    );

    // The flat form, as a scene or older preset holds it.
    let flat = apply_config(
        &current,
        r#"{"yaw": 30, "modelScale": 4, "lights": [], "shades": 7, "fps": 6}"#,
    )
    .unwrap();
    let mut expected = Settings {
        yaw: 30.0,
        model_scale: 4.0,
        lights: Vec::new(),
        shades: 7,
        ..current.clone()
    };
    expected.timing.fps = 6;
    assert_eq!(flat, expected);
    let scene = encode_settings(&styled()).unwrap();
    let from_scene = apply_config(&current, &scene).unwrap();
    assert_eq!(shared(&from_scene), config);
    assert_eq!(from_scene.clip, current.clip);
    assert_eq!(from_scene.position, current.position);
    // With a section present, flat keys are ignored.
    let mixed = apply_config(&current, r#"{"yaw": 30, "camera": {"pitch": 10}}"#).unwrap();
    assert_eq!(
        mixed,
        Settings {
            pitch: 10.0,
            ..current.clone()
        }
    );
    for flat_key in [
        "\"heading\": 1",
        "\"basePivot\": true",
        "\"framing\": 2",
        "\"groundShadow\": false",
        "\"shadesEnabled\": true",
        "\"shadowStrength\": 0.5",
        "\"holdPositionX\": true",
        "\"height\": 16",
        "\"exportFrames\": 3",
        "\"fitSequenceOnBake\": false",
        "\"outlineEnabled\": true",
        "\"outlineWidth\": 4",
        "\"outlineSeparateLayer\": true",
        "\"orientation\": [0, 90, 0]",
        "\"pitch\": 5",
        "\"target\": [0, 1, 0]",
        "\"ambient\": 1",
        "\"width\": 16",
        "\"outlineColor\": [0, 0, 0, 0]",
        "\"holdPositionY\": true",
        "\"holdPositionZ\": true",
    ] {
        let applied = apply_config(&current, &format!("{{{flat_key}}}")).unwrap();
        assert_ne!(applied, current, "{flat_key}");
    }

    // Version and shape.
    assert_eq!(
        err(apply_config(&current, r#"{"version": 1, "camera": {}}"#)),
        "ok"
    );
    assert_eq!(
        err(apply_config(&current, r#"{"version": 2, "camera": {}}"#)),
        issue::SCENE_VERSION
    );
    assert_eq!(
        err(apply_config(&current, r#"{"version": "1", "camera": {}}"#)),
        issue::PROJECT
    );
    for bad in [
        "",
        "[1]",
        "{}",
        r#"{"version": 1}"#,
        r#"{"clip": 1, "start": 0}"#,
        r#"{"model": 3}"#,
        r#"{"camera": []}"#,
        r#"{"lighting": null}"#,
        r#"{"motion": true}"#,
        r#"{"output": "x"}"#,
        r#"{"camera": {"yaw": "x"}}"#,
        r#"{"camera": {"pitch": 1e16}}"#,
        r#"{"model": {"orientation": [1, 2]}}"#,
        r#"{"model": {"basePivot": 0}}"#,
        r#"{"output": {"width": 1.5}}"#,
        r#"{"output": {"fps": 20000000}}"#,
        r#"{"output": {"outlineColor": [0, 0, 0, 256]}}"#,
        r#"{"lighting": {"shades": -2}}"#,
        r#"{"lighting": {"lights": [{"enabled": true}]}}"#,
        r#"{"lighting": {"lights": [1]}}"#,
    ] {
        assert_eq!(err(apply_config(&current, bad)), issue::PROJECT, "{bad}");
    }
    let five = format!(
        r#"{{"lighting": {{"lights": [{}]}}}}"#,
        [r#"{"enabled": true, "point": false, "color": [1, 1, 1], "intensity": 1, "position": [0, 0, 0], "range": 1, "azimuth": 0, "elevation": 0}"#; 5].join(", ")
    );
    assert_eq!(err(apply_config(&current, &five)), issue::PROJECT);
    let four = five.replacen(r#"{"enabled": true"#, r#"{"enabled": false"#, 1).replacen(
        r#", {"enabled": true, "point": false, "color": [1, 1, 1], "intensity": 1, "position": [0, 0, 0], "range": 1, "azimuth": 0, "elevation": 0}"#,
        "",
        1,
    );
    let lit = apply_config(&current, &four).unwrap();
    assert_eq!(lit.lights.len(), 4);
    assert!(!lit.lights[0].enabled);
    let long = format!("{config:<60001}");
    assert_eq!(err(apply_config(&current, &long)), issue::PROJECT);
    assert_eq!(err(apply_config(&current, &long[..60_000])), "ok");
    let mut crowded = styled();
    crowded.lights = vec![Light::default(); 400];
    assert_eq!(encode_config(&crowded).unwrap_err().id, issue::SCENE_SIZE);

    // Copy and paste.
    assert_eq!(err(paste_config(&current, None)), issue::CLIPBOARD_EMPTY);
    assert_eq!(
        err(paste_config(&current, Some(""))),
        issue::CLIPBOARD_EMPTY
    );
    assert_eq!(paste_config(&current, Some(&config)).unwrap(), next);
    assert_eq!(err(paste_config(&current, Some("x"))), issue::PROJECT);

    // Save and load files.
    assert_eq!(read_config(Cursor::new(config.clone())).unwrap(), config);
    let full = config.clone() + &" ".repeat(CONFIG_FILE_LIMIT - config.len());
    assert_eq!(read_config(Cursor::new(full.clone())).unwrap(), full);
    assert_eq!(
        read_config(Cursor::new(format!("{full} "))).unwrap_err().id,
        issue::PROJECT
    );
    assert_eq!(
        read_config(Cursor::new(vec![0xff, 0xfe])).unwrap_err().id,
        issue::PROJECT
    );
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("disk"))
        }
    }
    assert_eq!(read_config(Broken).unwrap_err().id, READ_FAILED);
    assert_eq!(
        config_dir(Path::new("user")),
        Path::new("user").join("easymetric").join("configs")
    );
    assert_eq!(config_file_name("robot.glb"), "robot.json");
    assert_eq!(config_file_name("dir/robot.v2.glb"), "robot.v2.json");
    assert_eq!(config_file_name(""), "model.json");
    assert_eq!(
        config_save_path(Path::new("a/look")),
        Path::new("a/look.json")
    );
    assert_eq!(
        config_save_path(Path::new("a/look.JSON")),
        Path::new("a/look.JSON")
    );
    assert_eq!(
        config_save_path(Path::new("a/look.txt")),
        Path::new("a/look.txt.json")
    );
}

/// A one-triangle GLB.
fn triangle() -> Model {
    let mut bin = Vec::new();
    for v in [[-0.5f32, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 0.0]] {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    for i in [0u32, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let mut json = br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":48}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":12}],"accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":3},{"bufferView":1,"componentType":5125,"type":"SCALAR","count":3}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],"nodes":[{"mesh":0}]}"#.to_vec();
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
    Model::load(&out).unwrap()
}

#[test]
fn model_pose_tweaks_are_stored_and_checked() {
    let model = triangle();
    let check = |change: &dyn Fn(&mut Settings)| {
        let mut s = Settings::default();
        change(&mut s);
        model.validate(&s).err().map_or("ok", |issue| issue.id)
    };
    assert_eq!(check(&|_| {}), "ok");
    assert_eq!(check(&|s| s.pose.posture = -100.0), "ok");
    assert_eq!(check(&|s| s.pose.activity = 0.0), "ok");
    assert_eq!(check(&|s| s.pose.activity = 200.0), "ok");
    for change in [
        (|s: &mut Settings| s.pose.posture = 100.5) as fn(&mut Settings),
        |s| s.pose.guard = -101.0,
        |s| s.pose.arm_space = f32::NAN,
        |s| s.pose.stance = 150.0,
        |s| s.pose.activity = -0.5,
        |s| s.pose.activity = 200.5,
        |s| s.pose.activity = f32::INFINITY,
    ] {
        assert_eq!(check(&change), issue::POSE_TWEAKS);
    }
    // Lighting is checked before the pose, and the pose before shades.
    assert_eq!(
        check(&|s| {
            s.shadow_strength = 2.0;
            s.pose.stance = 500.0;
        }),
        issue::LIGHTING_SETTINGS
    );
    assert_eq!(
        check(&|s| {
            s.pose.stance = 500.0;
            s.shades = 1;
        }),
        issue::POSE_TWEAKS
    );
}

#[test]
fn model_scene_text_follows_the_aseprite2_form() {
    let text = encode_settings(&Settings::default()).unwrap();
    assert!(
        text.starts_with(r#"{"activity": 100, "ambient": 0.35, "armSpace": 0, "basePivot": false, "clip": -1, "end": 1000, "exportFrames": 0, "fitSequenceOnBake": true, "fps": 12, "framing": 1, "groundShadow": true, "guard": 0, "heading": 0, "height": 64, "holdPositionX": false"#),
        "{text}"
    );
    assert!(text.ends_with(r#""stance": 0, "start": 0, "target": [0, 0, 0], "turntable": false, "version": 1, "width": 64, "yaw": 45}"#), "{text}");
    assert!(text.contains(r#""lights": [{"azimuth": 35, "color": [1, 1, 1], "elevation": 50, "enabled": true, "intensity": 0.8, "point": false, "position": [1, 1, 1], "range": 3}]"#));
    assert!(text.contains(r#""position": [], "posture": 0, "rotation": [], "scale": [], "shades": 3, "shadesEnabled": false, "shadowStrength": 1, "speed": 1"#));
    let s = Settings {
        heading: 0.1,
        target: [-0.0, 1e15, 1e-3],
        ..Settings::default()
    };
    let text = encode_settings(&s).unwrap();
    assert!(text.contains(r#""heading": 0.1,"#));
    assert!(text.contains(r#""target": [-0, 1000000000000000, 0.001]"#));
}
