// SPDX-License-Identifier: GPL-2.0-only

//! Smart Object targets in a Move drag over a Timeline range (C06).
//! Expected values follow MC6 in docs/migration/import-own.md and the
//! decisions in the C06 task record.

use pixelee_codecs::Project;
use pixelee_core::smart_object::FrameTransform;
use pixelee_core::{
    Cel, CelData, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Rgba, SmartObject, Sprite,
};
use pixelee_editor::tools::MoveTool;
use pixelee_editor::{Document, Point, Region};

const RED: Rgba = [255, 0, 0, 255];

/// A 3x2 source whose pixels all differ.
fn source() -> Sprite {
    let mut source = Sprite::empty(3, 2, Depth::Rgba).unwrap();
    source.append_frame(100).unwrap();
    let layer = source.add_layer(Layer::image("Art"), 0).unwrap();
    let mut image = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
    for y in 0..2u8 {
        for x in 0..3u8 {
            image.set_pixel(
                u16::from(x),
                u16::from(y),
                &[10 + 40 * x, 10 + 90 * y, 7, 255],
            );
        }
    }
    source.set_cel(0, layer, Cel::image(image)).unwrap();
    source
}

fn host(frames: u16) -> Sprite {
    let mut sprite = Sprite::empty(16, 12, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite
}

/// A plain layer with a 1x1 cel at (`x`, 0) in every frame.
fn plain(sprite: &mut Sprite, name: &str, x: i16, level: u16) -> LayerId {
    let layer = sprite.add_layer(Layer::image(name), level).unwrap();
    for frame in 0..sprite.frames().len() as u16 {
        let mut image = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
        image.fill_pixel(&RED);
        let mut cel = Cel::image(image);
        cel.x = x;
        sprite.set_cel(frame, layer, cel).unwrap();
    }
    layer
}

/// A Smart Object at `position` with `overrides`, every frame rendered.
fn smart(
    sprite: &mut Sprite,
    name: &str,
    position: (f64, f64),
    overrides: &[(u16, FrameTransform)],
    level: u16,
) -> LayerId {
    let mut object = SmartObject::new("obj.ase");
    let mut transform = object.transform();
    transform.frame.position = position;
    object.set_transform(transform).unwrap();
    for &(frame, transform) in overrides {
        object.set_frame_override(frame, Some(transform)).unwrap();
    }
    let layer = sprite
        .add_layer(Layer::smart_object(name, object), level)
        .unwrap();
    sprite.sync_smart_object_timeline(layer, &source()).unwrap();
    layer
}

fn at(position: (f64, f64)) -> FrameTransform {
    FrameTransform {
        position,
        ..FrameTransform::default()
    }
}

fn data(document: &Document, layer: LayerId) -> SmartObject {
    document
        .sprite()
        .layer(layer)
        .unwrap()
        .smart_object_data()
        .unwrap()
        .clone()
}

fn open(sprite: &Sprite, active: LayerId, frame: u16, range: CelRange) -> Document {
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_layer(active);
    document.set_frame(frame);
    document.set_range(Some(range));
    document
}

/// The cel of `layer` in `frame`: its position and pixels.
fn cel(sprite: &Sprite, frame: u16, layer: LayerId) -> Option<((i16, i16), Image)> {
    let cel = sprite.cel(frame, layer)?;
    Some(((cel.x, cel.y), sprite.image(frame, layer)?.clone()))
}

/// `before`'s cel moved by (`dx`, `dy`), pixels unchanged.
fn moved(before: &Sprite, frame: u16, layer: LayerId, (dx, dy): (i16, i16)) -> ((i16, i16), Image) {
    let ((x, y), image) = cel(before, frame, layer).unwrap();
    ((x + dx, y + dy), image)
}

fn gesture(document: &mut Document, from: Point, path: &[Point]) {
    let mut tool = MoveTool::default();
    document.press(&mut tool, from, RED).unwrap();
    for &to in path {
        document.drag(&mut tool, to, RED).unwrap();
    }
    document.release(&mut tool, RED).unwrap();
}

/// Undoes one step back to `before`, checks no earlier step exists, and
/// redoes it.
fn assert_one_step(document: &mut Document, before: &Sprite) {
    let after = document.sprite().clone();
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), before);
    assert!(document.undo().is_none(), "the drag was one undo step");
    assert!(document.redo().is_some());
    assert_eq!(document.sprite(), &after);
}

