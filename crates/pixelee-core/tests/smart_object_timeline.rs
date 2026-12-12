// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, PaletteEntry, SmartObject, Sprite, UserData,
    smart_object::{FrameTransform, TimelineMapping, Transform},
};

fn pixel(red: u8) -> Image {
    Image::from_bytes(1, 1, Depth::Rgba, vec![red, 0, 0, 255]).unwrap()
}

fn source(count: u16) -> Sprite {
    tinted(count, 40)
}

fn source_three() -> Sprite {
    source(3)
}

fn tinted(count: u16, base: u8) -> Sprite {
    let mut source = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let layer = source.layer_id_at(0).unwrap();
    for frame in 0..count {
        if frame > 0 {
            source.append_frame(100).unwrap();
        }
        source
            .set_cel(frame, layer, Cel::image(pixel(base + frame as u8)))
            .unwrap();
    }
    source
}

fn host(count: u16) -> (Sprite, LayerId) {
    let mut host = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    for _ in 1..count {
        host.append_frame(100).unwrap();
    }
    let layer = host
        .add_layer(
            Layer::smart_object("Object", SmartObject::new("source.ase")),
            0,
        )
        .unwrap();
    (host, layer)
}

fn red(host: &Sprite, layer: LayerId, frame: u16) -> u8 {
    host.image(frame, layer).unwrap().pixel(0, 0).unwrap()[0]
}

fn shifted(x: f64) -> Option<FrameTransform> {
    Some(FrameTransform {
        position: (x, 0.0),
        ..Default::default()
    })
}

fn populated(host: &Sprite, layer: LayerId) -> Vec<u16> {
    (0..host.frames().len() as u16)
        .filter(|&frame| host.cel(frame, layer).is_some())
        .collect()
}

#[test]
fn smart_object_plain_mapping_covers_loop_hold_fixed() {
    for (mapping, expected) in [
        (TimelineMapping::Loop, [1, 2, 0, 1, 2, 0, 1]),
        (TimelineMapping::Hold, [0, 0, 0, 1, 2, 2, 2]),
        (TimelineMapping::Fixed, [0, 0, 0, 0, 0, 0, 0]),
    ] {
        assert_eq!(mapping.source_frame(0, 0), None);
        for (frame, expected) in (-2..=4).zip(expected) {
            assert_eq!(mapping.source_frame(frame, 3), Some(expected));
        }
        assert_eq!(mapping.source_frame(i32::MIN, 1), Some(0));
        assert_eq!(mapping.source_frame(i32::MAX, 1), Some(0));
    }
}

#[test]
fn smart_object_sync_links_only_canonical_frames() {
    let source = source(3);
    for mapping in [
        TimelineMapping::Loop,
        TimelineMapping::Hold,
        TimelineMapping::Fixed,
    ] {
        for count in [2, 3, 7] {
            let (mut host, layer) = host(count);
            host.edit_layer(layer, |layer| {
                layer.smart_object_data_mut().unwrap().set_mapping(mapping)
            })
            .unwrap();
            assert!(host.sync_smart_object_timeline(layer, &source).unwrap());
            assert!(!host.sync_smart_object_timeline(layer, &source).unwrap());
            let canonical = if mapping == TimelineMapping::Fixed {
                1
            } else {
                count.min(3)
            };
            for frame in 0..count {
                let mapped = mapping.source_frame(i32::from(frame), 3).unwrap();
                assert_eq!(red(&host, layer, frame), 40 + mapped as u8);
                assert_eq!(host.image(frame, layer).unwrap().width(), 2);
                assert_eq!(host.image(frame, layer).unwrap().pixel(1, 0).unwrap()[3], 0);
                let cel = host.cel(frame, layer).unwrap();
                if frame < canonical {
                    assert!(matches!(cel.data, CelData::Pixels(_)));
                } else {
                    assert_eq!(cel.data, CelData::Link(mapped));
                }
            }
        }
    }
}

