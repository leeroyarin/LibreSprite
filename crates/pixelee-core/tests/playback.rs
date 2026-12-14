// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{Depth, Error, PlaybackMode, Sprite, Tag, TagDirection, TagPlayer, tag_frames};

fn sprite_with_frames(count: usize, tags: Vec<Tag>) -> Sprite {
    let mut sprite = Sprite::blank(2, 2, Depth::Rgba).unwrap();
    for _ in 1..count {
        sprite.append_frame(100).unwrap();
    }
    for tag in tags {
        sprite.add_tag(tag).unwrap();
    }
    sprite
}

#[test]
fn tag_directions_produce_frame_order() {
    let sprite = sprite_with_frames(
        5,
        vec![
            Tag::new("fwd", 1, 3, TagDirection::Forward, 0, [1; 3]).unwrap(),
            Tag::new("rev", 1, 3, TagDirection::Reverse, 0, [2; 3]).unwrap(),
            Tag::new("pp", 1, 3, TagDirection::PingPong, 0, [3; 3]).unwrap(),
            Tag::new("ppr", 1, 3, TagDirection::PingPongReverse, 0, [4; 3]).unwrap(),
        ],
    );

    let export_sub = PlaybackMode::Export { play_subtags: true };
    let export_raw = PlaybackMode::Export {
        play_subtags: false,
    };

    assert_eq!(
        sprite
            .playback_frames(Some(0), export_sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert_eq!(
        sprite
            .playback_frames(Some(1), export_sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
    assert_eq!(
        sprite
            .playback_frames(Some(2), export_sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 2, 1]
    );
    assert_eq!(
        sprite
            .playback_frames(Some(3), export_sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![3, 2, 1, 2, 3]
    );

    // Without play_subtags, export emits the tag's ascending frame range once.
    for idx in 0..4 {
        assert_eq!(
            sprite
                .playback_frames(Some(idx), export_raw)
                .unwrap()
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    // Editor mode loops repeat=0 across all four directions.
    assert_eq!(
        sprite
            .playback_frames(Some(0), PlaybackMode::Editor)
            .unwrap()
            .take(7)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 1, 2, 3, 1]
    );
    assert_eq!(
        sprite
            .playback_frames(Some(1), PlaybackMode::Editor)
            .unwrap()
            .take(7)
            .collect::<Vec<_>>(),
        vec![3, 2, 1, 3, 2, 1, 3]
    );
    assert_eq!(
        sprite
            .playback_frames(Some(2), PlaybackMode::Editor)
            .unwrap()
            .take(9)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 2, 1, 2, 3, 2, 1]
    );
    assert_eq!(
        sprite
            .playback_frames(Some(3), PlaybackMode::Editor)
            .unwrap()
            .take(9)
            .collect::<Vec<_>>(),
        vec![3, 2, 1, 2, 3, 2, 1, 2, 3]
    );
}

#[test]
fn tag_repeat_counts() {
    let export = PlaybackMode::Export { play_subtags: true };

    // Repeat 0 loops in the editor and plays once in export.
    let loop_fwd = Tag::new("loop", 0, 2, TagDirection::Forward, 0, [0; 3]).unwrap();
    assert_eq!(
        tag_frames(&loop_fwd, PlaybackMode::Editor)
            .take(8)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 0, 1, 2, 0, 1]
    );
    assert_eq!(
        tag_frames(&loop_fwd, export).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );

    let loop_rev = Tag::new("loop_rev", 0, 2, TagDirection::Reverse, 0, [0; 3]).unwrap();
    assert_eq!(
        tag_frames(&loop_rev, PlaybackMode::Editor)
            .take(8)
            .collect::<Vec<_>>(),
        vec![2, 1, 0, 2, 1, 0, 2, 1]
    );
    assert_eq!(
        tag_frames(&loop_rev, export).collect::<Vec<_>>(),
        vec![2, 1, 0]
    );

    // Repeat 1 plays once in both modes.
    let once_fwd = Tag::new("once", 0, 2, TagDirection::Forward, 1, [0; 3]).unwrap();
    assert_eq!(
        tag_frames(&once_fwd, PlaybackMode::Editor).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert_eq!(
        tag_frames(&once_fwd, export).collect::<Vec<_>>(),
        vec![0, 1, 2]
    );

    // Repeat N plays N times in both modes.
    let three_rev = Tag::new("three", 0, 2, TagDirection::Reverse, 3, [0; 3]).unwrap();
    assert_eq!(
        tag_frames(&three_rev, PlaybackMode::Editor).collect::<Vec<_>>(),
        vec![2, 1, 0, 2, 1, 0, 2, 1, 0]
    );
    assert_eq!(
        tag_frames(&three_rev, export).collect::<Vec<_>>(),
        vec![2, 1, 0, 2, 1, 0, 2, 1, 0]
    );
}

#[test]
fn tag_ping_pong_repeat_counting() {
    let export = PlaybackMode::Export { play_subtags: true };

    // Observed behaviour: each one-way leg counts as 1 repeat; turnaround endpoints
    // are never duplicated; repeat 0 in export plays one full cycle (2 legs).
    for (direction, rep0, rep1, rep2, rep3) in [
        (
            TagDirection::PingPong,
            vec![0, 1, 2, 1, 0],
            vec![0, 1, 2],
            vec![0, 1, 2, 1, 0],
            vec![0, 1, 2, 1, 0, 1, 2],
        ),
        (
            TagDirection::PingPongReverse,
            vec![2, 1, 0, 1, 2],
            vec![2, 1, 0],
            vec![2, 1, 0, 1, 2],
            vec![2, 1, 0, 1, 2, 1, 0],
        ),
    ] {
        let t0 = Tag::new("t0", 0, 2, direction, 0, [0; 3]).unwrap();
        let t1 = Tag::new("t1", 0, 2, direction, 1, [0; 3]).unwrap();
        let t2 = Tag::new("t2", 0, 2, direction, 2, [0; 3]).unwrap();
        let t3 = Tag::new("t3", 0, 2, direction, 3, [0; 3]).unwrap();

        assert_eq!(tag_frames(&t0, export).collect::<Vec<_>>(), rep0);
        assert_eq!(tag_frames(&t1, export).collect::<Vec<_>>(), rep1);
        assert_eq!(tag_frames(&t2, export).collect::<Vec<_>>(), rep2);
        assert_eq!(tag_frames(&t3, export).collect::<Vec<_>>(), rep3);

        assert_eq!(
            tag_frames(&t1, PlaybackMode::Editor).collect::<Vec<_>>(),
            rep1
        );
        assert_eq!(
            tag_frames(&t2, PlaybackMode::Editor).collect::<Vec<_>>(),
            rep2
        );
        assert_eq!(
            tag_frames(&t3, PlaybackMode::Editor).collect::<Vec<_>>(),
            rep3
        );
    }

    // Verify 4-frame ping-pong also avoids repeated turnaround endpoints.
    let pp4 = Tag::new("pp4", 0, 3, TagDirection::PingPong, 3, [0; 3]).unwrap();
    assert_eq!(
        tag_frames(&pp4, export).collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 2, 1, 0, 1, 2, 3]
    );
}

#[test]
fn tag_nested_and_subtag_playback() {
    let sub = PlaybackMode::Export { play_subtags: true };
    let plain = PlaybackMode::Export {
        play_subtags: false,
    };

    // Nested forward and ping-pong inner tags.
    let nested_fwd = sprite_with_frames(
        5,
        vec![
            Tag::new("outer", 0, 4, TagDirection::Forward, 1, [0; 3]).unwrap(),
            Tag::new("inner", 1, 2, TagDirection::Forward, 2, [0; 3]).unwrap(),
        ],
    );
    assert_eq!(
        nested_fwd
            .playback_frames(None, sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 1, 2, 3, 4]
    );
    assert_eq!(
        nested_fwd
            .playback_frames(Some(0), plain)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4]
    );

    let nested_pp_inner = sprite_with_frames(
        5,
        vec![
            Tag::new("outer", 0, 4, TagDirection::Forward, 1, [0; 3]).unwrap(),
            Tag::new("inner", 1, 2, TagDirection::PingPong, 2, [0; 3]).unwrap(),
        ],
    );
    assert_eq!(
        nested_pp_inner
            .playback_frames(Some(0), sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 1, 3, 4]
    );
    assert_eq!(
        nested_pp_inner
            .playback_frames(Some(1), sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![1, 2, 1]
    );

    // Parent ping-pong reverses the inner subtag on its descending leg.
    let nested_outer_pp = sprite_with_frames(
        5,
        vec![
            Tag::new("outer", 0, 4, TagDirection::PingPong, 2, [0; 3]).unwrap(),
            Tag::new("inner", 1, 3, TagDirection::Forward, 2, [0; 3]).unwrap(),
        ],
    );
    assert_eq!(
        nested_outer_pp
            .playback_frames(None, sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 1, 2, 3, 4, 3, 2, 1, 3, 2, 1, 0]
    );

    // Three-level tag nesting.
    let nested_3 = sprite_with_frames(
        6,
        vec![
            Tag::new("o", 0, 5, TagDirection::Forward, 1, [0; 3]).unwrap(),
            Tag::new("m", 1, 4, TagDirection::Forward, 2, [0; 3]).unwrap(),
            Tag::new("i", 2, 3, TagDirection::Forward, 2, [0; 3]).unwrap(),
        ],
    );
    assert_eq!(
        nested_3
            .playback_frames(None, sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 2, 3, 4, 1, 2, 3, 2, 3, 4, 5]
    );

    // Overlapping tags play sequentially at the root sprite level without mixing partial spans.
    let overlap = sprite_with_frames(
        5,
        vec![
            Tag::new("a", 0, 3, TagDirection::Forward, 2, [0; 3]).unwrap(),
            Tag::new("b", 2, 4, TagDirection::Forward, 2, [0; 3]).unwrap(),
        ],
    );
    assert_eq!(
        overlap
            .playback_frames(None, sub)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 0, 1, 2, 3, 2, 3, 4, 2, 3, 4]
    );
    assert_eq!(
        overlap
            .playback_frames(None, plain)
            .unwrap()
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4]
    );
}

#[test]
fn tag_single_frame_every_direction() {
    let export = PlaybackMode::Export { play_subtags: true };
    for direction in [
        TagDirection::Forward,
        TagDirection::Reverse,
        TagDirection::PingPong,
        TagDirection::PingPongReverse,
    ] {
        let r0 = Tag::new("s0", 2, 2, direction, 0, [0; 3]).unwrap();
        let expected_r0 = if direction.is_ping_pong() {
            vec![2, 2]
        } else {
            vec![2]
        };
        assert_eq!(tag_frames(&r0, export).collect::<Vec<_>>(), expected_r0);
        assert_eq!(
            tag_frames(&r0, PlaybackMode::Editor)
                .take(4)
                .collect::<Vec<_>>(),
            vec![2, 2, 2, 2]
        );

        for repeat in [1_u16, 2, 3] {
            let tag = Tag::new("sn", 2, 2, direction, repeat, [0; 3]).unwrap();
            let expected = vec![2; usize::from(repeat)];
            assert_eq!(tag_frames(&tag, export).collect::<Vec<_>>(), expected);
            assert_eq!(
                tag_frames(&tag, PlaybackMode::Editor).collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn playback_rejects_missing_tag_and_tracks_editor_tag_player() {
    let sprite = sprite_with_frames(3, vec![]);
    assert!(matches!(
        sprite.playback_frames(Some(0), PlaybackMode::Editor),
        Err(Error::Invalid(_))
    ));

    // Editor TagPlayer stops cleanly after finite repeats.
    let mut pp = TagPlayer::new(0, 2, TagDirection::PingPong, 2, 0);
    assert_eq!(pp.next_frame(0, 2), Some(1));
    assert_eq!(pp.next_frame(1, 2), Some(2));
    assert_eq!(pp.next_frame(2, 2), Some(1));
    assert_eq!(pp.next_frame(1, 2), Some(0));
    assert_eq!(pp.next_frame(0, 2), None);
    assert!(pp.is_finished());
    assert_eq!(pp.next_frame(0, 2), None);

    // Mid-range PingPongReverse start with repeat=0 loops without underflow.
    let mut ppr = TagPlayer::new(1, 3, TagDirection::PingPongReverse, 0, 2);
    let mut seq = Vec::new();
    let mut cur = 2;
    for _ in 0..5 {
        cur = ppr.next_frame(cur, 4).unwrap();
        seq.push(cur);
    }
    assert_eq!(seq, vec![1, 2, 3, 2, 1]);
}
