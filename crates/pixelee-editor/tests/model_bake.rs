// SPDX-License-Identifier: GPL-2.0-only

use std::collections::BTreeSet;
use std::path::Path;

use pixelee_codecs::{Error, Project};
use pixelee_core::{Cel, CelData, Depth, LayerId, Sprite, TagDirection};
use pixelee_editor::Session;
use pixelee_editor::commands::model_bake::{
    BAKE_SEQUENCE, BakeRequest, BakedFrame, DESTINATION_SIZE, FRAME_LIMIT, MAX_SPRITE_FRAMES,
    MOTION_TAG, OUTLINE_LAYER, RENDER_LAYER, RENDER_POSE, TURNTABLE_TAG, bake, baked_status,
    check_destination, output_name, render_bake, tag_name,
};
use pixelee_editor::commands::model_project::new_asset_id;
use pixelee_model3d::glb::{Image as Rgba, Settings};
use pixelee_model3d::project::{self, Import, ProjectState};

/// A one-triangle GLB with a one-second "Walk" clip that slides it along x.
fn glb() -> Vec<u8> {
    let mut bin = Vec::new();
    let floats = |bin: &mut Vec<u8>, values: &[f32]| {
        for v in values {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    };
    floats(&mut bin, &[-0.5, -0.5, 0.0, 0.5, -0.5, 0.0, 0.0, 0.5, 0.0]);
    for i in [0u32, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    floats(&mut bin, &[0.0, 1.0]);
    floats(&mut bin, &[0.0, 0.0, 0.0, 0.5, 0.0, 0.0]);
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":12}},{{"buffer":0,"byteOffset":48,"byteLength":8}},{{"buffer":0,"byteOffset":56,"byteLength":24}}],"accessors":[{{"bufferView":0,"componentType":5126,"type":"VEC3","count":3}},{{"bufferView":1,"componentType":5125,"type":"SCALAR","count":3}},{{"bufferView":2,"componentType":5126,"type":"SCALAR","count":2,"min":[0],"max":[1]}},{{"bufferView":3,"componentType":5126,"type":"VEC3","count":2}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"nodes":[{{"mesh":0}}],"animations":[{{"name":"Walk","samplers":[{{"input":2,"output":3}}],"channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}]}}]}}"#,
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

/// A session with the GLB imported, and the studio state.
fn studio() -> (Session, ProjectState) {
    let bytes = glb();
    let mut session = Session::new(Project::new(Sprite::blank(64, 64, Depth::Rgba).unwrap()));
    let mut state = ProjectState::default();
    let import = Import::new("robot.glb", &bytes, new_asset_id(&bytes)).unwrap();
    session.import_model(&mut state, import).unwrap();
    assert_eq!(state.model().unwrap().clips()[0].name, "Walk");
    (session, state)
}

fn request<'a>(state: &'a ProjectState, settings: &'a Settings) -> BakeRequest<'a> {
    BakeRequest {
        model: state.model().unwrap(),
        name: state.name(),
        settings,
        sequence: false,
        time: 0.0,
        append: false,
        frame: 0,
    }
}

fn never() -> bool {
    false
}

fn layer(sprite: &Sprite, name: &str) -> Option<LayerId> {
    sprite
        .layers()
        .iter()
        .rev()
        .find(|layer| layer.name() == name)
        .map(|layer| layer.id())
}

fn names(sprite: &Sprite) -> Vec<&str> {
    sprite.layers().iter().map(|layer| layer.name()).collect()
}

fn pixels(sprite: &Sprite, frame: u16, layer: LayerId) -> Vec<u8> {
    match sprite.cel(frame, layer) {
        Some(Cel {
            data: CelData::Pixels(image),
            x: 0,
            y: 0,
            ..
        }) => image.to_bytes(),
        _ => panic!("no image cel on frame {frame}"),
    }
}

fn durations(sprite: &Sprite) -> Vec<u16> {
    sprite
        .frames()
        .iter()
        .map(|frame| frame.duration())
        .collect()
}

/// Settings playing the clip.
fn walking(state: &ProjectState) -> Settings {
    Settings {
        clip: Some(0),
        ..state.settings.clone()
    }
}

fn invalid(result: pixelee_codecs::Result<impl Sized>) -> &'static str {
    match result {
        Err(Error::Invalid(message)) => message,
        Err(other) => panic!("unexpected error {other}"),
        Ok(_) => "ok",
    }
}

