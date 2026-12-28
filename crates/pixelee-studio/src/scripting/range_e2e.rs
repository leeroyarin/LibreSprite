// SPDX-License-Identifier: GPL-2.0-only

//! Scripted end-to-end parity for multi-cel editing (C12): the MC12
//! scenarios in docs/migration/import-own.md, driven through `app.range`
//! on a studio document. Each scripted edit is compared with the editor
//! command it stands for, and each script run is one undo step (see the
//! C12 decisions).

use super::*;
use pixelee_core::rotate::Flip;
use pixelee_core::smart_object::FrameTransform;
use pixelee_core::{
    Cel, CelData, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Rgba, Selection,
    SmartObject, Tag, TagDirection, TileEntry, Tilemap, Tileset,
};
use pixelee_editor::Session;
use pixelee_editor::commands::select::SelectCommand;
use std::fs;
use tempfile::TempDir;

const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];
const BLACK: Rgba = [0, 0, 0, 255];

/// A folder holding `obj.ase`, a 4×2 Smart Object source with four
/// frames tagged Idle (1–2) and Attack (3–4), every pixel distinct.
fn folder() -> (TempDir, Sprite) {
    let dir = tempfile::tempdir().unwrap();
    let mut source = Sprite::empty(4, 2, Depth::Rgba).unwrap();
    for _ in 0..4 {
        source.append_frame(100).unwrap();
    }
    let art = source.add_layer(Layer::image("Art"), 0).unwrap();
    for frame in 0..4u8 {
        let mut image = Image::blank(4, 2, Depth::Rgba, 0).unwrap();
        for y in 0..2u8 {
            for x in 0..4u8 {
                let pixel = [20 + 50 * x, 30 + 100 * y, 40 * frame, 255];
                image.set_pixel(x.into(), y.into(), &pixel);
            }
        }
        source
            .set_cel(frame.into(), art, Cel::image(image))
            .unwrap();
    }
    for (name, from, to) in [("Idle", 0, 1), ("Attack", 2, 3)] {
        let tag = Tag::new(name, from, to, TagDirection::Forward, 0, [0; 3]).unwrap();
        source.add_tag(tag).unwrap();
    }
    Project::new(source.clone())
        .save(&dir.path().join("obj.ase"))
        .unwrap();
    (dir, source)
}

