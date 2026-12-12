// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, SmartObject, Sprite, UserData,
    smart_object::TimelineMapping,
};
use pixelee_editor::{
    Document,
    commands::frame::{CelAddress, FrameCommand},
};

fn document(mode: TimelineMapping) -> (Document, LayerId) {
    let mut source = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let source_layer = source.layer_id_at(0).unwrap();
    for (frame, value) in [(0, 40), (1, 41), (2, 42)] {
        if frame != 0 {
            source.append_frame(100).unwrap();
        }
        let image = Image::from_bytes(1, 1, Depth::Rgba, vec![value, 0, 0, 255]).unwrap();
        source
            .set_cel(frame, source_layer, Cel::image(image))
            .unwrap();
    }
    let mut sprite = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    for _ in 1..6 {
        sprite.append_frame(100).unwrap();
    }
    let mut object = SmartObject::new("source.ase");
    object.set_mapping(mode);
    let layer = sprite
        .add_layer(Layer::smart_object("Object", object), 0)
        .unwrap();
    sprite.sync_smart_object_timeline(layer, &source).unwrap();
    for frame in 0..6 {
        sprite
            .set_cel_user_data(
                frame,
                layer,
                UserData {
                    text: Some(frame.to_string()),
                    color: None,
                },
            )
            .unwrap();
    }
    (Document::new(Project::new(sprite)), layer)
}

fn assert_frame_layout(document: &Document, layer: LayerId, mode: TimelineMapping) {
    for frame in 0..document.sprite().frames().len() as u16 {
        let mapped = mode.source_frame(i32::from(frame), 3).unwrap();
        let sprite = document.sprite();
        assert_eq!(
            sprite.image(frame, layer).unwrap().pixel(0, 0).unwrap()[0],
            40 + mapped as u8
        );
        let cel = sprite.cel(frame, layer).unwrap();
        if mapped == frame {
            assert!(matches!(cel.data, CelData::Pixels(_)));
        } else {
            assert_eq!(cel.data, CelData::Link(mapped));
        }
    }
}

#[test]
fn smart_object_remove_frame_resyncs_and_preserves_undo_ownership() {
    for mode in [
        TimelineMapping::Loop,
        TimelineMapping::Hold,
        TimelineMapping::Fixed,
    ] {
        for removed in [0, 2, 5] {
            let (mut document, layer) = document(mode);
            let original = document.sprite().clone();
            document
                .edit_frame(FrameCommand::Remove(removed..=removed))
                .unwrap()
                .unwrap();
            assert_frame_layout(&document, layer, mode);
            let remaining: Vec<_> = (0..6)
                .filter(|&frame| frame != removed)
                .map(|frame| frame.to_string())
                .collect();
            for (frame, text) in remaining.iter().enumerate() {
                assert_eq!(
                    document
                        .sprite()
                        .cel(frame as u16, layer)
                        .unwrap()
                        .user_data
                        .text
                        .as_ref(),
                    Some(text)
                );
            }
            let removed_state = document.sprite().clone();
            document.undo().unwrap();
            assert_eq!(document.sprite(), &original);
            document.redo().unwrap();
            assert_eq!(document.sprite(), &removed_state);
        }
    }
}

#[test]
fn smart_object_frame_history_survives_seeded_edits() {
    for mode in [
        TimelineMapping::Loop,
        TimelineMapping::Hold,
        TimelineMapping::Fixed,
    ] {
        let (mut document, layer) = document(mode);
        let mut random = 12_567u32;
        for _ in 0..30 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let count = document.sprite().frames().len() as u16;
            let before = document.sprite().clone();
            let at = (random >> 13) as u16 % count;
            let command = if count > 3 && random.is_multiple_of(3) {
                FrameCommand::Remove(at..=at)
            } else {
                FrameCommand::Duplicate {
                    source: count - 1,
                    at,
                }
            };
            document.edit_frame(command).unwrap().unwrap();
            assert_frame_layout(&document, layer, mode);
            let after = document.sprite().clone();
            document.undo().unwrap();
            assert_eq!(document.sprite(), &before);
            document.redo().unwrap();
            assert_eq!(document.sprite(), &after);
        }
    }
}

#[test]
fn smart_object_clear_cel_hole_survives_frame_edits_and_undo() {
    let (mut document, layer) = document(TimelineMapping::Loop);
    let populated = |document: &Document| -> Vec<u16> {
        let sprite = document.sprite();
        (0..sprite.frames().len() as u16)
            .filter(|&frame| sprite.cel(frame, layer).is_some())
            .collect()
    };
    let original = document.sprite().clone();
    document
        .edit_frame(FrameCommand::ClearCel {
            at: CelAddress { frame: 1, layer },
            background_fill: None,
        })
        .unwrap()
        .unwrap();
    assert_eq!(populated(&document), [0, 2, 3, 4, 5]);
    // Frame 4 linked to the cleared frame and keeps its pixels.
    assert!(matches!(
        document.sprite().cel(4, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    let cleared = document.sprite().clone();

    // A new frame shows its mapped source frame; the hole moves with its frame.
    document
        .edit_frame(FrameCommand::Insert {
            at: 0,
            duration: 100,
        })
        .unwrap()
        .unwrap();
    assert_eq!(populated(&document), [0, 1, 3, 4, 5, 6]);
    let pixel = |document: &Document, frame| {
        document
            .sprite()
            .image(frame, layer)
            .unwrap()
            .pixel(0, 0)
            .unwrap()[0]
    };
    for (frame, expected) in [(0, 40), (1, 41), (3, 40), (4, 41), (5, 42), (6, 40)] {
        assert_eq!(pixel(&document, frame), expected);
    }
    document
        .edit_frame(FrameCommand::Remove(0..=0))
        .unwrap()
        .unwrap();
    assert_eq!(populated(&document), [0, 2, 3, 4, 5]);

    document.undo().unwrap();
    document.undo().unwrap();
    assert_eq!(document.sprite(), &cleared);
    document.undo().unwrap();
    assert_eq!(document.sprite(), &original);
    document.redo().unwrap();
    assert_eq!(document.sprite(), &cleared);
}
