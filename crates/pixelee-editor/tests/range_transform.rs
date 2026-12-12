// SPDX-License-Identifier: GPL-2.0-only

//! Transforms over a Timeline range (P26). Aseprite's docs say a transform
//! applies to every cel selected in the timeline, or only to the active cel
//! without a range. Each range cel is compared with the same commands run
//! on that cel alone, and every other cel must stay as it was.

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Selection, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::commands::transform::{Anchor, Flip, Handle, Turn};

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// A 4×4 cel whose pixels differ by `seed` and position.
fn put(sprite: &mut Sprite, layer: LayerId, frame: u16, seed: u8) {
    let mut image = Image::blank(4, 4, Depth::Rgba, 0).unwrap();
    for y in 0..4u16 {
        for x in 0..4u16 {
            let pixel = [seed, 40 * x as u8 + 10, 40 * y as u8 + 10, 255];
            assert!(image.set_pixel(x, y, &pixel));
        }
    }
    sprite.set_cel(frame, layer, Cel::image(image)).unwrap();
}

/// Layers A and B, and a locked layer L, each with a cel in frames 0 to 2.
struct Fixture {
    sprite: Sprite,
    a: LayerId,
    b: LayerId,
    locked: LayerId,
}

fn fixture(selection: Option<Rect>) -> Fixture {
    let mut sprite = Sprite::from_image(Image::blank(4, 4, Depth::Rgba, 0).unwrap()).unwrap();
    let a = sprite.layer_id_at(0).unwrap();
    let b = sprite.add_layer(Layer::image("B"), 0).unwrap();
    let locked = sprite.add_layer(Layer::image("L"), 0).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.append_frame(100).unwrap();
    for (index, layer) in [a, b, locked].into_iter().enumerate() {
        for frame in 0..3u16 {
            put(
                &mut sprite,
                layer,
                frame,
                10 * index as u8 + frame as u8 + 1,
            );
        }
    }
    sprite
        .edit_layer(locked, |info| info.set_flag(LayerFlag::Editable, false))
        .unwrap();
    if let Some(area) = selection {
        sprite.set_selection(Selection {
            mask: Mask::from_rect(area),
            visible: true,
        });
    }
    Fixture {
        sprite,
        a,
        b,
        locked,
    }
}

fn open(sprite: &Sprite, layer: LayerId, frame: u16) -> Document {
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_layer(layer);
    document.set_frame(frame);
    document
}

/// A cel's position and pixels.
fn cel(sprite: &Sprite, layer: LayerId, frame: u16) -> Option<(i16, i16, Vec<u8>)> {
    let cel = sprite.cel(frame, layer)?;
    Some((cel.x, cel.y, sprite.image(frame, layer)?.to_bytes()))
}

type Op = fn(&mut Document);

fn ops() -> Vec<(&'static str, Option<Rect>, Op)> {
    vec![
        ("flip the cel", None, |d| {
            d.flip_selection(Flip::Horizontal).unwrap();
        }),
        ("flip the selection", Some(rect(1, 1, 2, 2)), |d| {
            d.flip_selection(Flip::Vertical).unwrap();
        }),
        ("rotate the cel", None, |d| {
            d.rotate_selection(Turn::Half).unwrap();
        }),
        ("rotate the selection", Some(rect(0, 0, 2, 3)), |d| {
            d.rotate_selection(Turn::Clockwise).unwrap();
            d.finish();
        }),
        ("scale the selection", Some(rect(0, 0, 2, 2)), |d| {
            d.catch_pixels((2, 2), Handle::Scale(Anchor::BottomRight))
                .unwrap();
            d.drag_pixels((4, 4)).unwrap();
            d.release_pixels().unwrap();
            d.finish();
        }),
        ("move the selection", Some(rect(1, 0, 2, 2)), |d| {
            d.move_selection_content(1, 1, false).unwrap();
            d.finish();
        }),
        ("shift the selection", Some(rect(0, 0, 3, 3)), |d| {
            d.move_selection_content(1, 0, true).unwrap();
        }),
        ("clear the selection", Some(rect(1, 1, 2, 2)), |d| {
            d.clear().unwrap();
        }),
        ("clear the cels", None, |d| {
            d.clear().unwrap();
        }),
    ]
}

fn ranges(f: &Fixture) -> Vec<(CelRange, Vec<(LayerId, u16)>)> {
    vec![
        (
            CelRange::of_cels([f.a, f.b], [0, 1]),
            vec![(f.a, 0), (f.a, 1), (f.b, 0), (f.b, 1)],
        ),
        (
            CelRange::of_layers([f.b, f.locked]),
            vec![(f.b, 0), (f.b, 1), (f.b, 2)],
        ),
        (CelRange::of_frames([2]), vec![(f.a, 2), (f.b, 2)]),
    ]
}

/// What `op` does to (`layer`, `frame`) run on that cel alone.
fn alone(f: &Fixture, op: Op, layer: LayerId, frame: u16) -> Option<(i16, i16, Vec<u8>)> {
    let mut document = open(&f.sprite, layer, frame);
    op(&mut document);
    cel(document.sprite(), layer, frame)
}

