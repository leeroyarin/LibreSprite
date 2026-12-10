// SPDX-License-Identifier: GPL-2.0-only

//! Moving Pixels over a Timeline range (C09). Expected values are worked
//! from the MC9 behaviour in docs/migration/import-own.md and the decisions
//! in the C09 task record. Where a transform is hard to work by hand, each
//! range cel is compared with the same commands on that cel alone.

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Selection, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::commands::clipboard::{ClipboardContent, MemoryClipboard};
use pixelee_editor::commands::transform::{Flip, Turn};

const LOCKED: &str = "All selected layers are locked";

fn layer(sprite: &mut Sprite, name: &str, level: u16) -> LayerId {
    sprite.add_layer(Layer::image(name), level).unwrap()
}

fn flag(sprite: &mut Sprite, layer: LayerId, flag: LayerFlag, value: bool) {
    sprite
        .edit_layer(layer, |info| info.set_flag(flag, value))
        .unwrap();
}

/// A 4×4 cel at the origin whose pixels differ by `seed` and position, so
/// moves, turns and flips show.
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

fn select(sprite: &mut Sprite, rect: Rect) {
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect),
        visible: true,
    });
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// A (frames 0 and 2, frame 1 linked to 0), Lock (not editable), Hid
/// (hidden), Ref (reference) and G { C } (frames 0 and 1), with a 2×2
/// selection shown at (1, 1).
struct Fixture {
    sprite: Sprite,
    a: LayerId,
    lock: LayerId,
    hid: LayerId,
    r: LayerId,
    g: LayerId,
    c: LayerId,
}

fn fixture() -> Fixture {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    for _ in 0..3 {
        sprite.append_frame(100).unwrap();
    }
    let a = layer(&mut sprite, "A", 0);
    let lock = layer(&mut sprite, "Lock", 0);
    flag(&mut sprite, lock, LayerFlag::Editable, false);
    let hid = layer(&mut sprite, "Hid", 0);
    flag(&mut sprite, hid, LayerFlag::Visible, false);
    let r = layer(&mut sprite, "Ref", 0);
    flag(&mut sprite, r, LayerFlag::Reference, true);
    let g = sprite.add_layer(Layer::group("G"), 0).unwrap();
    let c = layer(&mut sprite, "C", 1);
    put(&mut sprite, a, 0, 10);
    let mut link = sprite.cel(0, a).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, a, link).unwrap();
    put(&mut sprite, a, 2, 20);
    for (seed, id) in [(30, lock), (40, hid), (50, r)] {
        for frame in 0..3 {
            put(&mut sprite, id, frame, seed);
        }
    }
    put(&mut sprite, c, 0, 60);
    put(&mut sprite, c, 1, 70);
    select(&mut sprite, rect(1, 1, 2, 2));
    Fixture {
        sprite,
        a,
        lock,
        hid,
        r,
        g,
        c,
    }
}

fn open(sprite: &Sprite, frame: u16, active: LayerId, range: Option<CelRange>) -> Document {
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_frame(frame);
    document.set_layer(active);
    document.set_range(range);
    document
}

/// The position and pixels of a cel.
fn cel(sprite: &Sprite, frame: u16, layer: LayerId) -> Option<(i16, i16, Image)> {
    let cel = sprite.cel(frame, layer)?;
    Some((cel.x, cel.y, sprite.image(frame, layer)?.clone()))
}

/// The first pixel of the floating pixels' copy, which comes from the
/// primary cel.
fn primary_seed(document: &Document) -> u8 {
    let mut clipboard = MemoryClipboard::default();
    assert!(document.copy_to(&mut clipboard).unwrap());
    let Some(ClipboardContent::Image(copied)) =
        pixelee_editor::commands::clipboard::Clipboard::get(&mut clipboard)
    else {
        panic!("an image was copied");
    };
    copied.image.pixel(0, 0).unwrap()[0]
}

