// SPDX-License-Identifier: GPL-2.0-only

//! Range edits (C02). Expected values are worked from the MC2 behaviour in
//! docs/migration/import-own.md, LibreSprite's `cmd_clear_cel.cpp` and
//! `snap_to_grid.cpp`, and the policies in the C02 task record.

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Rgba, Selection,
    Sprite,
};
use pixelee_editor::Session;
use pixelee_editor::commands::range::move_snap;

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];

fn sprite(frames: u16) -> Sprite {
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite
}

fn layer(sprite: &mut Sprite, name: &str, level: u16) -> LayerId {
    sprite.add_layer(Layer::image(name), level).unwrap()
}

fn group(sprite: &mut Sprite, name: &str, level: u16) -> LayerId {
    sprite.add_layer(Layer::group(name), level).unwrap()
}

fn flag(sprite: &mut Sprite, layer: LayerId, flag: LayerFlag, value: bool) {
    sprite
        .edit_layer(layer, |info| info.set_flag(flag, value))
        .unwrap();
}

/// Puts a `w`×`h` cel of `color` at (`x`, `y`).
fn put(
    sprite: &mut Sprite,
    layer: LayerId,
    frame: u16,
    (x, y): (i16, i16),
    (w, h): (u16, u16),
    color: Rgba,
) {
    let mut image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&color);
    let mut cel = Cel::image(image);
    (cel.x, cel.y) = (x, y);
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn link(sprite: &mut Sprite, layer: LayerId, frame: u16, to: u16, (x, y): (i16, i16)) {
    let mut cel = sprite.cel(to, layer).unwrap().clone();
    cel.data = CelData::Link(to);
    (cel.x, cel.y) = (x, y);
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn select(sprite: &mut Sprite, rect: Rect, visible: bool) {
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect),
        visible,
    });
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn session(sprite: Sprite) -> Session {
    Session::new(Project::new(sprite))
}

fn origin(session: &Session, layer: LayerId, frame: u16) -> Option<(i16, i16)> {
    session.sprite().cel(frame, layer).map(|cel| (cel.x, cel.y))
}

/// The canvas pixel of a cel, or `None` outside it or without a cel.
fn px(session: &Session, layer: LayerId, frame: u16, x: i32, y: i32) -> Option<Rgba> {
    let sprite = session.sprite();
    let cel = sprite.cel(frame, layer)?;
    let image = sprite.image(frame, layer)?;
    let u = u16::try_from(x - i32::from(cel.x)).ok()?;
    let v = u16::try_from(y - i32::from(cel.y)).ok()?;
    image.pixel(u, v).map(|pixel| pixel.try_into().unwrap())
}

fn linked(session: &Session, layer: LayerId, frame: u16) -> bool {
    matches!(
        session.sprite().cel(frame, layer).map(|cel| &cel.data),
        Some(CelData::Link(_))
    )
}

/// Undoes one step and checks it restored `before`, then redoes it back to
/// `after` and checks that no earlier step exists.
fn assert_one_step(session: &mut Session, before: &Sprite) {
    let after = session.sprite().clone();
    assert!(session.undo().is_some());
    assert_eq!(session.sprite(), before);
    assert!(session.undo().is_none(), "the edit was a single undo step");
    assert!(session.redo().is_some());
    assert_eq!(session.sprite(), &after);
}

