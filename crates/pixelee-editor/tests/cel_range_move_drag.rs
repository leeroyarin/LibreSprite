// SPDX-License-Identifier: GPL-2.0-only

//! The Move tool drag over a Timeline range (C04). Expected values are
//! worked from the MC4 behaviour in docs/migration/import-own.md,
//! LibreSprite's `moving_cel_state.cpp` and `standby_state.cpp`, and the
//! decisions in the C04 task record.

use pixelee_codecs::Project;
use pixelee_core::{
    CelData, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Rgba, Selection,
    Sprite, TiledMode,
};
use pixelee_editor::tools::{Brush, MoveTool};
use pixelee_editor::{Document, Modifiers, Point};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn layer(sprite: &mut Sprite, name: &str, level: u16) -> LayerId {
    sprite.add_layer(Layer::image(name), level).unwrap()
}

fn flag(sprite: &mut Sprite, layer: LayerId, flag: LayerFlag, value: bool) {
    sprite
        .edit_layer(layer, |info| info.set_flag(flag, value))
        .unwrap();
}

fn put(sprite: &mut Sprite, layer: LayerId, frame: u16, (x, y): (i16, i16), size: u16) {
    let mut image = Image::blank(size, size, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&RED);
    let mut cel = pixelee_core::Cel::image(image);
    (cel.x, cel.y) = (x, y);
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

/// Bg (background), A (2×2 at (1, 1), linked into frame 1 at the same
/// place), Ref (reference), Hid (hidden), Lock (not editable), Fixed
/// (movement locked), G { C } and B (only in frame 1). A 2×2 selection is
/// shown over A.
struct Fixture {
    sprite: Sprite,
    bg: LayerId,
    a: LayerId,
    r: LayerId,
    hid: LayerId,
    lock: LayerId,
    fixed: LayerId,
    g: LayerId,
    c: LayerId,
    b: LayerId,
}

fn fixture() -> Fixture {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    for _ in 0..2 {
        sprite.append_frame(100).unwrap();
    }
    let bg = layer(&mut sprite, "Bg", 0);
    flag(&mut sprite, bg, LayerFlag::Background, true);
    let a = layer(&mut sprite, "A", 0);
    let r = layer(&mut sprite, "Ref", 0);
    flag(&mut sprite, r, LayerFlag::Reference, true);
    let hid = layer(&mut sprite, "Hid", 0);
    flag(&mut sprite, hid, LayerFlag::Visible, false);
    let lock = layer(&mut sprite, "Lock", 0);
    flag(&mut sprite, lock, LayerFlag::Editable, false);
    let fixed = layer(&mut sprite, "Fixed", 0);
    flag(&mut sprite, fixed, LayerFlag::LockMovement, true);
    let g = sprite.add_layer(Layer::group("G"), 0).unwrap();
    let c = layer(&mut sprite, "C", 1);
    let b = layer(&mut sprite, "B", 0);
    put(&mut sprite, bg, 0, (0, 0), 8);
    put(&mut sprite, a, 0, (1, 1), 2);
    let mut link = sprite.cel(0, a).unwrap().clone();
    link.data = CelData::Link(0);
    sprite.set_cel(1, a, link).unwrap();
    put(&mut sprite, r, 0, (3, 3), 1);
    for id in [hid, lock, fixed] {
        put(&mut sprite, id, 0, (6, 6), 1);
    }
    put(&mut sprite, c, 0, (5, 5), 1);
    put(&mut sprite, b, 1, (6, 1), 1);
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect(1, 1, 2, 2)),
        visible: true,
    });
    Fixture {
        sprite,
        bg,
        a,
        r,
        hid,
        lock,
        fixed,
        g,
        c,
        b,
    }
}

fn open(sprite: &Sprite, active: LayerId, range: Option<CelRange>) -> Document {
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_layer(active);
    document.set_range(range);
    document
}

fn origin(document: &Document, layer: LayerId, frame: u16) -> Option<(i16, i16)> {
    document
        .sprite()
        .cel(frame, layer)
        .map(|cel| (cel.x, cel.y))
}

fn mask(document: &Document) -> Option<Rect> {
    document.sprite().selection().mask.bounds()
}