/// Runs `steps` on the range document and on each target cel alone, and
/// checks every target ends like its single-cel run, every other cel is
/// unchanged, and the range run is one undo step.
fn assert_matches_single(
    sprite: &Sprite,
    active: LayerId,
    range: &CelRange,
    targets: &[(u16, LayerId)],
    steps: impl Fn(&mut Document),
) {
    let mut document = open(sprite, 0, active, Some(range.clone()));
    steps(&mut document);
    document.drop_pixels();
    let result = document.sprite().clone();
    for &(frame, layer) in targets {
        let mut alone = open(sprite, frame, layer, None);
        steps(&mut alone);
        alone.drop_pixels();
        assert_eq!(
            cel(&result, frame, layer),
            cel(alone.sprite(), frame, layer),
            "frame {frame}, layer {layer:?}"
        );
        assert_eq!(result.selection(), alone.sprite().selection());
    }
    for (frame, _) in sprite.frames().iter().enumerate() {
        let frame = frame as u16;
        for info in sprite.layers() {
            let id = info.id();
            let linked_target = targets.iter().any(|&(_, layer)| layer == id)
                && matches!(
                    sprite.cel(frame, id).map(|cel| &cel.data),
                    Some(CelData::Link(_))
                );
            if !targets.contains(&(frame, id)) && !linked_target {
                assert_eq!(
                    cel(&result, frame, id),
                    cel(sprite, frame, id),
                    "untouched frame {frame}, layer {id:?}"
                );
            }
        }
    }
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), sprite);
    assert!(document.undo().is_none(), "the edit was one undo step");
}

#[test]
fn cel_range_moving_pixels_selects_editable_peer_of_protected_layer() {
    let f = fixture();
    let range = || Some(CelRange::of_frames([0, 1]));

    // A locked, hidden, reference or group active layer falls back to the
    // first target on the current frame, C in frame 1, before A in frame 0.
    for active in [f.lock, f.hid, f.r, f.g] {
        let mut document = open(&f.sprite, 1, active, range());
        document.move_selection_content(1, 0, false).unwrap();
        assert!(document.moving_pixels(), "{active:?}");
        assert_eq!(primary_seed(&document), 70);
        document.drop_pixels();
        // Every target moved; the protected layers did not.
        for (frame, layer, seed) in [(0, f.a, 10), (0, f.c, 60), (1, f.c, 70)] {
            let image = document.sprite().image(frame, layer).unwrap();
            assert_eq!(image.pixel(1, 1).unwrap()[3], 0, "{frame} {layer:?}");
            assert_eq!(image.pixel(2, 1).unwrap(), [seed, 50, 50, 255]);
        }
        assert!(
            document
                .sprite()
                .cel(1, f.a)
                .is_some_and(|cel| matches!(cel.data, CelData::Link(0)))
        );
        for id in [f.lock, f.hid, f.r] {
            for frame in 0..3 {
                assert_eq!(document.sprite().cel(frame, id), f.sprite.cel(frame, id));
            }
        }
        assert_eq!(
            document.sprite().selection().mask.bounds(),
            Some(rect(2, 1, 2, 2))
        );
        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &f.sprite);
        assert!(document.undo().is_none());
    }

    // Outside the range's frames the first target is the primary; an
    // eligible active cel in the range is the primary itself.
    let mut document = open(&f.sprite, 2, f.lock, range());
    document.move_selection_content(1, 0, false).unwrap();
    assert_eq!(primary_seed(&document), 10);
    let mut document = open(&f.sprite, 0, f.c, range());
    document.move_selection_content(1, 0, false).unwrap();
    assert_eq!(primary_seed(&document), 60);

    // A selection-tool press inside the selection lifts the same targets.
    let mut document = open(&f.sprite, 1, f.lock, range());
    let mut marquee = pixelee_editor::tools::Marquee::rectangle();
    document.press(&mut marquee, (1, 1), [0; 4]).unwrap();
    document.drag(&mut marquee, (2, 1), [0; 4]).unwrap();
    document.release(&mut marquee, [0; 4]).unwrap();
    assert!(document.moving_pixels());
    assert_eq!(primary_seed(&document), 70);
    document.drop_pixels();
    let image = document.sprite().image(0, f.a).unwrap();
    assert_eq!(image.pixel(2, 1).unwrap(), [10, 50, 50, 255]);
}