#[test]
fn cel_range_move_translates_all_eligible_cels_in_one_step() {
    let mut sprite = sprite(4);
    let a = layer(&mut sprite, "A", 0);
    let b = layer(&mut sprite, "B", 0);
    let r = layer(&mut sprite, "Ref", 0);
    flag(&mut sprite, r, LayerFlag::Reference, true);
    for frame in 0..4 {
        put(&mut sprite, a, frame, (0, 0), (2, 2), RED);
    }
    put(&mut sprite, b, 1, (1, 1), (1, 1), BLUE);
    link(&mut sprite, b, 2, 1, (1, 1));
    put(&mut sprite, b, 3, (1, 1), (1, 1), BLUE);
    put(&mut sprite, r, 1, (3, 3), (1, 1), WHITE);
    put(&mut sprite, r, 2, (3, 3), (1, 1), WHITE);
    let before = sprite.clone();
    let mut session = session(sprite);

    // A frame range moves every layer at those frames, reference layers included.
    let frames = CelRange::of_frames([1, 2]);
    assert!(
        session
            .move_range(&frames, Some(a), 1, 2, 1, None)
            .unwrap()
            .is_some()
    );
    assert_eq!(origin(&session, a, 0), Some((0, 0)));
    assert_eq!(origin(&session, a, 1), Some((2, 1)));
    assert_eq!(origin(&session, a, 2), Some((2, 1)));
    assert_eq!(origin(&session, a, 3), Some((0, 0)));
    // The linked pair moves once, not twice, and stays linked.
    assert_eq!(origin(&session, b, 1), Some((3, 2)));
    assert_eq!(origin(&session, b, 2), Some((3, 2)));
    assert!(linked(&session, b, 2));
    assert_eq!(origin(&session, b, 3), Some((1, 1)));
    assert_eq!(origin(&session, r, 1), Some((5, 4)));
    assert_eq!(origin(&session, r, 2), Some((5, 4)));
    assert_one_step(&mut session, &before);
    session.undo().unwrap();

    // Selecting one frame of a link moves the pixels every linked frame shows;
    // the independent cel in frame 3 stays.
    let one = CelRange::of_cels([b], [2]);
    session.move_range(&one, Some(b), 2, -1, 0, None).unwrap();
    assert_eq!(origin(&session, b, 1), Some((0, 1)));
    assert_eq!(origin(&session, b, 2), Some((0, 1)));
    assert_eq!(origin(&session, b, 3), Some((1, 1)));
    assert_eq!(origin(&session, a, 2), Some((0, 0)));
    assert_one_step(&mut session, &before);
    session.undo().unwrap();

    // A layer range covers all frames. In a gesture each offset is taken from
    // the start, and the drag is one step.
    let layers = CelRange::of_layers([a]);
    session.begin_gesture();
    session.move_range(&layers, Some(a), 0, 1, 0, None).unwrap();
    session.move_range(&layers, Some(a), 0, 3, 2, None).unwrap();
    session.end_gesture();
    for frame in 0..4 {
        assert_eq!(origin(&session, a, frame), Some((3, 2)));
    }
    assert_eq!(origin(&session, b, 1), Some((1, 1)));
    assert_one_step(&mut session, &before);
}

#[test]
fn cel_range_move_follows_mask_and_applies_grid_preferences() {
    let grid = rect(0, 0, 4, 4);
    assert_eq!(move_snap(false, false, grid), None);
    assert_eq!(move_snap(true, false, grid), None);
    assert_eq!(move_snap(false, true, grid), None);
    assert_eq!(move_snap(true, true, grid), Some(grid));
    assert_eq!(move_snap(true, true, rect(0, 0, 0, 4)), None);
    assert_eq!(move_snap(true, true, rect(0, 0, 4, 0)), None);

    let mut sprite = sprite(2);
    let a = layer(&mut sprite, "A", 0);
    let b = layer(&mut sprite, "B", 0);
    put(&mut sprite, a, 0, (1, 1), (1, 1), RED);
    put(&mut sprite, a, 1, (0, 0), (1, 1), RED);
    put(&mut sprite, b, 0, (5, 5), (1, 1), BLUE);
    select(&mut sprite, rect(1, 1, 2, 2), true);
    let before = sprite.clone();
    let mut session = session(sprite);
    let range = CelRange::of_frames([0]);

    // Without snapping the mask follows the exact offset.
    session.move_range(&range, Some(a), 0, 2, 0, None).unwrap();
    assert_eq!(origin(&session, a, 0), Some((3, 1)));
    assert_eq!(origin(&session, b, 0), Some((7, 5)));
    assert_eq!(origin(&session, a, 1), Some((0, 0)));
    assert_eq!(
        session.sprite().selection().mask.bounds(),
        Some(rect(3, 1, 2, 2))
    );
    assert!(session.sprite().selection().visible);
    assert_one_step(&mut session, &before);
    session.undo().unwrap();

    // The primary cel (the active one) lands on the closest vertex: (3, 1)
    // goes to (4, 0), and every target and the mask get the same correction.
    session
        .move_range(&range, Some(a), 0, 2, 0, Some(grid))
        .unwrap();
    assert_eq!(origin(&session, a, 0), Some((4, 0)));
    assert_eq!(origin(&session, b, 0), Some((8, 4)));
    assert_eq!(
        session.sprite().selection().mask.bounds(),
        Some(rect(4, 0, 2, 2))
    );
    session.undo().unwrap();

    // With B active it anchors the snap: (7, 5) goes to (8, 4). A grid origin
    // offsets the vertices: with origin (2, 2), A's (3, 1) goes to (2, 2).
    session
        .move_range(&range, Some(b), 0, 2, 0, Some(grid))
        .unwrap();
    assert_eq!(origin(&session, b, 0), Some((8, 4)));
    assert_eq!(origin(&session, a, 0), Some((4, 0)));
    session.undo().unwrap();
    session
        .move_range(&range, Some(a), 0, 2, 0, Some(rect(2, 2, 4, 4)))
        .unwrap();
    assert_eq!(origin(&session, a, 0), Some((2, 2)));
    assert_eq!(origin(&session, b, 0), Some((6, 6)));
    session.undo().unwrap();

    // A hidden selection does not move.
    let mut hidden = before.clone();
    select(&mut hidden, rect(1, 1, 2, 2), false);
    let mut session = self::session(hidden);
    session.move_range(&range, Some(a), 0, 2, 0, None).unwrap();
    assert_eq!(origin(&session, a, 0), Some((3, 1)));
    assert_eq!(
        session.sprite().selection().mask.bounds(),
        Some(rect(1, 1, 2, 2))
    );
    assert!(!session.sprite().selection().visible);
}