#[test]
fn model_bake_validates_and_places_destination_frames() {
    let (mut session, state) = studio();
    let model = state.model().unwrap().clone();
    let settings = walking(&state);

    // A pose in a new sprite: one frame at the studio's time, the project copied.
    let pose = BakeRequest {
        time: 500.0,
        ..request(&state, &settings)
    };
    let before = session.sprite().clone();
    let baked = bake(&mut session, &pose, &never).unwrap().unwrap();
    assert!(
        session.sprite() == &before,
        "the active sprite is untouched"
    );
    assert_eq!((baked.start, baked.frames), (0, 1));
    assert_eq!(baked.status(), "Rendered 1 frame(s).");
    let (name, output) = baked.output.unwrap();
    assert_eq!(name, "robot.aseprite");
    let sprite = output.sprite();
    assert_eq!(
        (sprite.width, sprite.height, sprite.depth),
        (64, 64, Depth::Rgba)
    );
    assert_eq!(names(sprite), [RENDER_LAYER]);
    assert_eq!(durations(sprite), [100]);
    assert!(sprite.tags().is_empty());
    assert_eq!(output.undo_label(), Some(RENDER_POSE));
    let expected = model.render_layers(&settings, 500.0).unwrap().combined;
    let render = layer(sprite, RENDER_LAYER).unwrap();
    assert_eq!(pixels(sprite, 0, render), expected.rgba);
    assert_ne!(
        expected,
        model.render_layers(&settings, 0.0).unwrap().combined,
        "the pose follows the time"
    );
    assert_eq!(
        project::embedded_model(sprite).unwrap(),
        project::embedded_model(session.sprite()).unwrap()
    );
    assert_eq!(
        project::saved_scene(sprite),
        project::saved_scene(session.sprite())
    );

    // A sequence in a new sprite starts at frame 0 with the sample durations.
    let samples = settings.timing.samples(64, 64).unwrap();
    let sequence = BakeRequest {
        sequence: true,
        ..request(&state, &settings)
    };
    let baked = bake(&mut session, &sequence, &never).unwrap().unwrap();
    assert_eq!((baked.start, baked.frames), (0, samples.len()));
    let (_, output) = baked.output.unwrap();
    let expected: Vec<u16> = samples.iter().map(|s| s.duration as u16).collect();
    assert_eq!(durations(output.sprite()), expected);

    // Add to Active Sprite needs RGB at the output size.
    let mut wrong = [
        Sprite::blank(32, 64, Depth::Rgba).unwrap(),
        Sprite::blank(64, 32, Depth::Rgba).unwrap(),
        Sprite::blank(64, 64, Depth::Grayscale).unwrap(),
        Sprite::blank(64, 64, Depth::Indexed).unwrap(),
    ];
    for sprite in &mut wrong {
        let mut active = Session::new(Project::new(sprite.clone()));
        let append = BakeRequest {
            append: true,
            ..request(&state, &settings)
        };
        assert_eq!(
            invalid(bake(&mut active, &append, &never)),
            DESTINATION_SIZE
        );
        assert!(active.sprite() == sprite);
        assert_eq!(active.undo_label(), None);
    }

    // An appended pose draws into the current frame.
    let mut active = Sprite::blank(64, 64, Depth::Rgba).unwrap();
    active.append_frame(50).unwrap();
    active.append_frame(70).unwrap();
    let mut active = Session::new(Project::new(active));
    let append_pose = BakeRequest {
        append: true,
        frame: 1,
        time: 250.0,
        ..request(&state, &settings)
    };
    let baked = bake(&mut active, &append_pose, &never).unwrap().unwrap();
    assert!(baked.output.is_none());
    assert_eq!((baked.start, baked.frames), (1, 1));
    let sprite = active.sprite();
    assert_eq!(durations(sprite), [100, 50, 70]);
    assert_eq!(names(sprite), ["Layer 1", RENDER_LAYER]);
    let render = layer(sprite, RENDER_LAYER).unwrap();
    assert!(sprite.cel(0, render).is_none() && sprite.cel(2, render).is_none());
    assert_eq!(
        pixels(sprite, 1, render),
        model.render_layers(&settings, 250.0).unwrap().combined.rgba
    );
    assert!(sprite.tags().is_empty());
    assert!(
        !project::has_embedded_model(sprite),
        "appending copies no project"
    );

    // An appended sequence starts after the last frame.
    let append_sequence = BakeRequest {
        append: true,
        sequence: true,
        frame: 1,
        ..request(&state, &settings)
    };
    let baked = bake(&mut active, &append_sequence, &never)
        .unwrap()
        .unwrap();
    assert_eq!((baked.start, baked.frames), (3, samples.len()));
    let sprite = active.sprite();
    assert_eq!(sprite.frames().len(), 3 + samples.len());
    assert_eq!(durations(sprite)[..3], [100, 50, 70]);
    assert_eq!(durations(sprite)[3..], expected[..]);
    let tag = &sprite.tags()[0];
    assert_eq!(
        (tag.name(), tag.from(), tag.to()),
        ("Walk", 3, 2 + samples.len() as u16)
    );

    // The frame limit counts the frames already there.
    let mut long = Sprite::blank(64, 64, Depth::Rgba).unwrap();
    while long.frames().len() < MAX_SPRITE_FRAMES - samples.len() {
        long.append_frame(100).unwrap();
    }
    assert_eq!(
        invalid(check_destination(&long, &settings, samples.len())),
        "ok"
    );
    long.append_frame(100).unwrap();
    assert_eq!(
        invalid(check_destination(&long, &settings, samples.len())),
        FRAME_LIMIT
    );
    let mut active = Session::new(Project::new(long.clone()));
    assert_eq!(
        invalid(bake(&mut active, &append_sequence, &never)),
        FRAME_LIMIT
    );
    assert!(active.sprite() == &long);
    // A pose appends no frame, so it fits even a full sprite.
    while long.frames().len() < MAX_SPRITE_FRAMES {
        long.append_frame(100).unwrap();
    }
    assert_eq!(invalid(check_destination(&long, &settings, 0)), "ok");
    assert_eq!(invalid(check_destination(&long, &settings, 1)), FRAME_LIMIT);
    let mut full = Session::new(Project::new(long));
    assert!(bake(&mut full, &append_pose, &never).unwrap().is_some());

    // A cancelled render stores nothing.
    let mut active = Session::new(Project::new(Sprite::blank(64, 64, Depth::Rgba).unwrap()));
    let before = active.sprite().clone();
    assert!(
        bake(&mut active, &append_sequence, &|| true)
            .unwrap()
            .is_none()
    );
    assert!(bake(&mut session, &sequence, &|| true).unwrap().is_none());
    assert!(active.sprite() == &before);
    // A refused setup fails before anything is stored.
    let mut broken = settings.clone();
    broken.width = 4;
    let refused = BakeRequest {
        append: true,
        sequence: true,
        ..request(&state, &broken)
    };
    let mut active4 = Session::new(Project::new(Sprite::blank(4, 64, Depth::Rgba).unwrap()));
    assert!(matches!(
        bake(&mut active4, &refused, &never),
        Err(Error::Codec(_))
    ));
    assert_eq!(active4.undo_label(), None);

    // Names.
    assert_eq!(output_name("robot.glb"), "robot.aseprite");
    assert_eq!(output_name("dir/robot.v2.glb"), "robot.v2.aseprite");
    assert_eq!(output_name(""), "model.aseprite");
}

