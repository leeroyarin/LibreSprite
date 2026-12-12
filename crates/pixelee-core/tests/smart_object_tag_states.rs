// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::smart_object::TimelineMapping;
use pixelee_core::smart_object::tag_states::{Cue, CueKind, active_cue, parse, validate};
use pixelee_core::{Cel, Depth, Image, Layer, SmartObject, Sprite, Tag, TagDirection};

/// A source with `frames` frames; frame `f` (one-based) has red `10 * f`.
fn tagged(frames: u16, tags: &[(&str, u16, u16, TagDirection, u16)]) -> Sprite {
    let mut source = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let layer = source.layer_id_at(0).unwrap();
    for frame in 0..frames {
        if frame > 0 {
            source.append_frame(100).unwrap();
        }
        let image =
            Image::from_bytes(1, 1, Depth::Rgba, vec![10 * (frame as u8 + 1), 0, 0, 255]).unwrap();
        source.set_cel(frame, layer, Cel::image(image)).unwrap();
    }
    for &(name, from, to, direction, repeat) in tags {
        // Tags are given one-based, like the cues.
        let tag = Tag::new(name, from - 1, to - 1, direction, repeat, [0; 3]).unwrap();
        source.add_tag(tag).unwrap();
    }
    source
}

/// The test_tag_states source: Idle 2–3 and Attack 4–6 of six frames.
fn documented() -> Sprite {
    tagged(
        6,
        &[
            ("Idle", 2, 3, TagDirection::Forward, 0),
            ("Attack", 4, 6, TagDirection::Forward, 0),
        ],
    )
}

/// The one-based source frames shown at host frames 1..=`frames`.
fn played(states: &str, mapping: TimelineMapping, source: &Sprite, frames: u16) -> Vec<u16> {
    let mut object = SmartObject::new("source.ase");
    object.set_animation_states(states);
    object.set_mapping(mapping);
    (0..frames)
        .map(|frame| object.map_frame(frame, source).unwrap() + 1)
        .collect()
}

fn cue(first: u16, kind: CueKind, tag: &str) -> Cue {
    Cue {
        first,
        kind,
        tag: tag.to_owned(),
    }
}

#[test]
fn smart_object_tag_states_accept_legacy_loop_hold_and_empty() {
    assert_eq!(parse("").unwrap(), []);
    assert_eq!(
        parse("1=Idle;3-3L=Run;4-9H=Jump;12=Idle").unwrap(),
        [
            cue(1, CueKind::Legacy, "Idle"),
            cue(3, CueKind::Loop { last: 3 }, "Run"),
            cue(4, CueKind::Hold { last: 9 }, "Jump"),
            cue(12, CueKind::Legacy, "Idle"),
        ]
    );
    for states in [
        "1=Idle",
        "1-1H=Idle;2=Attack",
        "2-5L=Idle;7-11H=Attack",
        "1=Idle;5=Attack;10=Idle",
        "4-4H=Idle",
        "2-5L=Idle;6=Attack",
        "1=Tag with spaces=and equals",
    ] {
        assert!(parse(states).is_ok(), "{states}");
    }
    // The empty string clears the states: the plain mapping returns.
    let source = documented();
    assert_eq!(
        played("", TimelineMapping::Loop, &source, 8),
        [1, 2, 3, 4, 5, 6, 1, 2]
    );
}

#[test]
fn smart_object_tag_states_reject_each_malformed_cue() {
    for states in [
        "3=Idle",
        "1-5L=Idle;4=Attack",
        "1-5L=Idle;5-6H=Attack",
        "1=Idle;1=Attack",
        "2-3L=Idle;2-4H=Attack",
        "5-2L=Idle",
        "2-5X=Idle",
        "2-5=Idle",
        "a=Idle",
        "1-bL=Idle",
        "1-L=Idle",
        "-3L=Idle",
        " 1=Idle",
        "0=Idle",
        "0-3L=Idle",
        "70000=Idle",
        "1=",
        "1=Idle;",
        ";1=Idle",
        "1Idle",
        "1=Idle;;5=Attack",
        "+1=Idle",
    ] {
        assert!(parse(states).is_err(), "{states}");
    }
    // A stored string that fails the check plays as if it had no states.
    let source = documented();
    assert_eq!(
        played("1=Idle;", TimelineMapping::Loop, &source, 4),
        [1, 2, 3, 4]
    );
}

#[test]
fn smart_object_tag_states_validate_source_names_at_edit_time() {
    let source = documented();
    assert!(validate("1=Idle;5-6H=Attack", &source).is_ok());
    let error = validate("1=Idle;5=Gone", &source).unwrap_err();
    assert!(error.to_string().contains("existing source tag"));
    // Reading a stored string checks only its syntax.
    assert!(parse("1=Idle;5=Gone").is_ok());

    let mut object = SmartObject::new("source.ase");
    object.set_animation_states_for("1=Idle", &source).unwrap();
    assert!(object.set_animation_states_for("1=Gone", &source).is_err());
    assert!(object.set_animation_states_for("1=Idle;", &source).is_err());
    assert_eq!(object.animation_states(), "1=Idle");

    // A tag renamed or deleted in the source shows source frame 1.
    let renamed = tagged(6, &[("Idle2", 2, 3, TagDirection::Forward, 0)]);
    assert_eq!(
        played("1=Idle;3-4H=Idle", TimelineMapping::Loop, &renamed, 5),
        [1, 1, 1, 1, 1]
    );
}