/// P, G { C, D }, Locked, Hidden: each image layer has a transparent 6×6
/// cel at the origin in frame 0, and a 4×3 selection is shown.
struct Paintable {
    sprite: Sprite,
    p: LayerId,
    g: LayerId,
    c: LayerId,
    d: LayerId,
    locked: LayerId,
    hidden: LayerId,
}

fn paintable() -> Paintable {
    let mut sprite = sprite(1);
    let p = layer(&mut sprite, "P", 0);
    let g = group(&mut sprite, "G", 0);
    let c = layer(&mut sprite, "C", 1);
    let d = layer(&mut sprite, "D", 1);
    let locked = layer(&mut sprite, "Locked", 0);
    let hidden = layer(&mut sprite, "Hidden", 0);
    flag(&mut sprite, locked, LayerFlag::Editable, false);
    flag(&mut sprite, hidden, LayerFlag::Visible, false);
    for id in [p, c, d, locked, hidden] {
        put(&mut sprite, id, 0, (0, 0), (6, 6), CLEAR);
    }
    select(&mut sprite, rect(1, 1, 4, 3), true);
    Paintable {
        sprite,
        p,
        g,
        c,
        d,
        locked,
        hidden,
    }
}

#[test]
fn cel_range_fill_and_stroke_use_the_visible_selection() {
    let Paintable {
        sprite,
        p,
        g,
        c,
        d,
        locked,
        hidden,
    } = paintable();
    let before = sprite.clone();
    let all = CelRange::of_layers([p, g, locked, hidden]);

    // Fill writes every selected pixel of the editable cels, through the
    // group, and nothing outside the selection or on protected layers.
    let mut session = session(sprite.clone());
    assert!(session.fill_range(&all, RED).unwrap().is_some());
    for id in [p, c, d] {
        assert_eq!(px(&session, id, 0, 1, 1), Some(RED));
        assert_eq!(px(&session, id, 0, 4, 3), Some(RED));
        assert_eq!(px(&session, id, 0, 2, 2), Some(RED));
        assert_eq!(px(&session, id, 0, 0, 0), Some(CLEAR));
        assert_eq!(px(&session, id, 0, 5, 3), Some(CLEAR));
        assert_eq!(px(&session, id, 0, 1, 4), Some(CLEAR));
    }
    for id in [locked, hidden] {
        assert_eq!(session.sprite().cel(0, id), before.cel(0, id));
    }
    assert_one_step(&mut session, &before);

    // Stroke writes only the edge of the 4×3 selection; its two inner pixels stay.
    let mut session = self::session(sprite.clone());
    assert!(session.stroke_range(&all, BLUE).unwrap().is_some());
    for id in [p, c] {
        for x in 1..5 {
            assert_eq!(px(&session, id, 0, x, 1), Some(BLUE));
            assert_eq!(px(&session, id, 0, x, 3), Some(BLUE));
        }
        assert_eq!(px(&session, id, 0, 1, 2), Some(BLUE));
        assert_eq!(px(&session, id, 0, 4, 2), Some(BLUE));
        assert_eq!(px(&session, id, 0, 2, 2), Some(CLEAR));
        assert_eq!(px(&session, id, 0, 3, 2), Some(CLEAR));
        assert_eq!(px(&session, id, 0, 0, 2), Some(CLEAR));
    }
    assert_eq!(session.sprite().cel(0, locked), before.cel(0, locked));
    assert_one_step(&mut session, &before);

    // An explicit group with a selected child paints only that child.
    let mut session = self::session(sprite.clone());
    session
        .fill_range(&CelRange::of_layers([g, c]), RED)
        .unwrap();
    assert_eq!(px(&session, c, 0, 2, 2), Some(RED));
    assert_eq!(px(&session, d, 0, 2, 2), Some(CLEAR));
    assert_eq!(px(&session, p, 0, 2, 2), Some(CLEAR));

    // Without a shown selection both are no-ops.
    let mut unselected = sprite.clone();
    select(&mut unselected, rect(1, 1, 4, 3), false);
    let mut session = self::session(unselected.clone());
    assert_eq!(session.fill_range(&all, RED).unwrap(), None);
    assert_eq!(session.stroke_range(&all, RED).unwrap(), None);
    assert_eq!(session.sprite(), &unselected);
    assert_eq!(session.revision(), 0);
    assert!(session.undo().is_none());

    // Only protected layers: the documented error, and no history.
    let mut session = self::session(sprite.clone());
    let protected = CelRange::of_layers([locked, hidden]);
    for result in [
        session.fill_range(&protected, RED),
        session.stroke_range(&protected, RED),
    ] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "All selected layers are locked"
        );
    }
    assert_eq!(session.sprite(), &before);
    assert!(session.undo().is_none());
}