#[test]
fn cel_range_moving_pixels_applies_transform_to_selected_targets() {
    let f = fixture();
    // Lock is a protected node and G adds C; C has no cel in frame 2 and A's
    // frame 1 shares frame 0's pixels.
    let range = CelRange::of_layers([f.a, f.lock, f.g]);
    let targets = [(0, f.a), (2, f.a), (0, f.c), (1, f.c)];
    let check = |steps: &dyn Fn(&mut Document)| {
        assert_matches_single(&f.sprite, f.lock, &range, &targets, steps);
    };
    check(&|document| {
        document.rotate_selection(Turn::Clockwise).unwrap();
    });
    check(&|document| {
        document.rotate_selection(Turn::Half).unwrap();
        document.flip_selection(Flip::Vertical).unwrap();
        document.move_selection_content(2, 1, false).unwrap();
    });
    check(&|document| {
        document.flip_selection(Flip::Horizontal).unwrap();
    });
    check(&|document| {
        document.move_selection_content(-1, 2, false).unwrap();
    });

    let mut document = open(&f.sprite, 0, f.lock, Some(range.clone()));
    document.rotate_selection(Turn::Clockwise).unwrap();
    document.drop_pixels();
    assert!(
        document.sprite().cel(2, f.c).is_none(),
        "empty slots stay empty"
    );
    assert!(document.sprite().selection().visible);
    let a = document.sprite();
    assert!(std::ptr::eq(
        a.image(0, f.a).unwrap(),
        a.image(1, f.a).unwrap()
    ));

    // MoveMask with wrap shifts every target at once, through the range.
    let mut document = open(&f.sprite, 0, f.lock, Some(range.clone()));
    document.move_selection_content(1, 0, true).unwrap();
    assert!(!document.moving_pixels());
    let mut session = pixelee_editor::Session::new(Project::new(f.sprite.clone()));
    session.shift_range(&range, 1, 0).unwrap();
    assert_eq!(document.sprite(), session.sprite());
    assert_ne!(document.sprite(), &f.sprite);

    // A zero offset returns at once, for every MoveMask target.
    for wrap in [false, true] {
        let mut document = open(&f.sprite, 0, f.lock, Some(range.clone()));
        assert_eq!(document.move_selection_content(0, 0, wrap).unwrap(), None);
        assert!(!document.moving_pixels());
        assert_eq!(document.sprite(), &f.sprite);
        assert!(document.undo().is_none());
    }
}

#[test]
fn cel_range_moving_pixels_takes_auto_opacity_from_each_target_layer() {
    // An indexed background cel lifts opaque: its transparent index covers
    // what it lands on, even with a normal layer active. Moved by 2 it lands
    // outside the cleared area.
    let mut sprite = Sprite::empty(8, 8, Depth::Indexed).unwrap();
    sprite.append_frame(100).unwrap();
    let bg = layer(&mut sprite, "Bg", 0);
    flag(&mut sprite, bg, LayerFlag::Background, true);
    let n = layer(&mut sprite, "N", 0);
    for (id, base) in [(bg, 3u8), (n, 5)] {
        let mut image = Image::blank(4, 4, Depth::Indexed, base).unwrap();
        assert!(image.set_pixel(0, 0, &[sprite.transparent]));
        sprite.set_cel(0, id, Cel::image(image)).unwrap();
    }
    select(&mut sprite, rect(0, 0, 2, 2));
    let range = CelRange::of_frames([0]);
    let targets = [(0, bg), (0, n)];
    assert_matches_single(&sprite, n, &range, &targets, |document| {
        document.move_selection_content(2, 0, false).unwrap();
    });
    let mut document = open(&sprite, 0, n, Some(range.clone()));
    document.move_selection_content(2, 0, false).unwrap();
    document.drop_pixels();
    let pixel = |layer| {
        document
            .sprite()
            .image(0, layer)
            .unwrap()
            .pixel(2, 0)
            .unwrap()[0]
    };
    assert_eq!(pixel(bg), sprite.transparent);
    assert_eq!(pixel(n), 5);

    // An explicit setting applies to every target.
    let mut document = open(&sprite, 0, n, Some(range));
    document.set_pixels_opaque(Some(false)).unwrap();
    document.move_selection_content(2, 0, false).unwrap();
    document.drop_pixels();
    assert_eq!(
        document.sprite().image(0, bg).unwrap().pixel(2, 0).unwrap()[0],
        3
    );
}