#[test]
fn smart_object_tag_state_selection_resumes_legacy_cue() {
    let cues = parse("1=Idle;3-4H=Attack;8-8L=Attack").unwrap();
    let starts: Vec<_> = (0..9)
        .map(|host| active_cue(&cues, host).map(|cue| cue.first))
        .collect();
    assert_eq!(
        starts,
        [
            Some(1),
            Some(1),
            Some(3),
            Some(3),
            Some(1),
            Some(1),
            Some(1),
            Some(8),
            Some(1)
        ]
    );
    let source = documented();
    // Idle resumes with its own phase: step 4 from frame 1 shows Idle's first frame.
    assert_eq!(
        played("1=Idle;3-4H=Attack", TimelineMapping::Loop, &source, 7),
        [2, 3, 4, 5, 2, 3, 2]
    );
    // Gaps with no active cue use the plain Loop mapping.
    assert!(active_cue(&parse("2-3L=Idle").unwrap(), 0).is_none());
    assert_eq!(
        played("2-3L=Idle", TimelineMapping::Loop, &source, 5),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(
        played("2-3L=Idle", TimelineMapping::Fixed, &source, 5),
        [1, 2, 3, 1, 1]
    );
}

#[test]
fn smart_object_tag_state_frames_clamp_and_play_each_direction() {
    let source = tagged(
        6,
        &[
            ("Fwd", 2, 4, TagDirection::Forward, 0),
            ("Rev", 2, 4, TagDirection::Reverse, 0),
            ("Ping", 2, 4, TagDirection::PingPong, 0),
            ("PingRev", 2, 4, TagDirection::PingPongReverse, 0),
            ("One", 5, 5, TagDirection::PingPong, 0),
            ("End", 5, 6, TagDirection::Reverse, 0),
        ],
    );
    for (tag, expected) in [
        ("Fwd", [2, 3, 4, 2, 3, 4, 2, 3]),
        ("Rev", [4, 3, 2, 4, 3, 2, 4, 3]),
        ("Ping", [2, 3, 4, 3, 2, 3, 4, 3]),
        ("PingRev", [4, 3, 2, 3, 4, 3, 2, 3]),
        ("One", [5; 8]),
        ("End", [6, 5, 6, 5, 6, 5, 6, 5]),
    ] {
        let states = format!("1-8L={tag}");
        assert_eq!(
            played(&states, TimelineMapping::Loop, &source, 8),
            expected,
            "{tag}"
        );
    }
}

#[test]
fn smart_object_tag_state_mapping_respects_clamps_and_repeat() {
    let source = tagged(
        6,
        &[
            ("Twice", 2, 3, TagDirection::Forward, 2),
            ("Always", 2, 3, TagDirection::Forward, 0),
            ("PingOnce", 2, 4, TagDirection::PingPong, 1),
        ],
    );
    let play = |states: &str, mapping| played(states, mapping, &source, 7);
    use TimelineMapping::{Fixed, Hold, Loop};
    // Legacy cues follow the layer mapping and the tag's repeat count.
    assert_eq!(play("1=Twice", Loop), [2, 3, 2, 3, 3, 3, 3]);
    assert_eq!(play("1=Always", Loop), [2, 3, 2, 3, 2, 3, 2]);
    assert_eq!(play("1=PingOnce", Loop), [2, 3, 4, 3, 3, 3, 3]);
    assert_eq!(play("1=Twice", Hold), [2, 3, 3, 3, 3, 3, 3]);
    assert_eq!(play("1=Twice", Fixed), [2, 2, 2, 2, 2, 2, 2]);
    // L ranges loop for the whole range whatever the repeat count, as the
    // user decided for open question 19; H ranges stop at the last phase.
    assert_eq!(play("1-7L=Twice", Loop), [2, 3, 2, 3, 2, 3, 2]);
    assert_eq!(play("1-7L=Twice", Fixed), [2, 3, 2, 3, 2, 3, 2]);
    assert_eq!(play("1-7H=Twice", Loop), [2, 3, 3, 3, 3, 3, 3]);
    assert_eq!(play("1-7H=PingOnce", Loop), [2, 3, 4, 3, 3, 3, 3]);
}

#[test]
fn smart_object_tag_state_sequences_follow_frame_indices() {
    let source = documented();
    for (states, expected) in [
        (
            "1=Idle;5=Attack;10=Idle",
            [2, 3, 2, 3, 4, 5, 6, 4, 5, 2, 3, 2],
        ),
        (
            "2-5L=Idle;7-11H=Attack",
            [1, 2, 3, 2, 3, 6, 4, 5, 6, 6, 6, 6],
        ),
    ] {
        // Host frames of uneven durations: timing follows indices.
        let mut host = Sprite::blank(1, 1, Depth::Rgba).unwrap();
        for frame in 1..12u16 {
            host.append_frame(10 + 35 * frame).unwrap();
        }
        let mut object = SmartObject::new("source.ase");
        object.set_animation_states_for(states, &source).unwrap();
        let layer = host
            .add_layer(Layer::smart_object("Object", object), 0)
            .unwrap();
        host.sync_smart_object_timeline(layer, &source).unwrap();
        let shown: Vec<u16> = (0..12)
            .map(|frame| u16::from(host.image(frame, layer).unwrap().pixel(0, 0).unwrap()[0]) / 10)
            .collect();
        assert_eq!(shown, expected, "{states}");
    }
}