#[test]
fn cel_range_fill_stroke_deduplicate_links_and_skip_empty_slots() {
    let mut sprite = sprite(3);
    let n1 = layer(&mut sprite, "N1", 0);
    let n2 = layer(&mut sprite, "N2", 0);
    put(&mut sprite, n1, 0, (0, 0), (6, 6), CLEAR);
    // Frame 1 shows the same pixels one pixel to the right.
    link(&mut sprite, n1, 1, 0, (1, 0));
    put(&mut sprite, n2, 0, (0, 0), (6, 6), CLEAR);
    put(&mut sprite, n2, 2, (0, 0), (6, 6), CLEAR);
    select(&mut sprite, rect(2, 2, 1, 1), true);
    let before = sprite.clone();
    let range = CelRange::of_frames([0, 1, 2]);

    // The shared pixels are written once, through the first selected frame:
    // painting through frame 1's placement would also set image pixel (1, 2).
    let mut session = session(sprite.clone());
    session.fill_range(&range, RED).unwrap();
    assert_eq!(px(&session, n1, 0, 2, 2), Some(RED));
    assert_eq!(px(&session, n1, 0, 1, 2), Some(CLEAR));
    assert_eq!(px(&session, n1, 1, 3, 2), Some(RED));
    assert!(linked(&session, n1, 1));
    // The empty slot of N2 in frame 1 stays empty; frames 0 and 2 are filled.
    assert!(session.sprite().cel(1, n2).is_none());
    assert_eq!(px(&session, n2, 0, 2, 2), Some(RED));
    assert_eq!(px(&session, n2, 2, 2, 2), Some(RED));
    assert_one_step(&mut session, &before);
    session.undo().unwrap();
    assert!(session.sprite().cel(1, n2).is_none());

    let mut session = self::session(sprite);
    session.stroke_range(&range, BLUE).unwrap();
    assert_eq!(px(&session, n1, 0, 2, 2), Some(BLUE));
    assert_eq!(px(&session, n1, 0, 1, 2), Some(CLEAR));
    assert!(session.sprite().cel(1, n2).is_none());
    assert_one_step(&mut session, &before);

    // A range of only empty slots has no target.
    let mut session = self::session(before.clone());
    let empty = CelRange::of_cels([n2], [1]);
    assert!(session.fill_range(&empty, RED).is_err());
    assert_eq!(session.sprite(), &before);
}