/// A press at `from` followed by drags through `path`, without a release.
fn drag(document: &mut Document, tool: &mut MoveTool, from: Point, path: &[Point]) {
    document.press(tool, from, RED).unwrap();
    for &at in path {
        document.drag(tool, at, RED).unwrap();
    }
}

/// A whole Move gesture.
fn gesture(document: &mut Document, from: Point, path: &[Point]) {
    let mut tool = MoveTool::default();
    drag(document, &mut tool, from, path);
    document.release(&mut tool, RED).unwrap();
}

/// The press error a Move gesture reports, after checking that the gesture
/// changed nothing and recorded nothing.
fn refused(document: &mut Document) -> String {
    let before = document.sprite().clone();
    let revision = document.session().revision();
    let mut tool = MoveTool::default();
    let error = document.press(&mut tool, (2, 2), RED).unwrap_err();
    assert!(!document.moving_cels());
    document.drag(&mut tool, (5, 5), RED).unwrap();
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sprite(), &before);
    assert_eq!(document.session().revision(), revision);
    assert!(document.undo().is_none());
    error.to_string()
}

/// Undoes one step back to `before` and checks no earlier step exists.
fn assert_one_step(document: &mut Document, before: &Sprite) {
    let after = document.sprite().clone();
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), before);
    assert!(document.undo().is_none(), "the drag was one undo step");
    assert!(document.redo().is_some());
    assert_eq!(document.sprite(), &after);
}

#[test]
fn cel_range_move_drag_uses_available_targets_with_protected_active_layer() {
    let f = fixture();
    let frame = || Some(CelRange::of_frames([0]));

    // With a range the drag moves the eligible cels whatever the active layer
    // is: A once with its linked frame, the reference cel and C inside G.
    for active in [f.bg, f.hid, f.lock, f.fixed, f.g, f.a] {
        let mut document = open(&f.sprite, active, frame());
        gesture(&mut document, (2, 2), &[(3, 2), (4, 3)]);
        assert_eq!(origin(&document, f.a, 0), Some((3, 2)), "{active:?}");
        assert_eq!(origin(&document, f.a, 1), Some((3, 2)));
        assert_eq!(origin(&document, f.r, 0), Some((5, 4)));
        assert_eq!(origin(&document, f.c, 0), Some((7, 6)));
        for protected in [f.bg, f.hid, f.lock, f.fixed] {
            assert_eq!(
                document.sprite().cel(0, protected),
                f.sprite.cel(0, protected)
            );
        }
        assert_eq!(origin(&document, f.b, 1), Some((6, 1)));
        assert_eq!(mask(&document), Some(rect(3, 2, 2, 2)));
        assert_one_step(&mut document, &f.sprite);
    }

    // A selected group moves all its children, even with the group active.
    let mut document = open(&f.sprite, f.g, Some(CelRange::of_layers([f.g])));
    gesture(&mut document, (2, 2), &[(3, 3)]);
    assert_eq!(origin(&document, f.c, 0), Some((6, 6)));
    assert_eq!(origin(&document, f.a, 0), Some((1, 1)));

    // The active cel moves only when it is in the range.
    let mut document = open(&f.sprite, f.a, Some(CelRange::of_layers([f.c])));
    gesture(&mut document, (2, 2), &[(3, 3)]);
    assert_eq!(origin(&document, f.c, 0), Some((6, 6)));
    assert_eq!(origin(&document, f.a, 0), Some((1, 1)));

    // Without a range the single-cel checks run first.
    let mut document = open(&f.sprite, f.bg, None);
    assert_eq!(
        refused(&mut document),
        "The background layer cannot be moved"
    );
    let mut document = open(&f.sprite, f.hid, None);
    assert_eq!(refused(&mut document), "The layer is hidden");
    let mut document = open(&f.sprite, f.fixed, None);
    assert_eq!(refused(&mut document), "The layer is locked");
    // An empty range counts as none.
    let mut document = open(&f.sprite, f.a, Some(CelRange::of_cels([], [])));
    assert!(document.range().is_none());
    gesture(&mut document, (2, 2), &[(4, 3)]);
    assert_eq!(origin(&document, f.a, 0), Some((3, 2)));
    assert_eq!(origin(&document, f.a, 1), Some((3, 2)));
    assert_eq!(origin(&document, f.r, 0), Some((3, 3)));
    assert_eq!(origin(&document, f.c, 0), Some((5, 5)));
    assert_one_step(&mut document, &f.sprite);
}