fn host(width: u16, height: u16, frames: u16) -> Sprite {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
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

/// A `w`×`h` cel at (`x`, `y`) whose pixels differ by `seed` and position.
fn put(
    sprite: &mut Sprite,
    layer: LayerId,
    frame: u16,
    at: (i16, i16),
    size: (u16, u16),
    seed: u8,
) {
    let mut image = Image::blank(size.0, size.1, Depth::Rgba, 0).unwrap();
    for v in 0..size.1 {
        for u in 0..size.0 {
            image.set_pixel(u, v, &[seed, (20 * u + 10) as u8, (20 * v + 10) as u8, 255]);
        }
    }
    let mut cel = Cel::image(image);
    (cel.x, cel.y) = at;
    sprite.set_cel(frame, layer, cel).unwrap();
}

fn link(sprite: &mut Sprite, layer: LayerId, frame: u16, to: u16) {
    let mut cel = sprite.cel(to, layer).unwrap().clone();
    cel.data = CelData::Link(to);
    sprite.set_cel(frame, layer, cel).unwrap();
}

/// A Smart Object linked to `obj.ase` at `position`, every frame baked.
fn smart(
    sprite: &mut Sprite,
    source: &Sprite,
    name: &str,
    position: (f64, f64),
    states: &str,
    level: u16,
) -> LayerId {
    let mut object = SmartObject::new("obj.ase");
    let mut transform = object.transform();
    transform.frame.position = position;
    object.set_transform(transform).unwrap();
    if !states.is_empty() {
        object.set_animation_states_for(states, source).unwrap();
    }
    let layer = sprite
        .add_layer(Layer::smart_object(name, object), level)
        .unwrap();
    sprite.sync_smart_object_timeline(layer, source).unwrap();
    layer
}

fn data(sprite: &Sprite, layer: LayerId) -> SmartObject {
    sprite
        .layer(layer)
        .unwrap()
        .smart_object_data()
        .unwrap()
        .clone()
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn open(sprite: &Sprite, active: LayerId, frame: u16, range: Option<CelRange>) -> Document {
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_layer(active);
    document.set_frame(frame);
    document.set_range(range);
    document
}

fn session(sprite: &Sprite) -> Session {
    Session::new(Project::new(sprite.clone()))
}

/// Runs `body` as a script on `document`, as if the document were saved as
/// `host.ase` in `dir`.
fn script(document: &mut Document, dir: &Path, body: &str) -> Result<Option<Edit>> {
    let path = dir.join("edit.js");
    fs::write(&path, body).unwrap();
    run(
        &path,
        Some(&dir.join("host.ase")),
        Some(document),
        false,
        BTreeMap::new(),
    )
}

fn sources<'a>(cache: &'a mut SourceCache, dir: &'a Path) -> Sources<'a> {
    Sources {
        cache,
        files: &NativeFiles,
        host_folder: Some(dir),
    }
}

fn renders(sprite: &Sprite) -> Vec<Image> {
    (0..sprite.frames().len() as u16)
        .map(|frame| sprite.render(frame, None, false).unwrap())
        .collect()
}

/// Undoes each script run back to `steps[0]`, then redoes them, comparing
/// the rendered frames and the documents at each step. `steps` holds the
/// document before each run, oldest first.
fn assert_history(document: &mut Document, steps: &[Sprite]) {
    let last = document.sprite().clone();
    let mut states: Vec<&Sprite> = steps.iter().collect();
    states.push(&last);
    for at in (0..states.len() - 1).rev() {
        assert!(document.undo().is_some(), "undo to step {at}");
        assert_eq!(renders(document.sprite()), renders(states[at]));
        assert_eq!(document.sprite(), states[at]);
    }
    assert!(document.undo().is_none(), "one undo step per script run");
    for &state in &states[1..] {
        assert!(document.redo().is_some());
        assert_eq!(renders(document.sprite()), renders(state));
        assert_eq!(document.sprite(), state);
    }
    assert!(document.redo().is_none());
}

fn cel_at(sprite: &Sprite, frame: u16, layer: LayerId) -> Option<(i16, i16, Image)> {
    let cel = sprite.cel(frame, layer)?;
    Some((cel.x, cel.y, sprite.image(frame, layer)?.clone()))
}

fn pixel(sprite: &Sprite, frame: u16, layer: LayerId, (u, v): (u16, u16)) -> Rgba {
    sprite
        .image(frame, layer)
        .unwrap()
        .pixel(u, v)
        .unwrap()
        .try_into()
        .unwrap()
}

/// Two 4×4 image layers A and B and a locked layer K over three frames on
/// an 8×8 canvas, every cel at (1, 1), with cel pixels (0..3, 0..3)
/// selected.
fn simple() -> (Sprite, [LayerId; 3]) {
    let mut sprite = host(8, 8, 3);
    let a = layer(&mut sprite, "A", 0);
    let b = layer(&mut sprite, "B", 0);
    let k = layer(&mut sprite, "K", 0);
    flag(&mut sprite, k, LayerFlag::Editable, false);
    for frame in 0..3 {
        for (seed, id) in [(40, a), (80, b), (120, k)] {
            put(&mut sprite, id, frame, (1, 1), (4, 4), seed + frame as u8);
        }
    }
    sprite.set_selection(Selection {
        mask: Mask::from_rect(rect(1, 1, 3, 3)),
        visible: true,
    });
    (sprite, [a, b, k])
}

#[test]
fn cel_range_script_api_covers_ranges_commands_and_undo() {
    let (dir, _) = folder();
    let (sprite, [a, b, k]) = simple();
    let range = CelRange::of_cels([a, b, k], [1, 2]);
    let targets = [(a, 1), (a, 2), (b, 1), (b, 2)];
    let untouched = [(a, 0), (b, 0), (k, 0), (k, 1), (k, 2)];

    // Each command, run alone over the cels range, matches the editor's
    // range command on the same document, as one undo step.
    type Direct = fn(&mut Session, &CelRange, LayerId) -> pixelee_codecs::Result<()>;
    let cases: [(&str, Direct); 8] = [
        ("app.range.move(2, 1)", |s, r, a| {
            s.move_range(r, Some(a), 1, 2, 1, None).map(drop)
        }),
        ("app.range.cut()", |s, r, _| s.cut_range(r, BLACK).map(drop)),
        (
            "app.range.fill(app.pixelColor.rgba(255, 0, 0))",
            |s, r, _| s.fill_range(r, RED).map(drop),
        ),
        (
            "app.range.stroke(app.pixelColor.rgba(255, 0, 0))",
            |s, r, _| s.stroke_range(r, RED).map(drop),
        ),
        ("app.range.shift(1, 0)", |s, r, _| {
            s.shift_range(r, 1, 0).map(drop)
        }),
        ("app.range.flip('horizontal')", |s, r, _| {
            s.flip_range(r, Flip::Horizontal, BLACK).map(drop)
        }),
        ("app.range.rotate(90)", |s, r, _| {
            s.rotate_range(r, 90.0).map(drop)
        }),
        ("app.range.clearCels()", |s, r, _| {
            s.clear_range(r, BLACK).map(drop)
        }),
    ];
    for (body, direct) in cases {
        let mut document = open(&sprite, a, 1, Some(range.clone()));
        let source = format!("if (!{body}) throw new Error('no change');");
        assert!(
            script(&mut document, dir.path(), &source)
                .unwrap()
                .is_some()
        );
        let mut session = session(&sprite);
        direct(&mut session, &range, a).unwrap();
        assert_eq!(document.sprite(), session.sprite(), "{body}");
        for (layer, frame) in untouched {
            assert_eq!(
                cel_at(document.sprite(), frame, layer),
                cel_at(&sprite, frame, layer),
                "{body}"
            );
        }
        assert_history(&mut document, std::slice::from_ref(&sprite));
    }

    // Results worked by hand.
    let mut document = open(&sprite, a, 1, Some(range.clone()));
    script(&mut document, dir.path(), "app.range.move(2, 1);").unwrap();
    for (layer, frame) in targets {
        let (x, y, _) = cel_at(document.sprite(), frame, layer).unwrap();
        assert_eq!((x, y), (3, 2));
    }
    let mut document = open(&sprite, a, 1, Some(range.clone()));
    let red = "app.pixelColor.rgba(255, 0, 0)";
    script(
        &mut document,
        dir.path(),
        &format!("app.range.stroke({red});"),
    )
    .unwrap();
    for (layer, frame) in targets {
        // The edge of the selected 3×3 turns red; its centre and the column
        // outside it keep their colours.
        let out = document.sprite();
        assert_eq!(pixel(out, frame, layer, (0, 0)), RED);
        assert_eq!(pixel(out, frame, layer, (2, 1)), RED);
        for at in [(1, 1), (3, 3)] {
            assert_eq!(
                pixel(out, frame, layer, at),
                pixel(&sprite, frame, layer, at)
            );
        }
    }
    let mut document = open(&sprite, a, 1, Some(range.clone()));
    script(&mut document, dir.path(), "app.range.cut();").unwrap();
    for (layer, frame) in targets {
        assert!(document.sprite().cel(frame, layer).is_none());
    }

    // Replay: a pencil stroke on the active cel lands on every pixel target
    // of the range at the same canvas points.
    let mut document = open(&sprite, a, 1, Some(range.clone()));
    let blue = "app.pixelColor.rgba(0, 0, 255)";
    let body = format!("app.range.paint([[1, 1], [3, 1]], {blue});");
    script(&mut document, dir.path(), &body).unwrap();
    for (layer, frame) in targets {
        for u in 0..3 {
            assert_eq!(pixel(document.sprite(), frame, layer, (u, 0)), BLUE);
        }
        let below = pixel(&sprite, frame, layer, (0, 1));
        assert_eq!(pixel(document.sprite(), frame, layer, (0, 1)), below);
    }
    for (layer, frame) in untouched {
        assert_eq!(
            cel_at(document.sprite(), frame, layer),
            cel_at(&sprite, frame, layer)
        );
    }
    assert_history(&mut document, std::slice::from_ref(&sprite));

    // A command that changes nothing returns false and adds no step.
    let mut document = open(&sprite, a, 1, Some(range.clone()));
    let body = "if (app.range.shift(0, 0) !== false) throw new Error('changed');";
    assert!(script(&mut document, dir.path(), body).unwrap().is_none());
    assert!(document.undo().is_none());

    // A range stroke paints the range's cels whatever the active layer, as
    // the editor's replay does, even when the active layer is locked.
    let narrow = CelRange::of_cels([a], [1]);
    let body = format!("app.range.paint([[2, 2]], {blue});");
    let mut on_k = open(&sprite, k, 1, Some(narrow.clone()));
    script(&mut on_k, dir.path(), &body).unwrap();
    let mut direct = open(&sprite, k, 1, Some(narrow));
    let mut pencil = pixelee_editor::tools::Brush::pencil();
    direct.press(&mut pencil, (2, 2), BLUE).unwrap();
    direct.release(&mut pencil, BLUE).unwrap();
    assert_eq!(on_k.sprite(), direct.sprite());
    assert_eq!(pixel(on_k.sprite(), 1, a, (1, 1)), BLUE);

    // Cut fills a background layer's cels with the given color, black by
    // default.
    let mut backed = sprite.clone();
    flag(&mut backed, a, LayerFlag::Background, true);
    for (body, color) in [
        ("app.range.cut();", BLACK),
        ("app.range.cut(app.pixelColor.rgba(0, 255, 0));", GREEN),
    ] {
        let mut document = open(&backed, a, 1, Some(CelRange::of_cels([a], [1])));
        script(&mut document, dir.path(), body).unwrap();
        assert_eq!(pixel(document.sprite(), 1, a, (0, 0)), color, "{body}");
    }

    // Commands and range changes in one script are one undo step, and each
    // command sees the previous one's result.
    let mut document = open(&sprite, a, 1, None);
    script(
        &mut document,
        dir.path(),
        r#"
        if (app.range.type !== "empty") throw new Error(app.range.type);
        app.range.selectCels([0, 1, 2], [1, 2]);
        app.range.move(2, 1);
        app.range.selectLayers([0]);
        app.range.flip("vertical");
        app.range.selectFrames([0]);
        app.range.rotate(180);
        "#,
    )
    .unwrap();
    let mut session = session(&sprite);
    session.move_range(&range, Some(a), 1, 2, 1, None).unwrap();
    let column = CelRange::of_layers([a]);
    session.flip_range(&column, Flip::Vertical, BLACK).unwrap();
    session
        .rotate_range(&CelRange::of_frames([0]), 180.0)
        .unwrap();
    assert_eq!(document.sprite(), session.sprite());
    assert_history(&mut document, std::slice::from_ref(&sprite));

    // A locked-only range, or an angle off the quarter turns over pixel
    // cels, fails the whole run and leaves the document and history alone.
    let mut document = open(&sprite, a, 1, Some(CelRange::of_layers([k])));
    let body = "app.range.selectLayers([1]); app.range.fill(1); app.range.selectLayers([2]); app.range.flip('horizontal');";
    let error = script(&mut document, dir.path(), body).unwrap_err();
    assert!(error.to_string().contains("All selected layers are locked"));
    let body = "app.range.selectLayers([0]); app.range.fill(1); app.range.rotate(45);";
    assert!(script(&mut document, dir.path(), body).is_err());
    assert_eq!(document.sprite(), &sprite);
    assert!(document.undo().is_none());
}

/// Bg (background), N (normal), L (frame 1 linked to 0), H (hidden), K
/// (locked), R (reference), T (tilemap), S (Smart Object) and
/// G { G2 { N2 } } over three frames.
struct Mixed {
    sprite: Sprite,
    layers: [LayerId; 10],
}

const BG: usize = 0;
const N: usize = 1;
const L: usize = 2;
const H: usize = 3;
const K: usize = 4;
const R: usize = 5;
const T: usize = 6;
const S: usize = 7;
const G: usize = 8;
const N2: usize = 9;

fn mixed(source: &Sprite) -> Mixed {
    let mut sprite = host(16, 12, 3);
    let bg = layer(&mut sprite, "Bg", 0);
    flag(&mut sprite, bg, LayerFlag::Background, true);
    let n = layer(&mut sprite, "N", 0);
    let l = layer(&mut sprite, "L", 0);
    let h = layer(&mut sprite, "H", 0);
    flag(&mut sprite, h, LayerFlag::Visible, false);
    let k = layer(&mut sprite, "K", 0);
    flag(&mut sprite, k, LayerFlag::Editable, false);
    let r = layer(&mut sprite, "R", 0);
    flag(&mut sprite, r, LayerFlag::Reference, true);
    let mut tileset = Tileset::new(0, "Tiles", 2, 2, Depth::Rgba).unwrap();
    let tile = Image::from_bytes(2, 2, Depth::Rgba, [RED, GREEN, BLUE, WHITE].concat()).unwrap();
    tileset.push_tile(tile).unwrap();
    let index = sprite.add_tileset(tileset).unwrap() as u32;
    let t = sprite.add_layer(Layer::tilemap("T", index), 0).unwrap();
    let s = smart(&mut sprite, source, "S", (9.0, 1.0), "", 0);
    let g = sprite.add_layer(Layer::group("G"), 0).unwrap();
    sprite.add_layer(Layer::group("G2"), 1).unwrap();
    let n2 = layer(&mut sprite, "N2", 2);
    for frame in 0..3u16 {
        put(&mut sprite, bg, frame, (0, 0), (16, 12), 5 + frame as u8);
        for (seed, id) in [(40, n), (60, h), (70, k), (90, r), (110, n2)] {
            let at = (1 + frame as i16, 2);
            put(&mut sprite, id, frame, at, (3, 3), seed + frame as u8);
        }
        let map = Tilemap::new(2, 1, vec![TileEntry::new(1, false, false, false); 2]).unwrap();
        let mut cel = Cel::tilemap(map);
        (cel.x, cel.y) = (2, 8);
        sprite.set_cel(frame, t, cel).unwrap();
    }
    put(&mut sprite, l, 0, (5, 5), (2, 2), 30);
    link(&mut sprite, l, 1, 0);
    put(&mut sprite, l, 2, (6, 6), (2, 2), 35);
    Mixed {
        sprite,
        layers: [bg, n, l, h, k, r, t, s, g, n2],
    }
}

#[test]
fn cel_range_e2e_mixed_scene_matches_rendered_pixels_and_history() {
    let (dir, source) = folder();
    let Mixed { sprite, layers } = mixed(&source);
    let id = |index: usize| layers[index];
    let number = |index: usize| {
        let position = sprite
            .layers()
            .iter()
            .position(|layer| layer.id() == id(index));
        position.unwrap().to_string()
    };
    let numbers = |list: &[usize]| {
        list.iter()
            .map(|&i| number(i))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let all = [BG, N, L, H, K, R, T, S, N2];

    // Each scope: a cels range, a layers range through the nested groups,
    // and a frames range. Two runs each: a move, then a flip and a half
    // turn, each matching the editor's commands and undoing and redoing as
    // one step, compared on rendered pixels.
    let scopes = [
        (
            format!("app.range.selectCels([{}], [0, 1]);", numbers(&all)),
            CelRange::of_cels(all.map(id), [0, 1]),
        ),
        (
            format!("app.range.selectLayers([{}]);", numbers(&[G, L, S, T])),
            CelRange::of_layers([G, L, S, T].map(id)),
        ),
        (
            "app.range.selectFrames([1, 2]);".to_owned(),
            CelRange::of_frames([1, 2]),
        ),
    ];
    for (select, range) in scopes {
        let mut document = open(&sprite, id(N), 0, None);
        script(
            &mut document,
            dir.path(),
            &format!("{select} app.range.move(1, 1);"),
        )
        .unwrap();
        let moved = document.sprite().clone();
        let white = "app.pixelColor.rgba(255, 255, 255)";
        let body =
            format!("{select} app.range.flip('horizontal', {white}); app.range.rotate(180);");
        script(&mut document, dir.path(), &body).unwrap();

        let mut session = session(&sprite);
        session
            .move_range(&range, Some(id(N)), 0, 1, 1, None)
            .unwrap();
        assert_eq!(&moved, session.sprite(), "{select}");
        let mut cache = SourceCache::new();
        let flip = Flip::Horizontal;
        let from = sources(&mut cache, dir.path());
        session
            .flip_range_with_sources(&range, flip, WHITE, from)
            .unwrap();
        let from = sources(&mut cache, dir.path());
        session
            .rotate_range_with_sources(&range, 180.0, from)
            .unwrap();
        assert_eq!(document.sprite(), session.sprite(), "{select}");
        assert_eq!(renders(document.sprite()), renders(session.sprite()));

        // Hidden and locked layers keep their cels, a reference layer moves
        // but keeps its pixels, frames outside the range keep everything,
        // the linked pair stays linked, and the Smart Object turned in the
        // range's frames.
        let out = document.sprite();
        for frame in 0..3 {
            for index in [H, K] {
                let (after, before) = (
                    cel_at(out, frame, id(index)),
                    cel_at(&sprite, frame, id(index)),
                );
                assert_eq!(after, before, "{select}");
            }
            assert_eq!(out.image(frame, id(R)), sprite.image(frame, id(R)));
        }
        // Linked frames share one cel, so frame 0 follows frame 1.
        assert_eq!(out.cel(1, id(L)).unwrap().data, CelData::Link(0));
        assert_eq!(cel_at(out, 1, id(L)), cel_at(out, 0, id(L)));
        let frames = range.frames_in(&sprite);
        for frame in (0..3).filter(|frame| !frames.contains(frame)) {
            for index in all.into_iter().filter(|&index| index != L) {
                assert_eq!(
                    cel_at(out, frame, id(index)),
                    cel_at(&sprite, frame, id(index))
                );
            }
            assert_eq!(out.tilemap(frame, id(T)), sprite.tilemap(frame, id(T)));
        }
        let (before, after) = (data(&sprite, id(S)), data(out, id(S)));
        for &frame in &frames {
            assert_ne!(after.frame_transform(frame), before.frame_transform(frame));
        }
        assert_history(&mut document, &[sprite.clone(), moved]);
    }
}

#[test]
fn cel_range_e2e_frames_keep_unselected_and_cleared_slots() {
    let (dir, source) = folder();
    let mut sprite = host(16, 12, 4);
    let n = layer(&mut sprite, "N", 0);
    let l = layer(&mut sprite, "L", 0);
    for frame in 0..4 {
        put(&mut sprite, n, frame, (1, 1), (3, 2), 40 + frame as u8);
    }
    // L's frames 1 and 3 show frame 0's pixels; frame 1 is selected below,
    // frames 0 and 3 are not.
    put(&mut sprite, l, 0, (2, 6), (2, 2), 70);
    link(&mut sprite, l, 1, 0);
    put(&mut sprite, l, 2, (2, 6), (2, 2), 75);
    link(&mut sprite, l, 3, 0);
    let s = smart(&mut sprite, &source, "S", (8.0, 2.0), "", 0);
    // The Smart Object's frame 1 was cleared. A range Cut skips Smart
    // Objects, so the fixture clears it as the Timeline's Clear Cel does.
    sprite.clear_timeline_cel((1, s), None).unwrap();
    let cleared = sprite.clone();

    // Move and turn frames 1-2.
    let edit = "app.range.selectFrames([1, 2]); app.range.move(2, 0); app.range.flip('vertical'); app.range.rotate(90);";
    let mut document = open(&sprite, n, 1, None);
    script(&mut document, dir.path(), edit).unwrap();
    let out = document.sprite().clone();

    let mut session = session(&cleared);
    let mut cache = SourceCache::new();
    let range = CelRange::of_frames([1, 2]);
    session.move_range(&range, Some(n), 1, 2, 0, None).unwrap();
    let from = sources(&mut cache, dir.path());
    session
        .flip_range_with_sources(&range, Flip::Vertical, BLACK, from)
        .unwrap();
    let from = sources(&mut cache, dir.path());
    session
        .rotate_range_with_sources(&range, 90.0, from)
        .unwrap();
    assert_eq!(&out, session.sprite());

    // Independent neighbours keep their cels. Linked neighbours share the
    // selected frame's cel, so L's frames 0 and 3 follow frame 1 and stay
    // linked. The selected frames changed and the cleared slot stays empty.
    for frame in [0, 3] {
        for id in [n, s] {
            assert_eq!(cel_at(&out, frame, id), cel_at(&sprite, frame, id));
        }
    }
    for frame in [1, 3] {
        assert_eq!(out.cel(frame, l).unwrap().data, CelData::Link(0));
        assert_eq!(cel_at(&out, frame, l), cel_at(&out, 0, l));
    }
    assert_ne!(cel_at(&out, 0, l), cel_at(&sprite, 0, l));
    for frame in [1, 2] {
        assert_ne!(cel_at(&out, frame, n), cel_at(&sprite, frame, n));
        assert_ne!(cel_at(&out, frame, l), cel_at(&sprite, frame, l));
    }
    assert!(out.cel(2, s).is_some());
    assert!(out.cel(1, s).is_none());

    // Mapping the timeline again, saving and reopening, and transforming
    // every frame all keep the cleared slot empty.
    let mut mapped = out.clone();
    mapped.sync_smart_object_timeline(s, &source).unwrap();
    assert!(mapped.cel(1, s).is_none());
    let path = dir.path().join("host.ase");
    Project::new(out.clone()).save(&path).unwrap();
    let reopened = Project::open(&path).unwrap().sprite;
    assert!(reopened.cel(1, s).is_none());
    assert_eq!(renders(&reopened), renders(&out));
    let mut again = open(&reopened, n, 1, None);
    let all = "app.range.selectFrames([0, 1, 2, 3]); app.range.flip('horizontal'); app.range.rotate(-90);";
    script(&mut again, dir.path(), all).unwrap();
    assert!(again.sprite().cel(1, s).is_none());

    assert_history(&mut document, std::slice::from_ref(&sprite));
}

#[test]
fn cel_range_e2e_tag_states_and_sheet_export_round_trip() {
    let (dir, source) = folder();
    let mut sprite = host(16, 8, 4);
    // Two tagged objects, each with its own per-frame base.
    let idle = smart(&mut sprite, &source, "Idle", (1.0, 1.0), "1=Idle", 0);
    let attack = smart(
        &mut sprite,
        &source,
        "Attack",
        (8.0, 4.0),
        "1=Attack;3=Idle",
        0,
    );
    for (layer, frame, position) in [(idle, 2, (2.0, 3.0)), (attack, 1, (9.0, 2.0))] {
        sprite
            .edit_layer(layer, |info| {
                let object = info.smart_object_data_mut().unwrap();
                let base = FrameTransform {
                    position,
                    ..FrameTransform::default()
                };
                object.set_frame_override(frame, Some(base)).unwrap();
            })
            .unwrap();
        sprite.sync_smart_object_timeline(layer, &source).unwrap();
    }

    let mut document = open(&sprite, idle, 0, None);
    script(
        &mut document,
        dir.path(),
        r#"
        app.range.selectCels([0, 1], [1, 2]);
        app.range.move(1, 0);
        app.range.transform({ flipH: true, scaleY: 2 });
        app.range.selectCels([1], [3]);
        app.range.rotate(90);
        "#,
    )
    .unwrap();
    let out = document.sprite().clone();
    let mut session = session(&sprite);
    let mut cache = SourceCache::new();
    let range = CelRange::of_cels([idle, attack], [1, 2]);
    session
        .move_range(&range, Some(idle), 0, 1, 0, None)
        .unwrap();
    let fields = TransformFields {
        flip_h: Some(true),
        scale_y: Some(2.0),
        ..TransformFields::default()
    };
    let from = sources(&mut cache, dir.path());
    let scope = TransformScope::Range(&range);
    session
        .transform_smart_objects(scope, SmartTransform::Fields(fields), from)
        .unwrap();
    let from = sources(&mut cache, dir.path());
    let last = CelRange::of_cels([attack], [3]);
    session
        .rotate_range_with_sources(&last, 90.0, from)
        .unwrap();
    assert_eq!(&out, session.sprite());

    // Each object's edited frames moved from their own base, the other
    // frames kept theirs, and the tag states stayed.
    for (layer, states) in [(idle, "1=Idle"), (attack, "1=Attack;3=Idle")] {
        let (before, after) = (data(&sprite, layer), data(&out, layer));
        assert_eq!(after.animation_states(), states);
        for frame in [1, 2] {
            let from = before.frame_transform(frame).frame;
            let to = after.frame_transform(frame).frame;
            assert_eq!(to.position, (from.position.0 + 1.0, from.position.1));
            assert!(to.flip_h);
            assert_eq!(to.scale.1, 2.0);
        }
        assert_eq!(after.frame_transform(0), before.frame_transform(0));
    }
    let idle_last = data(&out, idle).frame_transform(3);
    assert_eq!(idle_last, data(&sprite, idle).frame_transform(3));
    assert_eq!(data(&out, attack).frame_transform(3).frame.angle, 90.0);

    // Saved and reopened, the baked cels, property maps and tag states stay.
    let path = dir.path().join("host.ase");
    Project::new(out.clone()).save(&path).unwrap();
    let reopened = Project::open(&path).unwrap().sprite;
    for layer in [idle, attack] {
        let (saved, back) = (data(&out, layer), data(&reopened, layer));
        assert_eq!(back.animation_states(), saved.animation_states());
        assert_eq!(back.frame_overrides(), saved.frame_overrides());
        assert_eq!(back.transform(), saved.transform());
        for frame in 0..4 {
            assert_eq!(cel_at(&reopened, frame, layer), cel_at(&out, frame, layer));
        }
    }

    // A horizontal sheet of the reopened document holds each frame.
    let sheet = dir.path().join("sheet.png");
    let input = crate::atlas::Input {
        path: &path,
        sprite: &reopened,
        layer: None,
        frames: (0, 3),
        tag: None,
        slice: None,
    };
    let options = crate::atlas::Options {
        image: Some(sheet.clone()),
        layout: crate::atlas::Layout::Horizontal,
        ..crate::atlas::Options::default()
    };
    crate::atlas::export(&[input], &options).unwrap();
    let image = Project::open(&sheet)
        .unwrap()
        .sprite
        .render(0, None, false)
        .unwrap();
    assert_eq!((image.width(), image.height()), (64, 8));
    for (frame, render) in renders(&out).iter().enumerate() {
        for y in 0..8 {
            for x in 0..16 {
                let at = 16 * frame as u16 + x;
                assert_eq!(
                    image.pixel(at, y),
                    render.pixel(x, y),
                    "frame {frame} at ({x}, {y})"
                );
            }
        }
    }
    assert_history(&mut document, std::slice::from_ref(&sprite));
}

#[test]
fn cel_range_e2e_walk_cycle_and_batch_frame_polish() {
    let (dir, _) = folder();
    // A walk cycle on a 24×16 canvas: Body, a 4×6 figure whose colours
    // change per frame, steps 2 pixels right each frame over Shadow, a 6×1
    // bar.
    let mut sprite = host(24, 16, 4);
    let shadow = layer(&mut sprite, "Shadow", 0);
    let body = layer(&mut sprite, "Body", 0);
    for frame in 0..4u16 {
        let step = 2 * frame as i16;
        put(
            &mut sprite,
            body,
            frame,
            (4 + step, 4),
            (4, 6),
            50 + 30 * frame as u8,
        );
        put(&mut sprite, shadow, frame, (3 + step, 10), (6, 1), 10);
    }

    // Reposition: frames 2-3 of both layers move back and up a pixel, then
    // the whole cycle is mirrored to face left.
    let mut document = open(&sprite, body, 0, None);
    script(
        &mut document,
        dir.path(),
        r#"
        app.range.selectCels([0, 1], [2, 3]);
        app.range.move(-1, -1);
        app.range.selectLayers([0, 1]);
        app.range.flip("horizontal");
        "#,
    )
    .unwrap();
    let walked = document.sprite().clone();
    for frame in 0..4u16 {
        let back = i16::from(frame >= 2);
        let (x, y, image) = cel_at(&walked, frame, body).unwrap();
        let (bx, by, original) = cel_at(&sprite, frame, body).unwrap();
        // Mirrored across the 24-pixel canvas: x' = 24 - (x + width).
        assert_eq!((x, y), (24 - (bx - back + 4), by - back));
        for v in 0..6 {
            for u in 0..4 {
                assert_eq!(image.pixel(u, v), original.pixel(3 - u, v));
            }
        }
        let (sx, sy, _) = cel_at(&walked, frame, shadow).unwrap();
        let (ox, oy, _) = cel_at(&sprite, frame, shadow).unwrap();
        assert_eq!((sx, sy), (24 - (ox - back + 6), oy - back));
    }

    // Batch polish over every frame: the body's row 4 turns white, the
    // shadow rows turn black, and the body's pixels in rows 5-9 shift a
    // column within the selection, which stays shown.
    script(
        &mut document,
        dir.path(),
        r#"
        const s = app.activeSprite.selection;
        s.select(0, 4, 24, 1);
        app.range.selectLayers([1]);
        app.range.fill(app.pixelColor.rgba(255, 255, 255));
        s.select(0, 9, 24, 2);
        app.range.selectLayers([0]);
        app.range.fill(app.pixelColor.rgba(0, 0, 0));
        s.select(0, 5, 24, 5);
        app.range.selectLayers([1]);
        app.range.shift(1, 0);
        "#,
    )
    .unwrap();
    let out = document.sprite().clone();
    let mut session = session(&walked);
    for (area, layer, change) in [
        (rect(0, 4, 24, 1), body, 0),
        (rect(0, 9, 24, 2), shadow, 1),
        (rect(0, 5, 24, 5), body, 2),
    ] {
        session
            .select(SelectCommand::Set(Mask::from_rect(area)))
            .unwrap();
        let range = CelRange::of_layers([layer]);
        match change {
            0 => session.fill_range(&range, WHITE),
            1 => session.fill_range(&range, BLACK),
            _ => session.shift_range(&range, 1, 0),
        }
        .unwrap();
    }
    assert_eq!(&out, session.sprite());
    let selection = out.selection().active().and_then(Mask::bounds);
    assert_eq!(selection, Some(rect(0, 5, 24, 5)));
    for frame in 0..4u16 {
        let (_, y, _) = cel_at(&out, frame, body).unwrap();
        let row = u16::try_from(4 - y).unwrap();
        for u in 0..4 {
            assert_eq!(pixel(&out, frame, body, (u, row)), WHITE);
        }
        for u in 0..6 {
            assert_eq!(pixel(&out, frame, shadow, (u, 0)), BLACK);
        }
    }

    // Saved and reopened, the polished cycle renders the same.
    let path = dir.path().join("walk.ase");
    Project::new(out.clone()).save(&path).unwrap();
    assert_eq!(
        renders(&Project::open(&path).unwrap().sprite),
        renders(&out)
    );
    assert_history(&mut document, &[sprite.clone(), walked]);
}

#[cfg(feature = "desktop")]
#[test]
fn cel_range_e2e_live_preview_cancel_matches_committed_scene() {
    use pixelee_core::{PreviewPass, PreviewScope, RenderPreviews};
    use pixelee_ui::canvas_handles::{Context, Handle, HandleDrag, REFINE_DELAY};
    use std::time::{Duration, Instant};

    let (dir, source) = folder();
    let mut sprite = host(20, 14, 2);
    let n = layer(&mut sprite, "N", 0);
    for frame in 0..2 {
        put(&mut sprite, n, frame, (0, 0), (2, 2), 40);
    }
    let a = smart(&mut sprite, &source, "A", (3.0, 3.0), "", 0);
    let b = smart(&mut sprite, &source, "B", (12.0, 8.0), "", 0);
    let range = CelRange::of_layers([a, b]);
    let context = Context {
        move_tool: true,
        read_only: false,
        timeline_visible: true,
    };
    let pivot = data(&sprite, a).frame_transform(0).pivot_point((4, 2));
    let around = |(dx, dy): (f64, f64)| (pivot.0 + dx, pivot.1 + dy);

    // A drag through `path`, polled past the refine delay.
    let drag = |document: &Document, handle, path: &[(f64, f64)]| {
        let mut cache = SourceCache::new();
        let start = Instant::now();
        let from = sources(&mut cache, dir.path());
        let mut drag = HandleDrag::begin(document, context, handle, path[0], start, from).unwrap();
        let mut now = start;
        for &at in &path[1..] {
            now += Duration::from_millis(20);
            drag.drag(document, at, now).unwrap();
        }
        drag.poll(document, now + REFINE_DELAY).unwrap();
        drag
    };
    // The canvas and onion-skin renders of frame 0 with `drag`'s previews.
    let shown = |sprite: &Sprite, drag: &HandleDrag| {
        let mut previews = RenderPreviews::new(sprite);
        for preview in drag.previews() {
            let layer = sprite.layer(preview.layer).unwrap();
            let image = preview.image.as_ref().clone();
            let at = (preview.x, preview.y);
            previews
                .set(layer, preview.frame, image, at, PreviewScope::Frame)
                .unwrap();
        }
        let canvas = previews
            .render(0, None, false, PreviewPass::Canvas)
            .unwrap();
        let onion = previews
            .render(0, None, false, PreviewPass::OnionSkin)
            .unwrap();
        (canvas, onion)
    };

    let cases = [
        (
            Handle::Rotate,
            [around((0.0, -10.0)), around((10.0, 0.0))],
            "app.range.rotate(90);",
        ),
        (
            Handle::Scale,
            [around((4.0, 3.0)), around((8.0, 6.0))],
            "app.range.scale(2);",
        ),
    ];
    for (handle, path, body) in cases {
        let mut scripted = open(&sprite, a, 0, Some(range.clone()));
        script(&mut scripted, dir.path(), body).unwrap();
        let committed = renders(scripted.sprite());

        // Mid-drag, both objects are previewed at full quality: the canvas
        // shows the scene the script commits, the onion skin shows the
        // document as it is, and the document is untouched.
        let mut document = open(&sprite, a, 0, Some(range.clone()));
        let preview = drag(&document, handle, &path);
        assert!(preview.refined());
        let layers: Vec<LayerId> = preview.previews().iter().map(|p| p.layer).collect();
        assert_eq!(layers, [a, b]);
        let (canvas, onion) = shown(document.sprite(), &preview);
        assert_eq!(canvas, committed[0], "{body}");
        assert_eq!(onion, sprite.render(0, None, false).unwrap());
        assert_eq!(document.sprite(), &sprite);

        // Esc drops the drag: nothing changes and no step is added.
        drop(preview);
        assert_eq!(document.sprite(), &sprite);
        assert!(document.undo().is_none());

        // Committing gives the script's scene as one step.
        let again = drag(&document, handle, &path);
        let mut cache = SourceCache::new();
        let from = sources(&mut cache, dir.path());
        assert!(again.commit(&mut document, from).unwrap().is_some());
        assert_eq!(renders(document.sprite()), committed, "{body}");
        assert_eq!(document.sprite(), scripted.sprite(), "{body}");
        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &sprite);
        assert!(document.undo().is_none());
    }

    // Zero delta: a drag that ends where it began, and a script turning by
    // 0 or scaling by 1, change nothing and add no step.
    for handle in [Handle::Rotate, Handle::Scale] {
        let mut document = open(&sprite, a, 0, Some(range.clone()));
        let at = around((5.0, 5.0));
        let still = drag(&document, handle, &[at, around((6.0, 6.0)), at]);
        let mut cache = SourceCache::new();
        let from = sources(&mut cache, dir.path());
        assert!(still.commit(&mut document, from).unwrap().is_none());
        assert!(document.undo().is_none());
    }
    let mut document = open(&sprite, a, 0, Some(range.clone()));
    let body = "if (app.range.rotate(0) || app.range.scale(1)) throw new Error('changed');";
    assert!(script(&mut document, dir.path(), body).unwrap().is_none());
    assert!(document.undo().is_none());
    assert_eq!(document.sprite(), &sprite);
}