#[test]
fn cel_range_move_smart_object_uses_per_frame_base_pose() {
    // Four frames: a plain layer, and a Smart Object at (2, 3) with its own
    // pose in frames 1 and 2. Frame 3 shows frame 0's pixels through a link.
    let mut sprite = host(4);
    let p = plain(&mut sprite, "P", 0, 0);
    let turned = FrameTransform {
        angle: 90.0,
        ..at((1.0, 1.0))
    };
    let s = smart(
        &mut sprite,
        "S",
        (2.0, 3.0),
        &[(1, at((5.0, 4.0))), (2, turned)],
        0,
    );
    let mut link = sprite.cel(0, s).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(3, s, link).unwrap();

    // Frames 0 to 2 of both layers move by (2, 1); frame 3 is not selected.
    let mut document = open(&sprite, p, 1, CelRange::of_cels([p, s], [0, 1, 2]));
    gesture(&mut document, (4, 4), &[(5, 4), (6, 5)]);
    let after = document.sprite().clone();
    let object = data(&document, s);
    assert_eq!(object.transform().frame.position, (2.0, 3.0));
    assert_eq!(object.frame_override(0), Some(at((4.0, 4.0))));
    assert_eq!(object.frame_override(1), Some(at((7.0, 5.0))));
    assert_eq!(
        object.frame_override(2),
        Some(FrameTransform {
            position: (3.0, 2.0),
            ..turned
        })
    );
    assert_eq!(object.frame_override(3), None);
    for frame in 0..3 {
        for layer in [p, s] {
            assert_eq!(
                cel(&after, frame, layer),
                Some(moved(&sprite, frame, layer, (2, 1))),
                "{layer:?} in frame {frame}"
            );
        }
    }
    // The linked frame and the plain layer's frame 3 stay.
    for layer in [p, s] {
        assert_eq!(cel(&after, 3, layer), cel(&sprite, 3, layer));
    }
    assert_one_step(&mut document, &sprite);

    // Linked frames each get their own override when both are selected.
    let mut document = open(&sprite, s, 0, CelRange::of_cels([s], [0, 3]));
    gesture(&mut document, (4, 4), &[(4, 6)]);
    let object = data(&document, s);
    for frame in [0, 3] {
        assert_eq!(object.frame_override(frame), Some(at((2.0, 5.0))));
        assert_eq!(
            cel(document.sprite(), frame, s),
            Some(moved(&sprite, frame, s, (0, 2)))
        );
    }
    assert_eq!(object.frame_override(1), Some(at((5.0, 4.0))));
}

#[test]
fn cel_range_move_smart_object_all_frames_shifts_layer_and_overrides() {
    let mut sprite = host(3);
    let s = smart(&mut sprite, "S", (2.0, 3.0), &[(1, at((5.0, 4.0)))], 0);

    // A layer range spans every frame: the layer transform and every
    // override move, and no new override appears.
    let mut document = open(&sprite, s, 0, CelRange::of_layers([s]));
    gesture(&mut document, (3, 3), &[(5, 4)]);
    let object = data(&document, s);
    assert_eq!(object.transform().frame.position, (4.0, 4.0));
    assert_eq!(object.frame_overrides().len(), 1);
    assert_eq!(object.frame_override(1), Some(at((7.0, 5.0))));
    for frame in 0..3 {
        assert_eq!(
            cel(document.sprite(), frame, s),
            Some(moved(&sprite, frame, s, (2, 1)))
        );
    }
    let all = document.sprite().clone();
    assert_one_step(&mut document, &sprite);

    // A second move after undo and redo keeps the frames' positions
    // related.
    gesture(&mut document, (3, 3), &[(2, 5)]);
    let object = data(&document, s);
    assert_eq!(object.transform().frame.position, (3.0, 6.0));
    assert_eq!(object.frame_override(1), Some(at((6.0, 7.0))));
    assert_eq!(
        cel(document.sprite(), 1, s),
        Some(moved(&all, 1, s, (-1, 2)))
    );
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &all);

    // A frame range over every frame counts too.
    let mut document = open(&sprite, s, 0, CelRange::of_frames([0, 1, 2]));
    gesture(&mut document, (3, 3), &[(5, 4)]);
    assert_eq!(document.sprite(), &all);

    // A proper subset changes only overrides.
    let mut document = open(&sprite, s, 0, CelRange::of_frames([0, 1]));
    gesture(&mut document, (3, 3), &[(5, 4)]);
    let object = data(&document, s);
    assert_eq!(object.transform().frame.position, (2.0, 3.0));
    assert_eq!(object.frame_override(0), Some(at((4.0, 4.0))));
    assert_eq!(object.frame_override(1), Some(at((7.0, 5.0))));
    assert_eq!(object.frame_override(2), None);
    assert_eq!(cel(document.sprite(), 2, s), cel(&sprite, 2, s));
    assert_one_step(&mut document, &sprite);

    // On a single frame, the cel range covers every frame.
    let mut single = host(1);
    let s = smart(&mut single, "S", (2.0, 3.0), &[], 0);
    let mut document = open(&single, s, 0, CelRange::of_cels([s], [0]));
    gesture(&mut document, (3, 3), &[(4, 3)]);
    let object = data(&document, s);
    assert_eq!(object.transform().frame.position, (3.0, 3.0));
    assert!(object.frame_overrides().is_empty());
}