#[test]
fn cel_range_move_drag_reports_tips_in_priority_order() {
    let f = fixture();
    let protected = || Some(CelRange::of_layers([f.bg, f.hid, f.lock, f.fixed]));
    let cases = [
        (f.bg, "The background layer cannot be moved"),
        (f.hid, "Layer 'Hid' is hidden"),
        (f.lock, "Layer 'Lock' is locked"),
        (f.fixed, "Layer 'Fixed' is locked"),
        // Movable layers outside the range, and groups, have nothing to move.
        (f.a, "Nothing to move"),
        (f.g, "Nothing to move"),
    ];
    for (active, tip) in cases {
        let mut document = open(&f.sprite, active, protected());
        assert_eq!(refused(&mut document), tip);
    }

    // A slot without a cel has nothing to move either.
    let mut document = open(&f.sprite, f.a, Some(CelRange::of_cels([f.c], [1])));
    assert_eq!(refused(&mut document), "Nothing to move");

    // Background wins over hidden, and hidden over locked. A hidden or locked
    // group protects its children and names them.
    let mut sprite = f.sprite.clone();
    flag(&mut sprite, f.bg, LayerFlag::Visible, false);
    flag(&mut sprite, f.hid, LayerFlag::Editable, false);
    flag(&mut sprite, f.g, LayerFlag::Visible, false);
    let range = || Some(CelRange::of_layers([f.bg, f.hid, f.g]));
    for (active, tip) in [
        (f.bg, "The background layer cannot be moved"),
        (f.hid, "Layer 'Hid' is hidden"),
        (f.c, "Layer 'C' is hidden"),
    ] {
        let mut document = open(&sprite, active, range());
        assert_eq!(refused(&mut document), tip);
    }
    let mut sprite = f.sprite.clone();
    flag(&mut sprite, f.g, LayerFlag::Editable, false);
    let mut document = open(&sprite, f.c, Some(CelRange::of_layers([f.g])));
    assert_eq!(refused(&mut document), "Layer 'C' is locked");

    // One valid peer suppresses the active layer's tip.
    let peer = Some(CelRange::of_layers([f.bg, f.hid, f.lock, f.a]));
    for active in [f.bg, f.hid, f.lock] {
        let mut document = open(&f.sprite, active, peer.clone());
        gesture(&mut document, (2, 2), &[(3, 2)]);
        assert_eq!(origin(&document, f.a, 0), Some((2, 1)));
        assert_one_step(&mut document, &f.sprite);
    }
}

#[test]
fn cel_range_move_drag_previews_and_commits_once() {
    let f = fixture();
    let grid = Some(rect(0, 0, 4, 4));
    let mut document = open(&f.sprite, f.a, Some(CelRange::of_frames([0])));
    document.set_move_snap(grid);
    let mut tool = MoveTool::default();

    // Each drag shows the cels and the selection at the raw offset from the
    // press; nothing snaps yet.
    drag(&mut document, &mut tool, (2, 2), &[(3, 2)]);
    assert!(document.moving_cels());
    assert_eq!(origin(&document, f.a, 0), Some((2, 1)));
    assert_eq!(origin(&document, f.a, 1), Some((2, 1)));
    assert_eq!(origin(&document, f.r, 0), Some((4, 3)));
    assert_eq!(origin(&document, f.c, 0), Some((6, 5)));
    assert_eq!(mask(&document), Some(rect(2, 1, 2, 2)));
    document.drag(&mut tool, (4, 2), RED).unwrap();
    assert_eq!(origin(&document, f.a, 0), Some((3, 1)));
    assert_eq!(origin(&document, f.r, 0), Some((5, 3)));
    assert_eq!(mask(&document), Some(rect(3, 1, 2, 2)));

    // The release puts the active cel on the closest grid vertex, (4, 0), and
    // every target and the selection get the same correction.
    document.release(&mut tool, RED).unwrap();
    assert!(!document.moving_cels());
    assert_eq!(origin(&document, f.a, 0), Some((4, 0)));
    assert_eq!(origin(&document, f.a, 1), Some((4, 0)));
    assert_eq!(origin(&document, f.r, 0), Some((6, 2)));
    assert_eq!(origin(&document, f.c, 0), Some((8, 4)));
    assert_eq!(mask(&document), Some(rect(4, 0, 2, 2)));
    assert!(document.sprite().selection().visible);
    assert_one_step(&mut document, &f.sprite);

    // Shift keeps the larger axis, also at the release.
    let mut document = open(&f.sprite, f.a, Some(CelRange::of_frames([0])));
    document.set_modifiers(Modifiers {
        lock_axis: true,
        ..Modifiers::default()
    });
    gesture(&mut document, (2, 2), &[(5, 3)]);
    assert_eq!(origin(&document, f.a, 0), Some((4, 1)));
    assert_eq!(origin(&document, f.c, 0), Some((8, 5)));

    // The single-cel Move keeps LibreSprite's behaviour and does not snap.
    let mut document = open(&f.sprite, f.a, None);
    document.set_move_snap(grid);
    gesture(&mut document, (2, 2), &[(4, 2)]);
    assert_eq!(origin(&document, f.a, 0), Some((3, 1)));
    assert_eq!(origin(&document, f.c, 0), Some((5, 5)));
    assert_eq!(mask(&document), Some(rect(3, 1, 2, 2)));
    assert_one_step(&mut document, &f.sprite);
}