#[test]
fn model_bake_produces_tagged_atomic_sequence() {
    let (session, state) = studio();
    let model = state.model().unwrap().clone();
    let samples = state.settings.timing.samples(64, 64).unwrap();

    // The outline on its own layer bakes model and outline images.
    let mut outlined = walking(&state);
    outlined.outline.enabled = true;
    outlined.outline.width = 2;
    outlined.outline.separate_layer = true;
    let frames = render_bake(&model, &outlined, true, 0.0, &never).unwrap();
    assert_eq!(frames.len(), samples.len());
    for (frame, sample) in frames.iter().zip(&samples) {
        let layers = model.render_layers(&outlined, sample.time).unwrap();
        assert_eq!(frame.model, layers.model);
        assert_eq!(frame.outline.as_ref(), Some(&layers.outline));
        assert_eq!(frame.duration, sample.duration);
    }
    let mut active = Session::new(Project::new(Sprite::blank(64, 64, Depth::Rgba).unwrap()));
    let before = active.sprite().clone();
    let tag = tag_name(&model, &outlined);
    active
        .commit_baked_output(&frames, 0, true, &tag)
        .unwrap()
        .unwrap();
    let sprite = active.sprite();
    assert_eq!(names(sprite), ["Layer 1", RENDER_LAYER, OUTLINE_LAYER]);
    let (render, outline) = (
        layer(sprite, RENDER_LAYER).unwrap(),
        layer(sprite, OUTLINE_LAYER).unwrap(),
    );
    for (i, frame) in frames.iter().enumerate() {
        assert_eq!(pixels(sprite, i as u16, render), frame.model.rgba);
        assert_eq!(
            pixels(sprite, i as u16, outline),
            frame.outline.as_ref().unwrap().rgba
        );
    }
    let tag = &sprite.tags()[0];
    assert_eq!(tag.name(), "Walk");
    assert_eq!((tag.from(), tag.to()), (0, samples.len() as u16 - 1));
    assert_eq!(tag.direction(), TagDirection::Forward);
    assert_eq!((tag.repeat(), tag.color()), (0, [0; 3]));
    // One undo step takes the whole bake back.
    assert_eq!(active.undo_label(), Some(BAKE_SEQUENCE));
    let baked = active.sprite().clone();
    active.undo().unwrap();
    assert!(active.sprite() == &before);
    active.redo().unwrap();
    assert!(active.sprite() == &baked);

    // Combined with the model, the outline stays on the render layer.
    let mut combined = outlined.clone();
    combined.outline.separate_layer = false;
    let frames = render_bake(&model, &combined, false, 400.0, &never).unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].outline, None);
    assert_eq!(frames[0].duration, 0);
    assert_eq!(
        frames[0].model,
        model.render_layers(&combined, 400.0).unwrap().combined
    );
    let mut plain = combined.clone();
    plain.outline.enabled = false;
    plain.outline.separate_layer = true;
    assert_eq!(
        render_bake(&model, &plain, false, 0.0, &never).unwrap()[0].outline,
        None
    );

    // Tag names, with suffixes for taken ones.
    let rest = state.settings.clone();
    assert_eq!(tag_name(&model, &rest), MOTION_TAG);
    assert_eq!(
        tag_name(
            &model,
            &Settings {
                turntable: true,
                ..walking(&state)
            }
        ),
        TURNTABLE_TAG
    );
    assert_eq!(
        tag_name(
            &model,
            &Settings {
                clip: Some(5),
                ..rest.clone()
            }
        ),
        MOTION_TAG
    );
    let mut active = Session::new(Project::new(Sprite::blank(64, 64, Depth::Rgba).unwrap()));
    let one = BakedFrame {
        model: Rgba {
            width: 64,
            height: 64,
            rgba: vec![9; 64 * 64 * 4],
        },
        outline: None,
        duration: 0,
    };
    for _ in 0..3 {
        active
            .commit_baked_output(std::slice::from_ref(&one), 0, true, MOTION_TAG)
            .unwrap();
    }
    let tags: Vec<&str> = active.sprite().tags().iter().map(|t| t.name()).collect();
    assert_eq!(tags, [MOTION_TAG, "Model Motion 2", "Model Motion 3"]);
    assert_eq!(
        names(active.sprite()),
        ["Layer 1", RENDER_LAYER, RENDER_LAYER, RENDER_LAYER]
    );
    // Durations are clamped to what a frame holds; a pose keeps them.
    let long = BakedFrame {
        duration: 70_000,
        ..one.clone()
    };
    active
        .commit_baked_output(&[one.clone(), long.clone()], 0, true, "x")
        .unwrap();
    assert_eq!(durations(active.sprite()), [1, 65_535]);
    active.commit_baked_output(&[long], 1, false, "x").unwrap();
    assert_eq!(durations(active.sprite()), [1, 65_535]);
    assert_eq!(active.undo_label(), Some(RENDER_POSE));
    assert!(
        active
            .commit_baked_output(&[], 0, true, "x")
            .unwrap()
            .is_none()
    );
    // A bake past the last frame fails without a change, also inside a gesture.
    let before = active.sprite().clone();
    let edge = (MAX_SPRITE_FRAMES - 1) as u16;
    assert_eq!(
        invalid(active.commit_baked_output(&[one.clone(), one.clone()], edge, true, "x")),
        FRAME_LIMIT
    );
    assert!(active.sprite() == &before);
    active.begin_gesture();
    assert!(
        active
            .commit_baked_output(&[one.clone(), one.clone()], edge, true, "x")
            .is_err()
    );
    active.end_gesture();
    assert!(active.sprite() == &before);
    // A frame that fails after the bake has begun changes nothing either.
    let bad = BakedFrame {
        model: Rgba {
            width: 64,
            height: 64,
            rgba: vec![0; 5],
        },
        ..one.clone()
    };
    active.begin_gesture();
    assert!(
        active
            .commit_baked_output(&[one.clone(), bad], 5, true, "x")
            .is_err()
    );
    active.end_gesture();
    assert!(active.sprite() == &before);

    // Frames show the output timeline, which the range start and speed map to the clip.
    let mut fast = walking(&state);
    fast.timing.start = 200.0;
    fast.timing.speed = 2.0;
    fast.fit_sequence_on_bake = false;
    let times = fast.timing.samples(64, 64).unwrap();
    assert!(times.iter().all(|s| s.clip_time != s.time));
    let frames = render_bake(&model, &fast, true, 0.0, &never).unwrap();
    assert_eq!(frames.len(), times.len());
    for (frame, sample) in frames.iter().zip(&times) {
        assert_eq!(
            frame.model,
            model.render_layers(&fast, sample.time).unwrap().combined
        );
    }

    // Fit on bake refits a copy when the model would leave the frame.
    let mut tight = walking(&state);
    tight.framing = 0.2;
    let mut fitted = tight.clone();
    assert!(model.fit_if_clipped(&mut fitted).unwrap());
    let frames = render_bake(&model, &tight, true, 0.0, &never).unwrap();
    assert_eq!(
        frames[0].model,
        model
            .render_layers(&fitted, samples[0].time)
            .unwrap()
            .combined
    );
    tight.fit_sequence_on_bake = false;
    let frames = render_bake(&model, &tight, true, 0.0, &never).unwrap();
    assert_eq!(
        frames[0].model,
        model
            .render_layers(&tight, samples[0].time)
            .unwrap()
            .combined
    );
    // A pose is never refit.
    tight.fit_sequence_on_bake = true;
    let pose = render_bake(&model, &tight, false, 0.0, &never).unwrap();
    assert_eq!(
        pose[0].model,
        model.render_layers(&tight, 0.0).unwrap().combined
    );
    // The project keeps its own framing.
    let mut sync = state.clone();
    assert!(
        sync.sync(session.sprite(), session.revision() + 1, false)
            .is_ok()
    );
    assert_eq!(sync.settings, state.settings);

    assert_eq!(baked_status(12), "Rendered 12 frame(s).");
}