#[test]
fn cel_range_move_smart_object_missing_source_can_translate() {
    // No source is ever loaded: the baked pixels move, and the link and the
    // fraction of the position stay.
    let mut sprite = host(3);
    let s = smart(&mut sprite, "S", (2.5, 3.25), &[], 0);
    let mut document = open(&sprite, s, 1, CelRange::of_cels([s], [1, 2]));
    let mut tool = MoveTool::default();
    document.press(&mut tool, (3, 3), RED).unwrap();
    document.drag(&mut tool, (4, 5), RED).unwrap();

    // During the drag the cels already show the move.
    for frame in [1, 2] {
        assert_eq!(
            cel(document.sprite(), frame, s),
            Some(moved(&sprite, frame, s, (1, 2)))
        );
    }
    document.release(&mut tool, RED).unwrap();
    let object = data(&document, s);
    assert_eq!(object.filepath(), "obj.ase");
    assert_eq!(object.transform().frame.position, (2.5, 3.25));
    for frame in [1, 2] {
        assert_eq!(object.frame_override(frame), Some(at((3.5, 5.25))));
        assert_eq!(
            cel(document.sprite(), frame, s),
            Some(moved(&sprite, frame, s, (1, 2)))
        );
    }
    assert_eq!(object.frame_override(0), None);
    assert_eq!(cel(document.sprite(), 0, s), cel(&sprite, 0, s));
    assert_one_step(&mut document, &sprite);
}

#[test]
fn cel_range_move_smart_object_preview_cancel_and_zero_delta_restore() {
    let mut sprite = host(3);
    let s = smart(&mut sprite, "S", (2.0, 3.0), &[], 0);
    let range = CelRange::of_cels([s], [0, 1]);

    // A click records nothing and adds no override.
    let mut document = open(&sprite, s, 0, range.clone());
    let revision = document.session().revision();
    gesture(&mut document, (3, 3), &[]);
    assert_eq!(document.sprite(), &sprite);
    assert_eq!(document.session().revision(), revision);
    assert!(document.undo().is_none());

    // A drag back to its start repaints the frames it moved through and
    // records nothing.
    let mut tool = MoveTool::default();
    document.press(&mut tool, (3, 3), RED).unwrap();
    let away = document.drag(&mut tool, (6, 3), RED).unwrap();
    // Both moved frames repaint, as one region over the frames.
    let repaints = |edits: &[pixelee_editor::Edit]| {
        edits.len() == 1 && matches!(edits[0].region, Region::AllFrames { .. })
    };
    assert!(document.moving_cels());
    assert_eq!(
        cel(document.sprite(), 0, s),
        Some(moved(&sprite, 0, s, (3, 0)))
    );
    assert!(repaints(&away.edits));
    let back = document.drag(&mut tool, (3, 3), RED).unwrap();
    assert!(repaints(&back.edits));
    assert_eq!(document.sprite(), &sprite);
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sprite(), &sprite);
    assert!(document.undo().is_none());

    // Esc, Undo or Redo during the drag restore everything and record
    // nothing.
    type Way = fn(&mut Document) -> bool;
    let ways: [(&str, Way); 3] = [
        ("esc", |document| document.cancel().is_some()),
        ("undo", |document| document.undo().is_some()),
        ("redo", |document| document.redo().is_some()),
    ];
    for (name, way) in ways {
        let mut document = open(&sprite, s, 0, range.clone());
        let mut tool = MoveTool::default();
        document.press(&mut tool, (3, 3), RED).unwrap();
        document.drag(&mut tool, (5, 6), RED).unwrap();
        assert_ne!(document.sprite(), &sprite, "{name}");
        way(&mut document);
        assert_eq!(document.sprite(), &sprite, "{name}");
        document.drag(&mut tool, (7, 7), RED).unwrap();
        document.release(&mut tool, RED).unwrap();
        assert_eq!(document.sprite(), &sprite, "{name}");
        assert!(data(&document, s).frame_overrides().is_empty(), "{name}");
        assert!(document.undo().is_none(), "{name}");
    }
}