#[derive(Clone, Copy, Debug)]
enum Way {
    Esc,
    Undo,
    Redo,
    /// Leaving the gesture any other way, such as a tool-state exit.
    Finish,
    /// Another document command that reaches the document mid-drag.
    Command,
}

#[test]
fn cel_range_move_drag_cancel_restores_cels_mask_and_capture() {
    let f = fixture();
    for way in [Way::Esc, Way::Undo, Way::Redo, Way::Finish, Way::Command] {
        let mut document = open(&f.sprite, f.a, Some(CelRange::of_frames([0])));
        // Two committed drags, the second undone, give an undo and a redo step.
        gesture(&mut document, (2, 2), &[(3, 2)]);
        let first = document.sprite().clone();
        gesture(&mut document, (2, 2), &[(2, 3)]);
        let second = document.sprite().clone();
        document.undo().unwrap();
        let revision = document.session().revision();

        let mut tool = MoveTool::default();
        drag(&mut document, &mut tool, (2, 2), &[(5, 4)]);
        assert_eq!(origin(&document, f.a, 0), Some((5, 3)));
        assert_eq!(mask(&document), Some(rect(5, 3, 2, 2)));
        let edit = match way {
            Way::Esc => document.cancel(),
            Way::Undo => document.undo(),
            Way::Redo => document.redo(),
            Way::Finish => {
                document.finish();
                None
            }
            Way::Command => {
                document.add_layer().unwrap();
                None
            }
        };
        assert!(!document.moving_cels(), "{way:?}");
        for (layer, frame) in [(f.a, 0), (f.a, 1), (f.r, 0), (f.c, 0)] {
            assert_eq!(origin(&document, layer, frame), {
                first.cel(frame, layer).map(|cel| (cel.x, cel.y))
            });
        }
        assert_eq!(mask(&document), Some(rect(2, 1, 2, 2)), "{way:?}");
        assert!(document.sprite().selection().visible);
        if matches!(way, Way::Command) {
            continue;
        }
        assert_eq!(document.sprite(), &first, "{way:?}");
        if let Some(edit) = edit {
            assert!(edit.revision > revision);
        }
        if matches!(way, Way::Esc | Way::Undo | Way::Redo) {
            // The pointer stays captured: drags do nothing until the release.
            document.drag(&mut tool, (7, 7), RED).unwrap();
            document.drag(&mut tool, (3, 3), RED).unwrap();
            document.release(&mut tool, RED).unwrap();
            assert_eq!(document.sprite(), &first);
        }
        // History is as it was: the undone step can be redone, and one step
        // leads back to the start.
        assert!(document.redo().is_some(), "{way:?}");
        assert_eq!(document.sprite(), &second);
        document.undo().unwrap();
        document.undo().unwrap();
        assert_eq!(document.sprite(), &f.sprite);
        assert!(document.undo().is_none(), "{way:?}");
    }

    // A new press after a cancel moves normally.
    let mut document = open(&f.sprite, f.a, Some(CelRange::of_frames([0])));
    let mut tool = MoveTool::default();
    drag(&mut document, &mut tool, (2, 2), &[(5, 4)]);
    assert!(document.session().dirty());
    document.cancel().unwrap();
    assert!(!document.session().dirty());
    document.release(&mut tool, RED).unwrap();
    gesture(&mut document, (2, 2), &[(3, 2)]);
    assert_eq!(origin(&document, f.a, 0), Some((2, 1)));
    assert_one_step(&mut document, &f.sprite);

    // Cancel at the press point, or outside a Move drag, changes nothing.
    let mut document = open(&f.sprite, f.a, Some(CelRange::of_frames([0])));
    drag(&mut document, &mut tool, (2, 2), &[]);
    assert!(document.moving_cels());
    assert_eq!(document.cancel(), None);
    document.release(&mut tool, RED).unwrap();
    assert_eq!(document.sprite(), &f.sprite);
    // Without a range a paint stroke is not cancelled either (C08 cancels
    // range strokes).
    let mut document = open(&f.sprite, f.a, None);
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (1, 1), BLUE).unwrap();
    assert!(!document.moving_cels());
    assert_eq!(document.cancel(), None);
    document.release(&mut pencil, BLUE).unwrap();
    let image = document.sprite().image(0, f.a).unwrap();
    assert_eq!(image.pixel(0, 0), Some(&BLUE[..]));
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &f.sprite);
}

