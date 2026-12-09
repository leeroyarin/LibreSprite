// SPDX-License-Identifier: GPL-2.0-only

//! Range shift, flip and rotate (C03). Expected values are worked from the
//! MC3 behaviour in docs/migration/import-own.md and LibreSprite's
//! `cmd_flip.cpp` and `cmd_rotate.cpp`, or compared with the single-cel
//! commands, which follow the same LibreSprite code for one cel.

use pixelee_codecs::Project;
use pixelee_core::rotate::{Flip, Turn};
use pixelee_core::{
    Cel, CelData, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Rgba, Selection,
    Sprite,
};
use pixelee_editor::Session;
use pixelee_editor::commands::range::turn_for;
use pixelee_editor::commands::sprite::SpriteCommand;

const CLEAR: Rgba = [0, 0, 0, 0];
const R: Rgba = [255, 0, 0, 255];
const G: Rgba = [0, 255, 0, 255];
const B: Rgba = [0, 0, 255, 255];
const W: Rgba = [255, 255, 255, 255];

fn sprite(frames: u16) -> Sprite {
    let mut sprite = Sprite::empty(8, 6, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite
}

fn layer(sprite: &mut Sprite, name: &str, level: u16) -> LayerId {
    sprite.add_layer(Layer::image(name), level).unwrap()
}

fn flag(sprite: &mut Sprite, layer: LayerId, flag: LayerFlag, value: bool) {
    sprite
        .edit_layer(layer, |info| info.set_flag(flag, value))
        .unwrap();
}

/// Puts a cel at (`x`, `y`) whose rows hold the given pixels.
fn put(sprite: &mut Sprite, layer: LayerId, frame: u16, (x, y): (i16, i16), rows: &[&[Rgba]]) {
    let mut image = Image::blank(rows[0].len() as u16, rows.len() as u16, Depth::Rgba, 0).unwrap();
    for (v, row) in rows.iter().enumerate() {
        for (u, pixel) in row.iter().enumerate() {
            image.set_pixel(u as u16, v as u16, pixel);
        }
    }
    let mut cel = Cel::image(image);
    (cel.x, cel.y) = (x, y);
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn link(sprite: &mut Sprite, layer: LayerId, frame: u16, to: u16) {
    let mut cel = sprite.cel(to, layer).unwrap().clone();
    cel.data = CelData::Link(to);
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn select(sprite: &mut Sprite, mask: Mask, visible: bool) {
    sprite.set_selection(Selection { mask, visible });
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn session(sprite: Sprite) -> Session {
    Session::new(Project::new(sprite))
}

/// The pixels of a cel's row `v`, or `None` without a cel.
fn row(session: &Session, layer: LayerId, frame: u16, v: u16) -> Option<Vec<Rgba>> {
    let image = session.sprite().image(frame, layer)?;
    Some(
        (0..image.width())
            .map(|u| image.pixel(u, v).unwrap().try_into().unwrap())
            .collect(),
    )
}

fn origin(session: &Session, layer: LayerId, frame: u16) -> Option<(i16, i16)> {
    session.sprite().cel(frame, layer).map(|cel| (cel.x, cel.y))
}

fn assert_one_step(session: &mut Session, before: &Sprite) {
    let after = session.sprite().clone();
    assert!(session.undo().is_some());
    assert_eq!(session.sprite(), before);
    assert!(session.undo().is_none(), "the edit was a single undo step");
    assert!(session.redo().is_some());
    assert_eq!(session.sprite(), &after);
}

/// Checks that each listed cel of `range_result` equals the single-cel
/// command run on its own from `before`, and that the selection changed as
/// it does for one cel.
fn assert_matches_single(
    range_result: &Sprite,
    before: &Sprite,
    cels: &[(LayerId, u16)],
    single: impl Fn(&mut Session, LayerId, u16),
) {
    for &(layer, frame) in cels {
        let mut alone = session(before.clone());
        single(&mut alone, layer, frame);
        assert_eq!(
            range_result.cel(frame, layer),
            alone.sprite().cel(frame, layer),
            "cel of layer {layer:?} in frame {frame}"
        );
        assert_eq!(
            range_result.image(frame, layer),
            alone.sprite().image(frame, layer)
        );
        assert_eq!(range_result.selection(), alone.sprite().selection());
    }
}

#[test]
fn cel_range_shift_wrap_moves_unique_trimmed_and_offset_cels() {
    let mut sprite = sprite(3);
    let a = layer(&mut sprite, "A", 0);
    let l = layer(&mut sprite, "Linked", 0);
    let o = layer(&mut sprite, "Offset", 0);
    put(&mut sprite, a, 0, (2, 1), &[&[R, G, B, W]]);
    put(&mut sprite, a, 1, (2, 1), &[&[R, G, B, W]]);
    put(&mut sprite, l, 0, (2, 1), &[&[R, G, B, W]]);
    link(&mut sprite, l, 1, 0);
    // A trimmed cel that covers only part of the selection.
    put(&mut sprite, o, 0, (3, 1), &[&[R, G], &[B, W]]);
    select(&mut sprite, Mask::from_rect(rect(2, 1, 4, 1)), true);
    let before = sprite.clone();
    let range = CelRange::of_frames([0, 1]);

    let mut session = session(sprite.clone());
    assert!(session.shift_range(&range, 1, 0).unwrap().is_some());
    assert_eq!(row(&session, a, 0, 0), Some(vec![W, R, G, B]));
    assert_eq!(row(&session, a, 1, 0), Some(vec![W, R, G, B]));
    // The linked pixels move once, not twice.
    assert_eq!(row(&session, l, 0, 0), Some(vec![W, R, G, B]));
    assert_eq!(row(&session, l, 1, 0), Some(vec![W, R, G, B]));
    assert_eq!(session.sprite().selection(), before.selection());
    assert_matches_single(
        session.sprite(),
        &before,
        &[(a, 0), (o, 0)],
        |s, layer, frame| {
            s.shift_cel(frame, layer, 1, 0).unwrap();
        },
    );
    assert_one_step(&mut session, &before);

    let mut session = self::session(sprite.clone());
    session.shift_range(&range, -1, 0).unwrap();
    assert_eq!(row(&session, a, 0, 0), Some(vec![G, B, W, R]));
    assert_eq!(row(&session, l, 1, 0), Some(vec![G, B, W, R]));
    assert_matches_single(session.sprite(), &before, &[(o, 0)], |s, layer, frame| {
        s.shift_cel(frame, layer, -1, 0).unwrap();
    });
    assert_one_step(&mut session, &before);

    // A hidden selection shifts nothing.
    let mut hidden = sprite;
    select(&mut hidden, Mask::from_rect(rect(2, 1, 4, 1)), false);
    let mut session = self::session(hidden.clone());
    assert_eq!(session.shift_range(&range, 1, 0).unwrap(), None);
    assert_eq!(session.sprite(), &hidden);
}

#[test]
fn cel_range_shift_wrap_excludes_tilemaps_without_corrupting_them() {
    let mut sprite = sprite(1);
    let a = layer(&mut sprite, "A", 0);
    put(&mut sprite, a, 0, (0, 0), &[&[R, G, B, W]]);
    select(&mut sprite, Mask::from_rect(rect(0, 0, 4, 1)), true);
    let before = sprite.clone();
    let mut session = session(sprite);

    // A zero offset is a no-op for every MoveMask target: content with wrap,
    // and the selection boundaries.
    let range = CelRange::of_layers([a]);
    assert_eq!(session.shift_range(&range, 0, 0).unwrap(), None);
    assert_eq!(session.move_selection(0, 0).unwrap(), None);
    assert_eq!(session.sprite(), &before);
    assert_eq!(session.revision(), 0);
    assert!(session.undo().is_none());

    // A whole lap of the selection bounds is a real shift with no change.
    assert_eq!(session.shift_range(&range, 4, 0).unwrap(), None);
    assert!(session.undo().is_none());
}

#[test]
fn cel_range_flip_rotate_preserve_normal_and_smart_object_rules() {
    let mut sprite = sprite(3);
    let a = layer(&mut sprite, "A", 0);
    let l = layer(&mut sprite, "Linked", 0);
    let locked = layer(&mut sprite, "Locked", 0);
    flag(&mut sprite, locked, LayerFlag::Editable, false);
    put(&mut sprite, a, 0, (1, 0), &[&[R, G, B], &[W, CLEAR, CLEAR]]);
    put(&mut sprite, a, 1, (0, 2), &[&[R, G]]);
    put(&mut sprite, a, 2, (5, 5), &[&[B]]);
    put(&mut sprite, l, 0, (2, 1), &[&[R, G]]);
    link(&mut sprite, l, 1, 0);
    put(&mut sprite, locked, 0, (0, 0), &[&[R, G]]);
    let before = sprite.clone();
    let range = CelRange::of_frames([0, 1]);
    let targets = [(a, 0), (a, 1), (l, 0), (l, 1)];

    // Without a selection each unique cel is mirrored on the canvas.
    for flip in [Flip::Horizontal, Flip::Vertical] {
        let mut session = session(sprite.clone());
        assert!(session.flip_range(&range, flip, W).unwrap().is_some());
        assert_matches_single(session.sprite(), &before, &targets, |s, layer, frame| {
            s.flip_cel(frame, layer, flip, W).unwrap();
        });
        assert_eq!(session.sprite().cel(2, a), before.cel(2, a));
        assert_eq!(session.sprite().cel(0, locked), before.cel(0, locked));
        assert_one_step(&mut session, &before);
    }
    let mut session = session(sprite.clone());
    session.flip_range(&range, Flip::Horizontal, W).unwrap();
    assert_eq!(origin(&session, a, 0), Some((4, 0)));
    assert_eq!(row(&session, a, 0, 0), Some(vec![B, G, R]));
    assert_eq!(row(&session, l, 1, 0), Some(vec![G, R]));

    // Quarter and half turns, once per unique cel: the linked pair turns 90
    // degrees, not 180.
    for (degrees, turn) in [
        (90.0, Turn::Clockwise),
        (-90.0, Turn::Counterclockwise),
        (270.0, Turn::Counterclockwise),
        (180.0, Turn::Half),
    ] {
        let mut session = self::session(sprite.clone());
        assert!(session.rotate_range(&range, degrees).unwrap().is_some());
        assert_matches_single(session.sprite(), &before, &targets, |s, layer, frame| {
            s.turn_cel(frame, layer, turn).unwrap();
        });
        assert_eq!(session.sprite().cel(2, a), before.cel(2, a));
        assert_one_step(&mut session, &before);
    }
    let mut session = self::session(sprite.clone());
    session.rotate_range(&range, 90.0).unwrap();
    // On the 8×6 canvas a quarter turn maps (x, y, w, h) to (6 - y - h, x).
    assert_eq!(origin(&session, l, 0), Some((4, 2)));
    assert_eq!(origin(&session, l, 1), Some((4, 2)));
    assert_eq!(row(&session, l, 0, 0), Some(vec![R]));
    assert_eq!(row(&session, l, 0, 1), Some(vec![G]));

    // A whole number of turns changes nothing.
    let mut session = self::session(sprite);
    assert_eq!(session.rotate_range(&range, 360.0).unwrap(), None);
    assert_eq!(session.rotate_range(&range, 0.0).unwrap(), None);
    assert!(session.undo().is_none());
}

#[test]
fn cel_range_nonorthogonal_mixed_rotate_rejects_without_undo() {
    assert_eq!(turn_for(90.0).unwrap(), Some(Turn::Clockwise));
    assert_eq!(turn_for(450.0).unwrap(), Some(Turn::Clockwise));
    assert_eq!(turn_for(-270.0).unwrap(), Some(Turn::Clockwise));
    assert_eq!(turn_for(-180.0).unwrap(), Some(Turn::Half));
    assert_eq!(turn_for(720.0).unwrap(), None);
    for (degrees, text) in [(45.0, "45"), (-30.0, "-30"), (90.5, "90.5")] {
        assert_eq!(
            turn_for(degrees).unwrap_err().to_string(),
            format!("Invalid angle {text} specified to rotate the image")
        );
    }

    let mut sprite = sprite(1);
    let a = layer(&mut sprite, "A", 0);
    let far = layer(&mut sprite, "Far", 0);
    put(&mut sprite, a, 0, (0, 0), &[&[R, G]]);
    put(&mut sprite, far, 0, (i16::MIN, 0), &[&[B]]);
    select(&mut sprite, Mask::from_rect(rect(0, 0, 2, 1)), true);
    let before = sprite.clone();
    let mut session = session(sprite);

    // Normal cels reject 45 degrees exactly and record nothing.
    let error = session
        .rotate_range(&CelRange::of_layers([a]), 45.0)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Invalid angle 45 specified to rotate the image"
    );
    // The whole sprite goes through the same check before its command.
    let whole = turn_for(45.0).map(|turn| turn.map(SpriteCommand::Rotate));
    assert!(whole.is_err());
    assert_eq!(session.sprite(), &before);

    // A target whose turned position is out of range fails the whole
    // rotation before any cel or the selection changes.
    let error = session
        .rotate_range(&CelRange::of_frames([0]), 180.0)
        .unwrap_err();
    assert_eq!(error.to_string(), "the cel position is out of range");
    assert_eq!(session.sprite(), &before);
    assert_eq!(session.revision(), 0);
    assert!(session.undo().is_none());

    // Protected-only ranges report the documented message.
    let mut locked = before.clone();
    flag(&mut locked, a, LayerFlag::Editable, false);
    let mut session = self::session(locked.clone());
    let only = CelRange::of_layers([a]);
    for result in [
        session.rotate_range(&only, 90.0),
        session.flip_range(&only, Flip::Vertical, W),
    ] {
        assert_eq!(
            result.unwrap_err().to_string(),
            "All selected layers are locked"
        );
    }
    assert_eq!(session.sprite(), &locked);
}

#[test]
fn cel_range_mask_flip_rotate_uses_selection_and_skips_smart_objects() {
    let mut sprite = sprite(2);
    let g = sprite.add_layer(Layer::group("G"), 0).unwrap();
    let c = layer(&mut sprite, "C", 1);
    let d = layer(&mut sprite, "D", 1);
    let e = layer(&mut sprite, "E", 1);
    let hidden = layer(&mut sprite, "Hidden", 0);
    flag(&mut sprite, hidden, LayerFlag::Visible, false);
    for frame in 0..2 {
        for id in [c, d, hidden] {
            put(&mut sprite, id, frame, (0, 0), &[&[R, G, B, W]]);
        }
    }
    // Five targets, so a selection changed once per target would differ
    // from one change.
    put(&mut sprite, e, 0, (0, 0), &[&[R, G, B, W]]);
    // A non-rectangular selection: pixels 0, 1 and 3 of the row.
    let mask = Mask::from_rect(rect(0, 0, 2, 1)).union(&Mask::from_rect(rect(3, 0, 1, 1)));
    select(&mut sprite, mask.clone(), true);
    let before = sprite.clone();
    // The group has no selected child, so it expands to C, D and E.
    let range = CelRange::of_layers([g, hidden]);
    let targets = [(c, 0), (c, 1), (d, 0), (d, 1), (e, 0)];

    // With a shown selection only its pixels are mirrored, in every target,
    // and the selection is mirrored once. Pixel 1 lands on unselected pixel
    // 2, and pixel 1 is cleared.
    let mut session = session(sprite.clone());
    session.flip_range(&range, Flip::Horizontal, W).unwrap();
    assert_eq!(row(&session, c, 0, 0), Some(vec![W, CLEAR, G, R]));
    assert_eq!(row(&session, d, 1, 0), Some(vec![W, CLEAR, G, R]));
    assert_eq!(row(&session, hidden, 0, 0), Some(vec![R, G, B, W]));
    assert_matches_single(session.sprite(), &before, &targets, |s, layer, frame| {
        s.flip_cel(frame, layer, Flip::Horizontal, W).unwrap();
    });
    assert_one_step(&mut session, &before);

    // An explicit group with a selected child keeps to that child.
    let mut session = self::session(sprite.clone());
    session
        .flip_range(&CelRange::of_layers([g, c]), Flip::Horizontal, W)
        .unwrap();
    assert_eq!(row(&session, c, 0, 0), Some(vec![W, CLEAR, G, R]));
    assert_eq!(row(&session, d, 0, 0), Some(vec![R, G, B, W]));

    // Rotate turns whole range cels and the shown selection, like
    // LibreSprite's rotate over a range.
    let mut session = self::session(sprite.clone());
    session.rotate_range(&range, 180.0).unwrap();
    assert_eq!(origin(&session, c, 0), Some((4, 5)));
    assert_eq!(row(&session, c, 0, 0), Some(vec![W, B, G, R]));
    let turned = session.sprite().selection().mask.clone();
    assert_eq!(turned.bounds(), Some(rect(4, 5, 4, 1)));
    assert!(turned.contains(4, 5) && !turned.contains(5, 5));
    assert_eq!(row(&session, hidden, 1, 0), Some(vec![R, G, B, W]));
    assert_one_step(&mut session, &before);
}

#[test]
fn cel_range_full_canvas_flip_rotate_replays_each_undo_state() {
    let mut sprite = sprite(3);
    let a = layer(&mut sprite, "A", 0);
    let b = layer(&mut sprite, "B", 0);
    put(&mut sprite, a, 0, (1, 0), &[&[R, G, B], &[W, CLEAR, R]]);
    put(&mut sprite, a, 1, (6, 4), &[&[G, B]]);
    put(&mut sprite, b, 0, (0, 3), &[&[W], &[G]]);
    // B has a hole in frame 1 and a cel in frame 2.
    put(&mut sprite, b, 2, (2, 2), &[&[B]]);
    select(&mut sprite, Mask::from_rect(rect(0, 0, 3, 2)), false);
    let range = CelRange::of_frames([0, 1, 2]);
    let mut session = session(sprite.clone());

    let mut states = vec![sprite];
    let steps: [&dyn Fn(&mut Session); 4] = [
        &|s| {
            s.flip_range(&range, Flip::Horizontal, W).unwrap();
        },
        &|s| {
            s.rotate_range(&range, 90.0).unwrap();
        },
        &|s| {
            s.flip_range(&range, Flip::Vertical, W).unwrap();
        },
        &|s| {
            s.rotate_range(&range, -90.0).unwrap();
        },
    ];
    for step in steps {
        step(&mut session);
        assert!(session.sprite().cel(1, b).is_none(), "the hole stays empty");
        assert_ne!(session.sprite(), states.last().unwrap());
        states.push(session.sprite().clone());
    }
    // Worked by hand on the 8×6 canvas: A's 3×2 cel goes (1, 0) → (4, 0)
    // → (4, 4) → (4, -1) → (-1, 2) and its pixels come back unchanged; B's
    // pixel goes (2, 2) → (5, 2) → (3, 5) → (3, 0) → (0, 4).
    assert_eq!(origin(&session, a, 0), Some((-1, 2)));
    assert_eq!(row(&session, a, 0, 0), Some(vec![R, G, B]));
    assert_eq!(row(&session, a, 0, 1), Some(vec![W, CLEAR, R]));
    assert_eq!(origin(&session, b, 2), Some((0, 4)));

    for state in states.iter().rev().skip(1) {
        session.undo().unwrap();
        assert_eq!(session.sprite(), state);
    }
    assert!(session.undo().is_none());
    for state in states.iter().skip(1) {
        session.redo().unwrap();
        assert_eq!(session.sprite(), state);
    }

    // The whole sprite runs the same sequence through its own commands,
    // which turn the canvas too. Turning right, flipping vertically and
    // turning left is a horizontal flip, so the cels come back.
    let start = states[0].clone();
    let mut session = self::session(start.clone());
    let mut states = vec![start.clone()];
    for command in [
        SpriteCommand::Flip(Flip::Horizontal),
        SpriteCommand::Rotate(turn_for(90.0).unwrap().unwrap()),
        SpriteCommand::Flip(Flip::Vertical),
        SpriteCommand::Rotate(turn_for(-90.0).unwrap().unwrap()),
    ] {
        session.edit_sprite(command).unwrap().unwrap();
        assert!(session.sprite().cel(1, b).is_none(), "the hole stays empty");
        states.push(session.sprite().clone());
    }
    assert_eq!((states[2].width, states[2].height), (6, 8));
    for (layer, frame) in [(a, 0), (a, 1), (b, 0), (b, 2)] {
        assert_eq!(session.sprite().cel(frame, layer), start.cel(frame, layer));
    }
    for state in states.iter().rev().skip(1) {
        session.undo().unwrap();
        assert_eq!(session.sprite(), state);
    }
    for state in states.iter().skip(1) {
        session.redo().unwrap();
        assert_eq!(session.sprite(), state);
    }
}