#[test]
fn cel_range_move_smart_object_target_hierarchy_handles_mixed_groups() {
    // Two frames. A locked group holding the active layer N and a Smart
    // Object L; a movable plain layer P; Smart Objects S (frame 1 empty),
    // Hid (hidden) and Lock (locked); and a group G holding Smart Objects C
    // and D.
    let mut sprite = host(2);
    let locked = sprite.add_layer(Layer::group("Locked"), 0).unwrap();
    let n = plain(&mut sprite, "N", 0, 1);
    let l = smart(&mut sprite, "L", (1.0, 1.0), &[], 1);
    let p = plain(&mut sprite, "P", 3, 0);
    let s = smart(&mut sprite, "S", (2.0, 3.0), &[], 0);
    assert!(sprite.clear_timeline_cel((1, s), None).unwrap());
    let hid = smart(&mut sprite, "Hid", (4.0, 4.0), &[], 0);
    let lock = smart(&mut sprite, "Lock", (5.0, 5.0), &[], 0);
    let g = sprite.add_layer(Layer::group("G"), 0).unwrap();
    let c = smart(&mut sprite, "C", (6.0, 6.0), &[], 1);
    let d = smart(&mut sprite, "D", (9.0, 1.0), &[], 1);
    sprite
        .edit_layer(locked, |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();
    sprite
        .edit_layer(hid, |layer| layer.set_visible(false))
        .unwrap();
    sprite
        .edit_layer(lock, |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();

    // Every layer but D selected in frame 1; the selected group G still
    // adds D. The locked active layer does not stop its peers.
    let all = [locked, n, l, p, s, hid, lock, g, c];
    let mut document = open(&sprite, n, 1, CelRange::of_cels(all, [1]));
    gesture(&mut document, (2, 2), &[(3, 4)]);
    let after = document.sprite().clone();
    for layer in [p, c, d] {
        assert_eq!(
            cel(&after, 1, layer),
            Some(moved(&sprite, 1, layer, (1, 2)))
        );
        assert_eq!(cel(&after, 0, layer), cel(&sprite, 0, layer));
    }
    assert_eq!(data(&document, c).frame_override(1), Some(at((7.0, 8.0))));
    // Protected layers, the empty slot and frame 0 stay as they were.
    for layer in [n, l, hid, lock, s] {
        for frame in [0, 1] {
            assert_eq!(cel(&after, frame, layer), cel(&sprite, frame, layer));
        }
        let object = after.layer(layer).unwrap().smart_object_data();
        assert!(object.is_none_or(|object| object.frame_overrides().is_empty()));
    }
    assert_eq!(after.cel(1, s), None);
    assert_one_step(&mut document, &sprite);

    // A range of only Smart Objects moves them, with the first one as the
    // primary cel when the active layer cannot move.
    let mut document = open(&sprite, n, 0, CelRange::of_cels([s, c], [0]));
    gesture(&mut document, (2, 2), &[(4, 2)]);
    for layer in [s, c] {
        assert_eq!(
            cel(document.sprite(), 0, layer),
            Some(moved(&sprite, 0, layer, (2, 0)))
        );
    }

    // A range with nothing movable keeps the tip and changes nothing.
    let mut document = open(&sprite, n, 0, CelRange::of_cels([hid, lock, l], [0]));
    let mut tool = MoveTool::default();
    let error = document.press(&mut tool, (2, 2), RED).unwrap_err();
    assert_eq!(error.to_string(), "Layer 'N' is locked");
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sprite(), &sprite);
}