#[test]
fn smart_object_sync_detaches_frames_with_overrides() {
    let (mut host, layer) = host(5);
    let source = source(2);
    host.sync_smart_object_timeline(layer, &source).unwrap();
    let note = UserData {
        text: Some("notes belong to each slot".into()),
        color: None,
    };
    host.set_cel_user_data(2, layer, note.clone()).unwrap();
    host.update_smart_object_timeline(layer, &source, |object| {
        object.set_frame_override(
            2,
            Some(FrameTransform {
                position: (1.75, 0.0),
                ..Default::default()
            }),
        )
    })
    .unwrap();
    assert_eq!(host.cel(2, layer).unwrap().x, 1);
    assert_eq!(host.cel(2, layer).unwrap().user_data, note);
    assert_eq!(host.cel(0, layer).unwrap().x, 0);
    assert_eq!(red(&host, layer, 2), 40);
    // An edit renders only the changed frame; a full sync unlinks every frame.
    assert!(matches!(
        host.cel(2, layer).unwrap().data,
        CelData::Pixels(_)
    ));
    assert_eq!(host.cel(3, layer).unwrap().data, CelData::Link(1));
    assert_eq!(host.cel(4, layer).unwrap().data, CelData::Link(0));
    assert!(host.sync_smart_object_timeline(layer, &source).unwrap());
    for (frame, expected) in [40, 41, 40, 41, 40].into_iter().enumerate() {
        let frame = frame as u16;
        assert!(matches!(
            host.cel(frame, layer).unwrap().data,
            CelData::Pixels(_)
        ));
        assert_eq!(red(&host, layer, frame), expected);
    }
    assert_eq!(host.cel(2, layer).unwrap().x, 1);
    host.update_smart_object_timeline(layer, &source, |object| object.set_frame_override(2, None))
        .unwrap();
    for (frame, link) in [(2, 0), (3, 1), (4, 0)] {
        assert_eq!(host.cel(frame, layer).unwrap().data, CelData::Link(link));
        assert_eq!(host.cel(frame, layer).unwrap().x, 0);
    }
    assert_eq!(host.cel(2, layer).unwrap().user_data, note);
    host.update_smart_object_timeline(layer, &source, |object| {
        object.set_animation_states("1=Idle");
        Ok(())
    })
    .unwrap();
    assert!((0..5).all(|frame| matches!(host.cel(frame, layer).unwrap().data, CelData::Pixels(_))));
}

#[test]
fn smart_object_user_data_updates_only_changed_frames() {
    let (mut host, layer) = host(4);
    let source = source(2);
    host.sync_smart_object_timeline(layer, &source).unwrap();
    host.update_smart_object_timeline(layer, &source, |object| {
        object.set_frame_override(
            1,
            Some(FrameTransform {
                position: (2.0, 0.0),
                ..Default::default()
            }),
        )
    })
    .unwrap();
    let before = host.clone();
    assert!(
        host.update_smart_object_timeline(layer, &source, |object| {
            object.set_frame_override(
                1,
                Some(FrameTransform {
                    position: (3.0, 0.0),
                    ..Default::default()
                }),
            )
        })
        .unwrap()
    );
    assert_eq!(host.cel(1, layer).unwrap().x, 3);
    for frame in [0, 2, 3] {
        assert_eq!(host.cel(frame, layer), before.cel(frame, layer));
    }

    // With an override present, a mapping change or a longer source renders
    // every frame whose source frame changed.
    let mut edited = host.clone();
    edited
        .update_smart_object_timeline(layer, &source, |object| {
            object.set_mapping(TimelineMapping::Fixed);
            Ok(())
        })
        .unwrap();
    assert!((0..4).all(|frame| red(&edited, layer, frame) == 40));
    let mut edited = host.clone();
    edited
        .update_smart_object_timeline(layer, &source_three(), |_| Ok(()))
        .unwrap();
    for (frame, expected) in [40, 41, 42, 40].into_iter().enumerate() {
        assert_eq!(red(&edited, layer, frame as u16), expected);
    }

    let before = host.clone();
    assert!(
        host.update_smart_object_timeline(layer, &source, |object| {
            let mut transform = object.transform();
            transform.frame.position.0 = 40_000.0;
            object.set_transform(transform)
        })
        .is_err()
    );
    assert_eq!(host, before);
    assert!(
        !host
            .sync_smart_object_timeline(layer, &Sprite::empty(2, 1, Depth::Rgba).unwrap())
            .unwrap()
    );
    assert_eq!(host, before);
}