#[test]
fn transform_applies_to_timeline_range() {
    for (name, selection, op) in ops() {
        let f = fixture(selection);
        for (range, targets) in ranges(&f) {
            let mut document = open(&f.sprite, f.a, 0);
            document.set_range(Some(range.clone()));
            op(&mut document);
            for layer in [f.a, f.b, f.locked] {
                for frame in 0..3u16 {
                    let got = cel(document.sprite(), layer, frame);
                    let want = if targets.contains(&(layer, frame)) {
                        alone(&f, op, layer, frame)
                    } else {
                        cel(&f.sprite, layer, frame)
                    };
                    assert_eq!(got, want, "{name}: {range:?} at ({layer:?}, {frame})");
                }
            }
            // The whole range changes in one undo step.
            document.undo().unwrap();
            for layer in [f.a, f.b, f.locked] {
                for frame in 0..3u16 {
                    assert_eq!(
                        cel(document.sprite(), layer, frame),
                        cel(&f.sprite, layer, frame),
                        "{name}: undo at ({layer:?}, {frame})"
                    );
                }
            }
        }
    }
}

#[test]
fn without_a_range_or_with_range_transforms_off_only_the_active_cel_changes() {
    for (name, selection, op) in ops() {
        let f = fixture(selection);
        for off in [false, true] {
            let mut document = open(&f.sprite, f.b, 1);
            if off {
                document.set_range(Some(CelRange::of_cels([f.a, f.b], [0, 1, 2])));
                document.set_range_transforms(false);
                assert!(!document.range_transforms());
            }
            op(&mut document);
            for layer in [f.a, f.b, f.locked] {
                for frame in 0..3u16 {
                    let want = if (layer, frame) == (f.b, 1) {
                        alone(&f, op, layer, frame)
                    } else {
                        cel(&f.sprite, layer, frame)
                    };
                    assert_eq!(
                        cel(document.sprite(), layer, frame),
                        want,
                        "{name} (range off: {off}) at ({layer:?}, {frame})"
                    );
                }
            }
        }
        // The active cel itself changed, so the check above is not empty.
        assert_ne!(alone(&f, op, f.b, 1), cel(&f.sprite, f.b, 1), "{name}");
    }
    let f = fixture(None);
    assert!(open(&f.sprite, f.a, 0).range_transforms(), "on by default");
}

#[test]
fn clear_hides_the_selection_and_reports_locked_layers() {
    let f = fixture(Some(rect(1, 1, 2, 2)));
    let mut document = open(&f.sprite, f.a, 0);
    document.set_range(Some(CelRange::of_layers([f.a, f.locked])));
    let cut = document.clear().unwrap();
    assert!(cut.edit.is_some());
    assert!(cut.locked_layers, "the locked layer had cels in the range");
    assert_eq!(document.mask(), None, "the selection is hidden");
    for frame in 0..3u16 {
        let image = document.sprite().image(frame, f.a).unwrap();
        assert_eq!(image.pixel(1, 1).unwrap()[3], 0, "frame {frame} cleared");
        assert_eq!(image.pixel(0, 0).unwrap()[3], 255, "outside kept");
        assert_eq!(
            cel(document.sprite(), f.locked, frame),
            cel(&f.sprite, f.locked, frame)
        );
    }
    document.undo().unwrap();
    assert_eq!(document.selection(), Some(rect(1, 1, 2, 2)));

    // A hidden locked layer is skipped without a report, as Cut does.
    let mut hidden = f.sprite.clone();
    hidden
        .edit_layer(f.locked, |info| info.set_flag(LayerFlag::Visible, false))
        .unwrap();
    let mut document = open(&hidden, f.a, 0);
    document.set_range(Some(CelRange::of_layers([f.a, f.locked])));
    let cut = document.clear().unwrap();
    assert!(cut.edit.is_some());
    assert!(!cut.locked_layers);

    // Clear drops floating pixels: the lifted area stays cleared.
    let mut document = open(&f.sprite, f.a, 0);
    document.set_range(Some(CelRange::of_cels([f.a, f.b], [0])));
    document.move_selection_content(1, 0, false).unwrap();
    assert!(document.moving_pixels());
    let cut = document.clear().unwrap();
    assert!(!document.moving_pixels());
    assert!(!cut.locked_layers);
    for layer in [f.a, f.b] {
        let image = document.sprite().image(0, layer).unwrap();
        assert_eq!(image.pixel(1, 1).unwrap()[3], 0);
        assert_eq!(
            image.pixel(3, 1).unwrap(),
            f.sprite.image(0, layer).unwrap().pixel(3, 1).unwrap()
        );
    }

    // Clear with a group as the active layer and no range does nothing,
    // even to the group's children.
    let mut sprite = f.sprite.clone();
    let group = sprite.add_layer(Layer::group("G"), 0).unwrap();
    let child = sprite.add_layer(Layer::image("C"), 1).unwrap();
    put(&mut sprite, child, 0, 99);
    let mut document = open(&sprite, group, 0);
    let cut = document.clear().unwrap();
    assert_eq!(cut.edit, None);
    for layer in [f.a, f.b, f.locked, child] {
        for frame in 0..3u16 {
            assert_eq!(
                cel(document.sprite(), layer, frame),
                cel(&sprite, layer, frame)
            );
        }
    }
}