#[test]
fn cel_range_move_drag_zero_delta_preserves_history_and_clears_preview() {
    let f = fixture();
    for range in [Some(CelRange::of_frames([0])), None] {
        let mut document = open(&f.sprite, f.a, range.clone());
        // A is off the grid, so a snap at the release would show.
        document.set_move_snap(Some(rect(0, 0, 4, 4)));
        let revision = document.session().revision();

        // A click without movement changes and records nothing.
        gesture(&mut document, (2, 2), &[]);
        assert_eq!(document.sprite(), &f.sprite, "{range:?}");
        assert_eq!(document.session().revision(), revision);
        assert!(!document.session().dirty());
        assert!(document.undo().is_none());

        // Nor does a drag that comes back to the press point.
        gesture(&mut document, (2, 2), &[(5, 5), (2, 2)]);
        assert_eq!(document.sprite(), &f.sprite);
        assert!(document.undo().is_none(), "{range:?}");
        assert!(!document.session().dirty());
        assert!(!document.moving_cels());
    }
}

#[test]
fn cel_range_move_drag_wheel_rejects_site_changes_but_keeps_view_controls() {
    let f = fixture();
    let range = CelRange::of_frames([0]);
    let mut document = open(&f.sprite, f.a, Some(range.clone()));
    document.set_tiled_mode(TiledMode { x: true, y: true });
    let mut tool = MoveTool::default();
    drag(&mut document, &mut tool, (6, 6), &[(7, 7)]);

    // Frame, layer and range changes wait until the drag ends.
    document.set_frame(1);
    document.set_layer(f.b);
    document.set_range(Some(CelRange::of_layers([f.b])));
    assert_eq!(document.frame(), 0);
    assert_eq!(document.layer(), Some(f.a));
    assert_eq!(document.range(), Some(&range));
    assert!(document.moving_cels());

    // View changes go through and the drag goes on. In tiled mode the pointer
    // crossing the edge keeps moving the same way: (0, 0) and (1, 1) after
    // (7, 7) are (8, 8) and (9, 9).
    document.set_view(Some(rect(2, 2, 4, 4)));
    document.drag(&mut tool, (0, 0), RED).unwrap();
    document.drag(&mut tool, (1, 1), RED).unwrap();
    assert_eq!(origin(&document, f.a, 0), Some((4, 4)));
    document.release(&mut tool, RED).unwrap();
    assert_eq!(origin(&document, f.a, 0), Some((4, 4)));
    assert_eq!(origin(&document, f.c, 0), Some((8, 8)));
    assert_eq!(origin(&document, f.b, 1), Some((6, 1)));

    // After the release they apply again.
    document.set_frame(1);
    document.set_layer(f.b);
    document.set_range(None);
    assert_eq!(document.frame(), 1);
    assert_eq!(document.layer(), Some(f.b));
    assert!(document.range().is_none());
}