#[test]
fn cel_range_cut_clears_each_normal_link_and_one_shared_background() {
    let mut sprite = sprite(4);
    let bg = layer(&mut sprite, "Background", 0);
    flag(&mut sprite, bg, LayerFlag::Background, true);
    let n = layer(&mut sprite, "N", 0);
    put(&mut sprite, bg, 0, (0, 0), (8, 8), RED);
    link(&mut sprite, bg, 1, 0, (0, 0));
    link(&mut sprite, bg, 2, 0, (0, 0));
    put(&mut sprite, bg, 3, (0, 0), (8, 8), RED);
    put(&mut sprite, n, 0, (1, 1), (2, 2), BLUE);
    link(&mut sprite, n, 1, 0, (1, 1));
    link(&mut sprite, n, 2, 0, (1, 1));
    put(&mut sprite, n, 3, (1, 1), (2, 2), BLUE);
    select(&mut sprite, rect(0, 0, 1, 1), true);
    let before = sprite.clone();

    // Frame 1 only: N loses its frame 1 cel while frames 0 and 2 keep their
    // pixels; the background's shared pixels turn white in every linked frame.
    let mut session = session(sprite.clone());
    let cut = session.cut_range(&CelRange::of_frames([1]), WHITE).unwrap();
    assert!(cut.edit.is_some());
    assert!(!cut.locked_layers);
    assert!(session.sprite().cel(1, n).is_none());
    assert_eq!(px(&session, n, 0, 1, 1), Some(BLUE));
    assert_eq!(px(&session, n, 2, 1, 1), Some(BLUE));
    assert_eq!(px(&session, n, 3, 1, 1), Some(BLUE));
    for frame in 0..3 {
        assert_eq!(px(&session, bg, frame, 4, 4), Some(WHITE));
    }
    assert!(linked(&session, bg, 1) && linked(&session, bg, 2));
    assert_eq!(px(&session, bg, 3, 4, 4), Some(RED));
    // Nothing is copied and the selection stays.
    assert_eq!(session.sprite().selection(), before.selection());
    assert_one_step(&mut session, &before);

    // Every selected frame of N is cleared on its own; the unselected frame stays.
    let mut session = self::session(sprite);
    session
        .cut_range(&CelRange::of_cels([n], [0, 1, 2]), WHITE)
        .unwrap();
    for frame in 0..3 {
        assert!(session.sprite().cel(frame, n).is_none());
    }
    assert_eq!(px(&session, n, 3, 1, 1), Some(BLUE));
    assert_eq!(session.sprite().cel(0, bg), before.cel(0, bg));
    assert_one_step(&mut session, &before);

    // A background that is already the colour is left alone.
    let mut session = self::session(before.clone());
    let cut = session
        .cut_range(&CelRange::of_cels([bg], [3]), RED)
        .unwrap();
    assert_eq!(cut.edit, None);
    assert!(session.undo().is_none());
}

#[test]
fn cel_range_cut_skips_locked_and_protected_layers() {
    let mut sprite = sprite(2);
    let g = group(&mut sprite, "G", 0);
    let a = layer(&mut sprite, "A", 1);
    let b = layer(&mut sprite, "B", 1);
    let locked = layer(&mut sprite, "Locked", 1);
    let hidden = layer(&mut sprite, "Hidden", 1);
    let reference = layer(&mut sprite, "Ref", 1);
    let locked_group = group(&mut sprite, "LockedGroup", 0);
    let inner = layer(&mut sprite, "Inner", 1);
    let out = layer(&mut sprite, "Out", 0);
    flag(&mut sprite, locked, LayerFlag::Editable, false);
    flag(&mut sprite, hidden, LayerFlag::Visible, false);
    flag(&mut sprite, reference, LayerFlag::Reference, true);
    flag(&mut sprite, locked_group, LayerFlag::Editable, false);
    for id in [a, b, locked, hidden, reference, inner, out] {
        for frame in 0..2 {
            put(&mut sprite, id, frame, (0, 0), (2, 2), RED);
        }
    }
    let before = sprite.clone();

    // Explicit groups expand: their editable image cels are cleared, the
    // protected ones stay, and locked layers are reported.
    let mut session = session(sprite.clone());
    let cut = session
        .cut_range(&CelRange::of_layers([g, locked_group]), CLEAR)
        .unwrap();
    assert!(cut.locked_layers);
    for frame in 0..2 {
        assert!(session.sprite().cel(frame, a).is_none());
        assert!(session.sprite().cel(frame, b).is_none());
        for id in [locked, hidden, reference, inner, out] {
            assert_eq!(session.sprite().cel(frame, id), before.cel(frame, id));
        }
    }
    assert_one_step(&mut session, &before);

    // A group with a selected child does not expand to its other children.
    let mut session = self::session(sprite.clone());
    let cut = session
        .cut_range(&CelRange::of_layers([g, a]), CLEAR)
        .unwrap();
    assert!(!cut.locked_layers);
    assert!(session.sprite().cel(0, a).is_none());
    assert_eq!(session.sprite().cel(0, b), before.cel(0, b));

    // Hidden and reference layers are skipped without a report.
    let mut session = self::session(sprite);
    let cut = session
        .cut_range(&CelRange::of_layers([hidden, reference]), CLEAR)
        .unwrap();
    assert_eq!(cut.edit, None);
    assert!(!cut.locked_layers);
    assert_eq!(session.sprite(), &before);
    assert!(session.undo().is_none());
}