#[test]
fn cel_range_moving_pixels_uses_single_cel_when_range_is_hidden() {
    let f = fixture();

    // Without a range only the active cel and its linked frames move; frame 2
    // and the other layers stay.
    for range in [None, Some(CelRange::of_cels([], []))] {
        let mut document = open(&f.sprite, 0, f.a, range);
        assert!(document.range().is_none());
        document.move_selection_content(1, 0, false).unwrap();
        assert_eq!(primary_seed(&document), 10);
        document.drop_pixels();
        let image = document.sprite().image(1, f.a).unwrap();
        assert_eq!(image.pixel(2, 1).unwrap(), [10, 50, 50, 255]);
        assert_eq!(cel(document.sprite(), 2, f.a), cel(&f.sprite, 2, f.a));
        assert_eq!(cel(document.sprite(), 0, f.c), cel(&f.sprite, 0, f.c));
    }
    // A protected active layer keeps the single-cel message.
    let mut document = open(&f.sprite, 0, f.lock, None);
    let error = document.move_selection_content(1, 0, false).unwrap_err();
    assert_eq!(error.to_string(), "The layer is locked");

    // A range frame subset leaves the other frames alone.
    let mut document = open(&f.sprite, 0, f.c, Some(CelRange::of_frames([0])));
    document.move_selection_content(1, 0, false).unwrap();
    document.drop_pixels();
    assert_ne!(cel(document.sprite(), 0, f.c), cel(&f.sprite, 0, f.c));
    assert_eq!(cel(document.sprite(), 1, f.c), cel(&f.sprite, 1, f.c));
    assert_eq!(cel(document.sprite(), 2, f.a), cel(&f.sprite, 2, f.a));

    // A range without a pixel target changes nothing.
    let none = || Some(CelRange::of_layers([f.lock, f.hid, f.r]));
    let mut document = open(&f.sprite, 0, f.a, none());
    let moved = document.move_selection_content(1, 0, false);
    assert_eq!(moved.unwrap_err().to_string(), LOCKED);
    let turned = document.rotate_selection(Turn::Clockwise);
    assert_eq!(turned.unwrap_err().to_string(), LOCKED);
    assert!(document.flip_selection(Flip::Horizontal).is_err());
    assert!(!document.moving_pixels());
    assert_eq!(document.sprite(), &f.sprite);
    assert!(document.undo().is_none());

    // Without a selection Rotate turns whole cels: every target with a range,
    // the active cel without one.
    let mut bare = f.sprite.clone();
    bare.set_selection(Selection::default());
    let mut document = open(&bare, 0, f.a, Some(CelRange::of_frames([0])));
    document.rotate_selection(Turn::Half).unwrap();
    assert!(!document.moving_pixels());
    assert_ne!(cel(document.sprite(), 0, f.c), cel(&bare, 0, f.c));
    assert_ne!(cel(document.sprite(), 0, f.a), cel(&bare, 0, f.a));
    let mut document = open(&bare, 0, f.a, None);
    document.rotate_selection(Turn::Half).unwrap();
    assert_ne!(cel(document.sprite(), 0, f.a), cel(&bare, 0, f.a));
    assert_eq!(cel(document.sprite(), 0, f.c), cel(&bare, 0, f.c));
    // Without a selection MoveMask has nothing to lift.
    let mut document = open(&bare, 0, f.a, Some(CelRange::of_frames([0])));
    assert_eq!(document.move_selection_content(1, 0, false).unwrap(), None);
    assert_eq!(document.sprite(), &bare);
}

#[test]
fn cel_range_shift_without_wrap_routes_through_selection_transform() {
    let f = fixture();
    // Arrow keys move every pixel target, skipping protected layers and empty
    // slots, and the selection moves with them.
    let range = CelRange::of_layers([f.a, f.lock, f.hid, f.g]);
    let targets = [(0, f.a), (2, f.a), (0, f.c), (1, f.c)];
    assert_matches_single(&f.sprite, f.hid, &range, &targets, |document| {
        document.move_selection_content(1, 1, false).unwrap();
        document.move_selection_content(1, 0, false).unwrap();
    });
    let mut document = open(&f.sprite, 0, f.hid, Some(range));
    document.move_selection_content(1, 1, false).unwrap();
    document.move_selection_content(1, 0, false).unwrap();
    assert_eq!(
        document.sprite().selection().mask.bounds(),
        Some(rect(3, 2, 2, 2))
    );
    document.drop_pixels();
    assert!(document.sprite().cel(2, f.c).is_none());
    let image = document.sprite().image(1, f.c).unwrap();
    assert_eq!(image.pixel(3, 2).unwrap(), [70, 50, 50, 255]);
}