/// The legacy outcomes and the tests the coverage crosswalk names for them.
fn crosswalk() -> Vec<(String, Vec<String>)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/migration/coverage/import-easymetric.md");
    let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let section = text
        .split("## Model regression crosswalk")
        .nth(1)
        .expect("crosswalk section");
    section
        .lines()
        .filter(|line| {
            line.starts_with("| ") && !line.starts_with("| Legacy") && !line.starts_with("| ---")
        })
        .take_while(|line| !line.is_empty())
        .map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            let tests = cells[3]
                .split('`')
                .skip(1)
                .step_by(2)
                .map(String::from)
                .collect();
            (cells[1].to_string(), tests)
        })
        .collect()
}

fn defined_tests() -> BTreeSet<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut names = BTreeSet::new();
    for dir in ["pixelee-model3d/tests", "pixelee-editor/tests"] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                for rest in text.split("\nfn ").skip(1) {
                    names.insert(rest.split('(').next().unwrap().to_string());
                }
            }
        }
    }
    names
}

#[test]
fn model_regression_suite_tracks_all_19_cases() {
    let rows = crosswalk();
    assert_eq!(rows.len(), 19, "{rows:?}");
    let outcomes: BTreeSet<&str> = rows.iter().map(|(outcome, _)| outcome.as_str()).collect();
    assert_eq!(outcomes.len(), 19, "outcomes are distinct");
    let defined = defined_tests();
    for (outcome, tests) in &rows {
        assert!(!tests.is_empty(), "{outcome} names no test");
        for test in tests {
            assert!(defined.contains(test), "{outcome}: {test} is not defined");
        }
    }
    assert!(defined.contains("model_bake_produces_tagged_atomic_sequence"));
}