#[test]
fn cel_range_edit_negative_paths_do_not_leave_partial_history() {
    let mut sprite = sprite(2);
    let a = layer(&mut sprite, "A", 0);
    let locked = layer(&mut sprite, "Locked", 0);
    let hidden = layer(&mut sprite, "Hidden", 0);
    let empty = layer(&mut sprite, "Empty", 0);
    let far = layer(&mut sprite, "Far", 0);
    flag(&mut sprite, locked, LayerFlag::Editable, false);
    flag(&mut sprite, hidden, LayerFlag::Visible, false);
    for id in [a, locked, hidden] {
        put(&mut sprite, id, 0, (0, 0), (2, 2), RED);
    }
    put(&mut sprite, far, 0, (i16::MAX - 1, 0), (1, 1), RED);
    select(&mut sprite, rect(0, 0, 2, 2), true);
    let before = sprite.clone();
    let mut session = session(sprite);

    let unchanged = |session: &mut Session| {
        assert_eq!(session.sprite(), &before);
        assert_eq!(session.revision(), 0);
        assert!(!session.dirty());
    };
    let cases = [
        ("empty range", CelRange::of_cels([], [])),
        ("protected", CelRange::of_layers([locked, hidden])),
        ("no cel", CelRange::of_layers([empty])),
        ("unused frame", CelRange::of_cels([a], [1])),
    ];
    for (name, range) in &cases {
        let moved = session.move_range(range, Some(a), 0, 1, 0, None);
        assert_eq!(moved.unwrap_err().to_string(), "Nothing to move", "{name}");
        let filled = session.fill_range(range, BLUE);
        assert!(filled.is_err(), "{name}");
        let stroked = session.stroke_range(range, BLUE);
        assert!(stroked.is_err(), "{name}");
        let cut = session.cut_range(range, CLEAR).unwrap();
        assert_eq!(cut.edit, None, "{name}");
        unchanged(&mut session);
    }

    // A zero offset changes nothing.
    let range = CelRange::of_frames([0]);
    assert_eq!(
        session.move_range(&range, Some(a), 0, 0, 0, None).unwrap(),
        None
    );
    unchanged(&mut session);

    // A target that would leave the position range fails the whole move,
    // before any cel or the selection changes.
    let error = session
        .move_range(&range, Some(a), 0, 5, 0, None)
        .unwrap_err();
    assert_eq!(error.to_string(), "the cel position is out of range");
    unchanged(&mut session);
    assert!(session.undo().is_none());

    // Inside a gesture the failed step leaves the earlier step in place,
    // and the gesture is still one undo step.
    let without_far = CelRange::of_layers([a]);
    session.begin_gesture();
    session
        .move_range(&without_far, Some(a), 0, 1, 0, None)
        .unwrap();
    assert!(session.move_range(&range, Some(a), 0, 5, 0, None).is_err());
    session.end_gesture();
    assert_eq!(origin(&session, a, 0), Some((1, 0)));
    assert_eq!(origin(&session, far, 0), Some((i16::MAX - 1, 0)));
    assert_eq!(session.sprite().cel(0, locked), before.cel(0, locked));
    assert_one_step(&mut session, &before);
}