#[test]
fn smart_object_frame_insert_maps_in_all_content_modes() {
    let source = source(2);
    for copy in [None, Some(0), Some(2)] {
        let (mut host, layer) = host(4);
        let raster = host.layer_id_at(0).unwrap();
        for frame in 0..4 {
            host.set_cel(frame, raster, Cel::image(pixel(80 + frame as u8)))
                .unwrap();
        }
        host.sync_smart_object_timeline(layer, &source).unwrap();
        host.insert_frame(1, 300, copy).unwrap();
        assert_eq!(
            host.frame(1).unwrap().duration(),
            if copy.is_some() { 100 } else { 300 }
        );
        assert_eq!(
            host.image(1, raster)
                .map(|image| image.pixel(0, 0).unwrap()[0]),
            copy.map(|frame| 80 + frame as u8)
        );
        for (frame, expected) in [40, 41, 40, 41, 40].into_iter().enumerate() {
            assert_eq!(red(&host, layer, frame as u16), expected);
        }
        assert_eq!(host.cel(3, layer).unwrap().data, CelData::Link(1));
    }
}

#[test]
fn smart_object_frame_insert_leaves_uncached_sources_for_explicit_sync() {
    let source = source(3);
    let (mut host, layer) = host(2);
    host.sync_smart_object_timeline(layer, &source).unwrap();
    host.insert_frame(2, 70, Some(0)).unwrap();
    assert!(host.cel(2, layer).is_none());
    let pending = host.clone();
    // Replacing the properties keeps the frame waiting for its source.
    host.update_smart_object_timeline(layer, &source, |object| {
        *object = SmartObject::new("source.ase");
        Ok(())
    })
    .unwrap();
    assert_eq!(red(&host, layer, 2), 42);
    host = pending;
    assert!(host.sync_smart_object_timeline(layer, &source).unwrap());
    assert_eq!(red(&host, layer, 2), 42);
    assert!(matches!(
        host.cel(2, layer).unwrap().data,
        CelData::Pixels(_)
    ));
}

#[test]
fn smart_object_frame_copy_and_move_obey_layer_kind() {
    let (mut host, layer) = host(3);
    let source = source(2);
    let raster = host.layer_id_at(0).unwrap();
    host.set_cel(0, raster, Cel::image(pixel(22))).unwrap();
    host.sync_smart_object_timeline(layer, &source).unwrap();
    let before = host.clone();
    for (from, to) in [((0, raster), (1, layer)), ((0, layer), (1, raster))] {
        assert!(!host.copy_timeline_cel(from, to, false, None).unwrap());
    }
    assert_eq!(host, before);
    assert!(
        host.copy_timeline_cel((0, raster), (3, layer), false, None)
            .unwrap()
    );
    assert_eq!(host.frames().len(), 4);
    assert!(
        host.copy_timeline_cel((0, raster), (6, layer), false, None)
            .unwrap()
    );
    assert_eq!(host.frames().len(), 7);
    assert_eq!(red(&host, layer, 6), 40);
    assert_eq!(host.cel(6, layer).unwrap().data, CelData::Link(0));
    assert!(
        host.copy_timeline_cel((0, layer), (8, raster), false, None)
            .unwrap()
    );
    assert_eq!(host.frames().len(), 9);
    assert!(host.cel(8, raster).is_none());
    assert!(
        host.move_timeline_cel((1, layer), (2, layer), None)
            .unwrap()
    );
    assert!(host.cel(1, layer).is_none());
    assert_eq!(red(&host, layer, 2), 41);
}

#[test]
fn smart_object_sync_converts_pixels_using_the_host_palette() {
    let mut host = Sprite::blank(2, 1, Depth::Indexed).unwrap();
    host.transparent = 2;
    host.palettes.insert(
        0,
        vec![
            PaletteEntry {
                name: None,
                color: [0, 0, 0, 255],
            },
            PaletteEntry {
                name: None,
                color: [40, 0, 0, 255],
            },
            PaletteEntry {
                name: None,
                color: [0, 0, 0, 0],
            },
        ],
    );
    let layer = host
        .add_layer(
            Layer::smart_object("Object", SmartObject::new("source.ase")),
            0,
        )
        .unwrap();
    host.sync_smart_object_timeline(layer, &source(1)).unwrap();
    assert_eq!(host.image(0, layer).unwrap().to_bytes(), [1, 2]);
}

#[test]
fn smart_object_batch_overrides_preserve_unselected_links() {
    // A one-frame source makes every later frame link to frame 0.
    let source = source(1);
    let mirrored = Some(FrameTransform {
        position: (1.0, 0.0),
        flip_h: true,
        ..Default::default()
    });
    for selected in [[1, 2], [0, 1]] {
        let (mut host, layer) = host(4);
        host.sync_smart_object_timeline(layer, &source).unwrap();
        assert!((1..4).all(|frame| host.cel(frame, layer).unwrap().data == CelData::Link(0)));
        let before = host.clone();
        let apply = |host: &mut Sprite, value| {
            host.update_smart_object_timeline(layer, &source, |object| {
                for frame in selected {
                    object.set_frame_override(frame, value)?;
                }
                Ok(())
            })
            .unwrap()
        };
        assert!(apply(&mut host, mirrored));
        for frame in 0..4 {
            let cel = host.cel(frame, layer).unwrap();
            let image = host.image(frame, layer).unwrap();
            if selected.contains(&frame) {
                assert_eq!(cel.x, 1);
                assert!(matches!(cel.data, CelData::Pixels(_)));
                assert_eq!(image.pixel(0, 0).unwrap()[3], 0);
                assert_eq!(image.pixel(1, 0).unwrap()[0], 40);
            } else if selected.contains(&0) {
                // Frame 0 was rendered again, so its old dependents keep the old pixels and pose.
                assert_eq!(cel.x, 0);
                assert_eq!(
                    cel.data,
                    CelData::Pixels(before.image(0, layer).unwrap().clone())
                );
            } else {
                assert_eq!(cel, before.cel(frame, layer).unwrap());
            }
        }
        let after = host.clone();
        // Replacing the properties with equal values changes nothing.
        let replaced = host
            .update_smart_object_timeline(layer, &source, |object| {
                let mut copy = SmartObject::new(object.filepath());
                copy.set_transform(object.transform())?;
                copy.set_mapping(object.mapping());
                for (&frame, &value) in object.frame_overrides() {
                    copy.set_frame_override(frame, Some(value))?;
                }
                *object = copy;
                Ok(())
            })
            .unwrap();
        assert!(!replaced);
        assert_eq!(host, after);
        assert!(apply(&mut host, None));
        assert_eq!(host, before);
        assert!(apply(&mut host, mirrored));
        assert_eq!(host, after);
    }

    // A move alone keeps the anchor's pixels, so its dependents stay linked.
    let (mut host, layer) = host(3);
    host.sync_smart_object_timeline(layer, &source).unwrap();
    host.update_smart_object_timeline(layer, &source, |object| {
        object.set_frame_override(0, shifted(1.0))
    })
    .unwrap();
    assert_eq!(host.cel(0, layer).unwrap().x, 1);
    for frame in 1..3 {
        assert_eq!(host.cel(frame, layer).unwrap().data, CelData::Link(0));
        assert_eq!(host.cel(frame, layer).unwrap().x, 0);
    }
}

#[test]
fn smart_object_clear_cel_never_resurrects_populated_slots() {
    let source = source(2);
    type Edit = fn(&mut SmartObject) -> pixelee_core::Result<()>;
    let edits: [Edit; 9] = [
        |object| {
            let mut transform = object.transform();
            transform.frame.position = (1.0, 0.0);
            object.set_transform(transform)
        },
        |object| object.set_transform(Transform::default()),
        |object| {
            object.set_mapping(TimelineMapping::Fixed);
            Ok(())
        },
        |object| {
            object.set_mapping(TimelineMapping::Loop);
            Ok(())
        },
        |object| {
            object.set_animation_states("1=Idle");
            Ok(())
        },
        |object| {
            object.set_animation_states("");
            Ok(())
        },
        |object| object.set_frame_override(0, shifted(1.0)),
        |object| object.set_frame_override(0, None),
        |object| {
            *object = SmartObject::new("source.ase");
            Ok(())
        },
    ];
    for cleared in [vec![0], vec![0, 1, 2, 3]] {
        let (mut host, layer) = host(4);
        host.sync_smart_object_timeline(layer, &source).unwrap();
        for &frame in &cleared {
            assert!(host.clear_timeline_cel((frame, layer), None).unwrap());
        }
        let kept: Vec<u16> = (0..4).filter(|frame| !cleared.contains(frame)).collect();
        assert_eq!(populated(&host, layer), kept);
        host.sync_smart_object_timeline(layer, &source).unwrap();
        assert_eq!(populated(&host, layer), kept);
        for edit in edits {
            host.update_smart_object_timeline(layer, &source, edit)
                .unwrap();
            assert_eq!(populated(&host, layer), kept);
        }
        // A reload refreshes the remaining frames only.
        host.sync_smart_object_timeline(layer, &tinted(2, 60))
            .unwrap();
        assert_eq!(populated(&host, layer), kept);
        for &frame in &kept {
            assert_eq!(red(&host, layer, frame), 60 + (frame % 2) as u8);
        }
        assert!(
            host.layer(layer)
                .unwrap()
                .smart_object_data()
                .unwrap()
                .had_cels()
        );
    }

    // Reopening restores the cels and the flag, as a file load would.
    let (mut reopened, layer) = host(3);
    for frame in 1..3 {
        reopened
            .set_cel(frame, layer, Cel::image(pixel(9)))
            .unwrap();
    }
    reopened
        .edit_layer(layer, |layer| {
            layer.smart_object_data_mut().unwrap().set_had_cels(true);
        })
        .unwrap();
    reopened.sync_smart_object_timeline(layer, &source).unwrap();
    assert_eq!(populated(&reopened, layer), [1, 2]);

    // Cels loaded without the flag still count as populated.
    let (mut legacy, layer) = host(3);
    for frame in [0, 2] {
        legacy.set_cel(frame, layer, Cel::image(pixel(9))).unwrap();
    }
    // A frame added before the first sync is filled by it; the hole stays.
    legacy.insert_frame(3, 100, None).unwrap();
    legacy.sync_smart_object_timeline(layer, &source).unwrap();
    assert_eq!(populated(&legacy, layer), [0, 2, 3]);
    assert_eq!(red(&legacy, layer, 3), 41);

    // Clearing every cel of a file without the flag sets it.
    let (mut legacy, layer) = host(2);
    for frame in 0..2 {
        legacy.set_cel(frame, layer, Cel::image(pixel(9))).unwrap();
        legacy.clear_timeline_cel((frame, layer), None).unwrap();
    }
    legacy.sync_smart_object_timeline(layer, &source).unwrap();
    assert!(populated(&legacy, layer).is_empty());

    // An object that never had cels still initializes.
    let (mut fresh, layer) = host(3);
    assert!(fresh.sync_smart_object_timeline(layer, &source).unwrap());
    assert_eq!(populated(&fresh, layer), [0, 1, 2]);
}

#[test]
fn smart_object_overrides_follow_inserted_and_removed_frames() {
    let source = source(2);
    let (mut host, layer) = host(4);
    host.sync_smart_object_timeline(layer, &source).unwrap();
    host.update_smart_object_timeline(layer, &source, |object| {
        object.set_frame_override(2, shifted(1.0))
    })
    .unwrap();
    let overrides = |host: &Sprite| -> Vec<u16> {
        let object = host.layer(layer).unwrap().smart_object_data().unwrap();
        object.frame_overrides().keys().copied().collect()
    };
    host.insert_frame(0, 100, None).unwrap();
    assert_eq!(overrides(&host), [3]);
    assert_eq!(host.cel(3, layer).unwrap().x, 1);
    host.delete_frame_range(0..=1).unwrap();
    assert_eq!(overrides(&host), [1]);
    assert_eq!(host.cel(1, layer).unwrap().x, 1);
}
