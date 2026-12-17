// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Slice, SliceBounds, SliceKey, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::easymetric::{
    ALIGN_LIMIT_MAX, AlignSettings, BASE, DEPTH, FaceGrid, GHOST_BAND_ALPHA, GHOST_DEFAULT_ON,
    GHOST_TOOLTIP, GhostHints, NewObject, ROOT_KEY, TEXTURE, box_face_sizes, face_occupancy,
    ghost_hints, ghost_toggle_tip, grid_cells, object_layers, object_rects, plan_align,
};
use pixelee_model3d::Face;

const C: Rgba = [200, 10, 20, 255];
const CLEAR: Rgba = [0; 4];
const NONE: [bool; 3] = [false; 3];
const GRIDS: [FaceGrid; 6] = [FaceGrid {
    on: false,
    count_h: 4,
    spacing_h: 2,
    count_v: 4,
    spacing_v: 2,
}; 6];

#[derive(Clone, Copy)]
enum Sheet {
    Base,
    Texture,
    Depth,
}

fn bounds(rect: Rect) -> SliceBounds {
    SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h))
}

/// A set-up model with blank sheets in `depth` on `frames` frames.
fn model_in(model: [u32; 3], frames: usize, depth: Depth, fill: u8) -> Sprite {
    let layout = box_face_sizes(model).layout();
    let sheet = layout.sheet_size();
    let (w, h) = (sheet.w as u16, sheet.h as u16);
    let mut sprite = Sprite::empty(w, h, depth).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    for name in [DEPTH, BASE, TEXTURE] {
        let id = sprite.add_layer(Layer::image(name), 0).unwrap();
        for frame in 0..frames as u16 {
            let blank = Image::blank(w, h, depth, fill).unwrap();
            sprite.set_cel(frame, id, Cel::image(blank)).unwrap();
        }
    }
    for face in Face::ALL {
        let rect = layout.face_rect(face);
        let mut slice = Slice::with_keys(face.slice_name(), vec![SliceKey::new(0, bounds(rect))]);
        slice.set_color(Some(face.color()));
        sprite.add_slice(slice);
    }
    sprite
}

fn model(size: [u32; 3], frames: usize) -> Sprite {
    model_in(size, frames, Depth::Rgba, 0)
}

fn cube() -> Sprite {
    model([8, 8, 8], 1)
}

fn open_doc(sprite: &Sprite) -> Document {
    Document::new(Project::new(sprite.clone()))
}

fn layer(sprite: &Sprite, key: &str, sheet: Sheet) -> LayerId {
    let layers = object_layers(sprite, key);
    match sheet {
        Sheet::Base => layers.base,
        Sheet::Texture => layers.texture,
        Sheet::Depth => layers.depth,
    }
    .unwrap()
}

fn canvas_point(
    sprite: &Sprite,
    key: &str,
    sheet: Sheet,
    frame: u16,
    face: Face,
    u: i32,
    v: i32,
) -> (u16, u16) {
    let rect = object_rects(sprite, key)[face.index()];
    let cel = sprite.cel(frame, layer(sprite, key, sheet)).unwrap();
    (
        (rect.x + u - i32::from(cel.x)) as u16,
        (rect.y + v - i32::from(cel.y)) as u16,
    )
}

#[allow(clippy::too_many_arguments)]
fn put(
    sprite: &mut Sprite,
    key: &str,
    sheet: Sheet,
    frame: u16,
    face: Face,
    u: i32,
    v: i32,
    pixel: &[u8],
) {
    let id = layer(sprite, key, sheet);
    let (x, y) = canvas_point(sprite, key, sheet, frame, face, u, v);
    let cel = sprite.cel(frame, id).unwrap().clone();
    let CelData::Pixels(mut image) = cel.data.clone() else {
        panic!("not a pixel cel");
    };
    assert!(image.pixel(x, y).is_some());
    image.set_pixel(x, y, pixel);
    let cel = Cel {
        data: CelData::Pixels(image),
        ..cel
    };
    sprite.set_cel(frame, id, cel).unwrap();
}

fn paint(sprite: &mut Sprite, face: Face, u: i32, v: i32) {
    put(sprite, ROOT_KEY, Sheet::Base, 0, face, u, v, &C);
}

fn read(
    sprite: &Sprite,
    key: &str,
    sheet: Sheet,
    frame: u16,
    face: Face,
    u: i32,
    v: i32,
) -> Vec<u8> {
    let id = layer(sprite, key, sheet);
    let (x, y) = canvas_point(sprite, key, sheet, frame, face, u, v);
    let CelData::Pixels(image) = &sprite.cel(frame, id).unwrap().data else {
        panic!("not a pixel cel");
    };
    image.pixel(x, y).unwrap().to_vec()
}

fn row(sprite: &Sprite, sheet: Sheet, face: Face, v: i32) -> Vec<Vec<u8>> {
    let w = i32::from(object_rects(sprite, ROOT_KEY)[face.index()].w);
    (0..w)
        .map(|u| read(sprite, ROOT_KEY, sheet, 0, face, u, v))
        .collect()
}

fn face_pixels(sprite: &Sprite, sheet: Sheet, face: Face) -> Vec<Vec<Vec<u8>>> {
    let h = i32::from(object_rects(sprite, ROOT_KEY)[face.index()].h);
    (0..h).map(|v| row(sprite, sheet, face, v)).collect()
}

/// Which columns of each row hold `C`.
fn drawn_cols(sprite: &Sprite, face: Face, v: i32) -> Vec<i32> {
    row(sprite, Sheet::Base, face, v)
        .iter()
        .enumerate()
        .filter(|(_, p)| p[3] != 0)
        .map(|(u, _)| u as i32)
        .collect()
}

fn hints(sprite: &Sprite) -> GhostHints {
    ghost_hints(sprite, ROOT_KEY, [0; 6], &GRIDS, NONE)
}

type Missing = Vec<(Face, Vec<u32>, Vec<u32>)>;

/// Each face's missing columns and rows, listing only faces that miss something.
fn missing(hints: &GhostHints) -> Missing {
    Face::ALL
        .into_iter()
        .map(|face| (face, hints.col_missing(face), hints.row_missing(face)))
        .filter(|(_, cols, rows)| !cols.is_empty() || !rows.is_empty())
        .collect()
}

fn ghost_of(points: &[(Face, i32, i32)], linked: [bool; 3]) -> Missing {
    let mut sprite = cube();
    for &(face, u, v) in points {
        paint(&mut sprite, face, u, v);
    }
    missing(&ghost_hints(&sprite, ROOT_KEY, [0; 6], &GRIDS, linked))
}

fn m(items: &[(Face, &[u32], &[u32])]) -> Missing {
    items
        .iter()
        .map(|&(face, cols, rows)| (face, cols.to_vec(), rows.to_vec()))
        .collect()
}

#[test]
fn surface_ghost_hints_use_perpendicular_faces() {
    use Face::*;
    const { assert!(GHOST_DEFAULT_ON) };
    assert!(!hints(&cube()).any());

    // Each source marks the perpendicular faces that show its axes, never its opposite.
    let cases: [(Face, i32, i32, Missing); 6] = [
        (
            Front,
            2,
            5,
            m(&[
                (Top, &[2], &[]),
                (Down, &[2], &[]),
                (Right, &[], &[5]),
                (Left, &[], &[5]),
            ]),
        ),
        (
            Back,
            2,
            3,
            m(&[
                (Top, &[5], &[]),
                (Down, &[5], &[]),
                (Right, &[], &[3]),
                (Left, &[], &[3]),
            ]),
        ),
        (
            Right,
            1,
            4,
            m(&[
                (Top, &[], &[6]),
                (Down, &[], &[1]),
                (Front, &[], &[4]),
                (Back, &[], &[4]),
            ]),
        ),
        (
            Left,
            1,
            0,
            m(&[
                (Top, &[], &[1]),
                (Down, &[], &[6]),
                (Front, &[], &[0]),
                (Back, &[], &[0]),
            ]),
        ),
        (
            Top,
            0,
            3,
            m(&[
                (Front, &[0], &[]),
                (Back, &[7], &[]),
                (Right, &[4], &[]),
                (Left, &[3], &[]),
            ]),
        ),
        (
            Down,
            6,
            2,
            m(&[
                (Front, &[6], &[]),
                (Back, &[1], &[]),
                (Right, &[2], &[]),
                (Left, &[5], &[]),
            ]),
        ),
    ];
    for (face, u, v, expected) in cases {
        assert_eq!(ghost_of(&[(face, u, v)], NONE), expected, "{face:?}");
    }

    // Only empty columns are missing: content anywhere in the column satisfies it.
    assert_eq!(
        ghost_of(&[(Front, 2, 5), (Top, 2, 7)], NONE),
        m(&[
            (Down, &[2], &[]),
            (Back, &[5], &[]),
            (Right, &[0], &[5]),
            (Left, &[7], &[5])
        ])
    );

    // Per-source marks, in the source's colour, one full-height band per run of columns.
    let mut sprite = cube();
    paint(&mut sprite, Front, 2, 5);
    paint(&mut sprite, Front, 3, 5);
    paint(&mut sprite, Back, 5, 0);
    let found = hints(&sprite);
    let top = object_rects(&sprite, ROOT_KEY)[Top.index()];
    let right = object_rects(&sprite, ROOT_KEY)[Right.index()];
    let [fr, fg, fb, _] = Front.color();
    let [br, bg, bb, _] = Back.color();
    assert_eq!(
        found.bands(Top, top),
        [
            (
                Rect {
                    x: top.x + 2,
                    w: 2,
                    ..top
                },
                [fr, fg, fb, GHOST_BAND_ALPHA]
            ),
            (
                Rect {
                    x: top.x + 2,
                    w: 1,
                    ..top
                },
                [br, bg, bb, GHOST_BAND_ALPHA]
            ),
        ]
    );
    assert_eq!(
        found.bands(Right, right),
        [
            (
                Rect {
                    y: right.y + 5,
                    h: 1,
                    ..right
                },
                [fr, fg, fb, GHOST_BAND_ALPHA]
            ),
            (
                Rect {
                    y: right.y,
                    h: 1,
                    ..right
                },
                [br, bg, bb, GHOST_BAND_ALPHA]
            ),
        ]
    );
    assert!(
        found.cols[Top.index()][Right.index()]
            .iter()
            .all(|flag| !flag)
    );
    assert!(found.bands(Top, Rect { w: 0, ..top }).is_empty());
    let mut edge = cube();
    paint(&mut edge, Front, 7, 7);
    assert_eq!(
        hints(&edge).bands(Top, top),
        [(
            Rect {
                x: top.x + 7,
                w: 1,
                ..top
            },
            [fr, fg, fb, GHOST_BAND_ALPHA]
        )]
    );

    // A linked lower face neither asks nor is marked; its upper face still does both.
    for (linked, lower, upper) in [
        ([false, true, false], Back, Front),
        ([true, false, false], Down, Top),
        ([false, false, true], Left, Right),
    ] {
        assert_eq!(
            ghost_of(&[(lower, 1, 1)], linked),
            Missing::new(),
            "{lower:?}"
        );
        let marked = ghost_of(&[(upper, 1, 1)], linked);
        assert!(!marked.is_empty());
        assert!(marked.iter().all(|(face, _, _)| *face != lower));
    }
    let linked_back = ghost_of(&[(Right, 1, 4)], [false, true, false]);
    assert_eq!(
        linked_back,
        m(&[(Top, &[], &[6]), (Down, &[], &[1]), (Front, &[], &[4])])
    );

    // Alpha above 16 is content; Texture counts only without Base; Depth never.
    let mut faint = cube();
    put(
        &mut faint,
        ROOT_KEY,
        Sheet::Base,
        0,
        Front,
        2,
        5,
        &[9, 9, 9, 16],
    );
    assert!(!hints(&faint).any());
    put(
        &mut faint,
        ROOT_KEY,
        Sheet::Base,
        0,
        Front,
        2,
        5,
        &[9, 9, 9, 17],
    );
    assert_eq!(missing(&hints(&faint)), ghost_of(&[(Front, 2, 5)], NONE));
    let mut textured = cube();
    put(&mut textured, ROOT_KEY, Sheet::Texture, 0, Front, 2, 5, &C);
    put(&mut textured, ROOT_KEY, Sheet::Depth, 0, Front, 2, 5, &C);
    assert!(!hints(&textured).any());
    let base = layer(&textured, ROOT_KEY, Sheet::Base);
    textured.remove_layer(base).unwrap();
    assert_eq!(missing(&hints(&textured)), ghost_of(&[(Front, 2, 5)], NONE));
    let mut bare = Sprite::empty(24, 16, Depth::Rgba).unwrap();
    bare.append_frame(100).unwrap();
    assert!(face_occupancy(&bare, ROOT_KEY, [0; 6]).is_none());
    assert!(!hints(&bare).any());
    assert!(hints(&bare).col_missing(Top).is_empty());

    // Indexed: any index but the transparent one; Grayscale: alpha above 16.
    let mut indexed = model_in([8, 8, 8], 1, Depth::Indexed, 5);
    indexed.transparent = 5;
    assert!(!hints(&indexed).any());
    put(&mut indexed, ROOT_KEY, Sheet::Base, 0, Front, 2, 5, &[0]);
    assert_eq!(missing(&hints(&indexed)), ghost_of(&[(Front, 2, 5)], NONE));
    let mut gray = model_in([8, 8, 8], 1, Depth::Grayscale, 0);
    put(&mut gray, ROOT_KEY, Sheet::Base, 0, Front, 2, 5, &[255, 16]);
    assert!(!hints(&gray).any());
    put(&mut gray, ROOT_KEY, Sheet::Base, 0, Front, 2, 5, &[0, 17]);
    assert_eq!(missing(&hints(&gray)), ghost_of(&[(Front, 2, 5)], NONE));

    // Each face is read on its own frame.
    let mut frames = model([8, 8, 8], 2);
    put(&mut frames, ROOT_KEY, Sheet::Base, 1, Front, 2, 5, &C);
    assert!(!hints(&frames).any());
    let on_one = ghost_hints(&frames, ROOT_KEY, [0, 0, 1, 0, 0, 0], &GRIDS, NONE);
    assert_eq!(missing(&on_one), ghost_of(&[(Front, 2, 5)], NONE));
    put(&mut frames, ROOT_KEY, Sheet::Base, 0, Top, 2, 0, &C);
    let both = ghost_hints(&frames, ROOT_KEY, [0, 0, 1, 0, 0, 0], &GRIDS, NONE);
    assert_eq!(both.col_missing(Top), Vec::<u32>::new());
    assert_eq!(both.col_missing(Down), [2]);

    // Objects are read in their own band.
    let mut doc = open_doc(&cube());
    doc.new_surface_object(&NewObject {
        name: "A".to_owned(),
        block: None,
    })
    .unwrap();
    let mut objects = doc.sprite().clone();
    put(&mut objects, "A", Sheet::Base, 0, Front, 2, 5, &C);
    assert!(!hints(&objects).any());
    let in_a = ghost_hints(&objects, "A", [0; 6], &GRIDS, NONE);
    assert_eq!(missing(&in_a), ghost_of(&[(Front, 2, 5)], NONE));

    // Grid cells: lines end cells, gaps join the next cell, lines round half away from zero.
    assert_eq!(grid_cells(8, 2, 0), Some(vec![(0, 4), (4, 8)]));
    assert_eq!(grid_cells(10, 3, 1), Some(vec![(0, 3), (3, 6), (6, 10)]));
    assert_eq!(grid_cells(9, 2, 0), Some(vec![(0, 5), (5, 9)]));
    assert_eq!(
        grid_cells(8, 4, 2),
        Some(vec![(0, 1), (1, 3), (3, 6), (6, 8)])
    );
    assert_eq!(grid_cells(8, 1, 0), None);
    assert_eq!(grid_cells(4, 4, 2), None);
    assert_eq!(grid_cells(8, 2, -1), None);
    assert_eq!(grid_cells(6, 4, 2), None);
    assert_eq!(grid_cells(4, 4, 1), Some(vec![(0, 2), (2, 3), (3, 4)]));
    assert_eq!(FaceGrid::default(), GRIDS[0]);

    // A marked destination cell is marked whole; content anywhere in it satisfies it.
    let halves = FaceGrid {
        on: true,
        count_v: 2,
        spacing_v: 0,
        count_h: 1,
        ..FaceGrid::default()
    };
    let mut top_grid = GRIDS;
    top_grid[Top.index()] = halves;
    let mut sprite = cube();
    paint(&mut sprite, Front, 2, 5);
    let found = ghost_hints(&sprite, ROOT_KEY, [0; 6], &top_grid, NONE);
    assert_eq!(found.col_missing(Top), [0, 1, 2, 3]);
    assert_eq!(found.col_missing(Down), [2]);
    // A grid that is off, or rows in pixel mode, change nothing.
    assert_eq!(found.row_missing(Top), Vec::<u32>::new());
    let off = [FaceGrid {
        on: false,
        ..halves
    }; 6];
    assert_eq!(
        missing(&ghost_hints(&sprite, ROOT_KEY, [0; 6], &off, NONE)),
        missing(&hints(&sprite))
    );
    paint(&mut sprite, Top, 3, 6);
    let found = ghost_hints(&sprite, ROOT_KEY, [0; 6], &top_grid, NONE);
    assert_eq!(found.col_missing(Top), Vec::<u32>::new());
    // A source cell asks only for the destination index at its centre; axes are independent.
    let mut front_grid = GRIDS;
    front_grid[Front.index()] = halves;
    let mut sprite = cube();
    paint(&mut sprite, Front, 0, 5);
    let found = ghost_hints(&sprite, ROOT_KEY, [0; 6], &front_grid, NONE);
    assert_eq!(found.col_missing(Top), [2]);
    assert_eq!(found.row_missing(Right), [5]);

    // Faces that disagree on a side (files from before the shared size) scale the index.
    let mut short = cube();
    let index = short
        .slices()
        .iter()
        .position(|s| s.name() == "TOP")
        .unwrap();
    let top_rect = object_rects(&short, ROOT_KEY)[Top.index()];
    short
        .edit_slice(index, |slice| {
            slice.set_key(SliceKey::new(0, bounds(Rect { h: 4, ..top_rect })))
        })
        .unwrap();
    let mut from_right = short.clone();
    paint(&mut from_right, Right, 1, 0);
    assert_eq!(hints(&from_right).row_missing(Top), [3]);
    let mut from_top = short.clone();
    paint(&mut from_top, Top, 0, 1);
    assert_eq!(hints(&from_top).col_missing(Right), [5]);
    assert_eq!(hints(&from_top).col_missing(Left), [3]);

    // Content shifted with its cel is read where it is on the canvas.
    let mut moved = cube();
    paint(&mut moved, Front, 2, 5);
    let base = layer(&moved, ROOT_KEY, Sheet::Base);
    let cel = moved.cel(0, base).unwrap().clone();
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    let cropped = image
        .crop(
            Rect {
                x: 1,
                y: 1,
                w: image.width() - 1,
                h: image.height() - 1,
            },
            0,
        )
        .unwrap();
    let cel = Cel {
        x: 1,
        y: 1,
        ..Cel::image(cropped)
    };
    moved.set_cel(0, base, cel).unwrap();
    assert_eq!(missing(&hints(&moved)), ghost_of(&[(Front, 2, 5)], NONE));

    assert_eq!(
        ghost_toggle_tip(true),
        "Ghost hints ON: faint bands mark where another surface still has no content for a shape you drew."
    );
    assert_eq!(ghost_toggle_tip(false), "Ghost hints OFF");
    assert_eq!(
        GHOST_TOOLTIP,
        "Ghost hints: faint bands where another surface is missing content for a shape you drew (like onion skin)"
    );
}

/// TOP draws depth 2..6 in column 3; RIGHT draws depth 3..7 (columns 1..4) on row 0.
fn depth_case() -> Sprite {
    let mut sprite = model([8, 8, 8], 2);
    for v in 2..6 {
        paint(&mut sprite, Face::Top, 3, v);
    }
    for u in 1..5 {
        paint(&mut sprite, Face::Right, u, 0);
    }
    sprite
}

fn align(doc: &mut Document, face: Face, linked: [bool; 3], limit: i32) -> (bool, String) {
    let outcome = doc
        .auto_align_surface(
            ROOT_KEY,
            0,
            face,
            linked,
            AlignSettings {
                enabled: true,
                limit,
            },
        )
        .unwrap()
        .unwrap();
    (outcome.applied(), outcome.message())
}

#[test]
fn surface_align_shifts_only_eligible_views() {
    use Face::*;
    // RIGHT compares depth with TOP: one pixel too far back, so it shifts one pixel right.
    let mut sprite = depth_case();
    put(&mut sprite, ROOT_KEY, Sheet::Texture, 0, Right, 4, 1, &C);
    for u in 0..8 {
        for v in 0..8 {
            let value = (u * 10 + 5) as u8;
            put(
                &mut sprite,
                ROOT_KEY,
                Sheet::Depth,
                0,
                Right,
                u,
                v,
                &[value, value, value, 255],
            );
        }
    }
    put(&mut sprite, ROOT_KEY, Sheet::Base, 1, Right, 0, 0, &C);
    paint(&mut sprite, Front, 7, 0);
    let mut doc = open_doc(&sprite);
    // A stroke first, then the align as its own step.
    let base = layer(&sprite, ROOT_KEY, Sheet::Base);
    let point = canvas_point(&sprite, ROOT_KEY, Sheet::Base, 0, Left, 7, 7);
    doc.session_mut()
        .paint(0, base, &[point], C)
        .unwrap()
        .unwrap();
    let stroked = doc.sprite().clone();
    assert_eq!(
        align(&mut doc, Right, NONE, 4),
        (true, "Right view aligned +1 px depth".to_owned())
    );
    assert_eq!(doc.session().undo_label(), Some("Align Right View"));
    let s = doc.sprite().clone();
    assert_eq!(drawn_cols(&s, Right, 0), [2, 3, 4, 5]);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Texture, 0, Right, 5, 1), C);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Texture, 0, Right, 4, 1), CLEAR);
    // Depth repeats its edge into the vacated column; the last column is pushed out.
    let depth: Vec<u8> = row(&s, Sheet::Depth, Right, 3)
        .iter()
        .map(|p| p[0])
        .collect();
    assert_eq!(depth, [5, 5, 15, 25, 35, 45, 55, 65]);
    // Vacated Base pixels are empty, not read from the next face.
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Right, 0, 0), CLEAR);
    // Other faces and frames stay.
    assert_eq!(drawn_cols(&s, Top, 2), [3]);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Left, 7, 7), C);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 1, Right, 0, 0), C);
    assert!(
        face_pixels(&s, Sheet::Depth, Left)
            .iter()
            .flatten()
            .all(|p| p[3] == 0)
    );
    // Now aligned: nothing more to do.
    assert_eq!(align(&mut doc, Right, NONE, 4), (false, String::new()));
    // One undo removes only the nudge, a second the stroke.
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == stroked);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == sprite);

    // At the limit it shifts; one over, it is left as drawn with a readout.
    let mut doc = open_doc(&depth_case());
    assert!(align(&mut doc, Right, NONE, 1).0);
    let mut doc = open_doc(&depth_case());
    assert_eq!(
        align(&mut doc, Right, NONE, 0),
        (
            false,
            "Right: depth offset -1 px from Top (over the 0 px auto-align limit, left as drawn)"
                .to_owned()
        )
    );
    assert!(*doc.sprite() == depth_case());

    // A different span, or a different face size, is only reported.
    let mut long = depth_case();
    paint(&mut long, Right, 5, 0);
    let mut doc = open_doc(&long);
    assert_eq!(
        align(&mut doc, Right, NONE, 4),
        (false, "Right: depth 5 px, Top says 4 px".to_owned())
    );
    let mut narrow = depth_case();
    let index = narrow
        .slices()
        .iter()
        .position(|s| s.name() == "RIGHT")
        .unwrap();
    let rect = object_rects(&narrow, ROOT_KEY)[Right.index()];
    narrow
        .edit_slice(index, |slice| {
            slice.set_key(SliceKey::new(0, bounds(Rect { w: 6, ..rect })))
        })
        .unwrap();
    let mut doc = open_doc(&narrow);
    assert_eq!(
        align(&mut doc, Right, NONE, 4),
        (
            false,
            "Right: depth not aligned, the face is 6 px and Top is 8 px".to_owned()
        )
    );
    // From the reference, a face of another size with the same span is not reported.
    assert_eq!(align(&mut doc, Top, NONE, 4), (false, String::new()));

    // A stroke in the reference view moves nothing and reports the others, opposite face included.
    let mut reference = depth_case();
    for v in 1..5 {
        paint(&mut reference, Down, 0, v);
    }
    let mut doc = open_doc(&reference);
    assert_eq!(
        align(&mut doc, Top, NONE, 4),
        (
            false,
            "Bottom: depth offset -1 px from Top | Right: depth offset -1 px from Top".to_owned()
        )
    );
    assert!(*doc.sprite() == reference);
    // A linked lower face is not reported.
    let mut linked_doc = open_doc(&reference);
    assert_eq!(
        align(&mut linked_doc, Top, [true, false, false], 4),
        (false, "Right: depth offset -1 px from Top".to_owned())
    );
    // DOWN compares its flipped depth with TOP, and shifts up.
    assert_eq!(
        align(&mut doc, Down, NONE, 4),
        (true, "Bottom view aligned +1 px depth".to_owned())
    );
    let shifted: Vec<i32> = (0..8)
        .filter(|&v| read(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Down, 0, v)[3] != 0)
        .collect();
    assert_eq!(shifted, [2, 3, 4, 5]);

    // Both axes at once on a flipped face: BACK against FRONT's width and height.
    let mut back = cube();
    for (u, v) in [(2, 1), (3, 1), (2, 2), (3, 2)] {
        paint(&mut back, Front, u, v);
    }
    for (u, v) in [(3, 3), (4, 3), (3, 4), (4, 4)] {
        paint(&mut back, Back, u, v);
    }
    for v in 0..8 {
        let value = (v * 10 + 5) as u8;
        put(
            &mut back,
            ROOT_KEY,
            Sheet::Depth,
            0,
            Back,
            0,
            v,
            &[value, 0, 0, 255],
        );
    }
    let mut doc = open_doc(&back);
    assert_eq!(
        align(&mut doc, Back, NONE, 4),
        (
            true,
            "Back view aligned +1 px width, -2 px height".to_owned()
        )
    );
    assert_eq!(drawn_cols(doc.sprite(), Back, 1), [4, 5]);
    assert_eq!(drawn_cols(doc.sprite(), Back, 2), [4, 5]);
    assert!(drawn_cols(doc.sprite(), Back, 3).is_empty());
    // Depth moves up two rows and repeats its bottom row.
    let column: Vec<u8> = (0..8)
        .map(|v| read(doc.sprite(), ROOT_KEY, Sheet::Depth, 0, Back, 1, v)[0])
        .collect();
    assert_eq!(column, [25, 35, 45, 55, 65, 75, 75, 75]);
    // FRONT is the reference on both axes: it reports BACK's offset as it was.
    let mut doc = open_doc(&back);
    assert_eq!(
        align(&mut doc, Front, NONE, 4),
        (
            false,
            "Back: width offset -1 px from Front | Back: height offset +2 px from Front".to_owned()
        )
    );

    // A linked upper face rewrites its lower face as its mirror, on every sheet.
    let mut linked = depth_case();
    put(&mut linked, ROOT_KEY, Sheet::Texture, 0, Right, 4, 1, &C);
    for u in 0..8 {
        put(
            &mut linked,
            ROOT_KEY,
            Sheet::Depth,
            0,
            Right,
            u,
            0,
            &[(u * 10) as u8, 0, 0, 255],
        );
    }
    let mut doc = open_doc(&linked);
    assert!(align(&mut doc, Right, [false, false, true], 4).0);
    let s = doc.sprite().clone();
    for sheet in [Sheet::Base, Sheet::Texture, Sheet::Depth] {
        let right = face_pixels(&s, sheet, Right);
        let left = face_pixels(&s, sheet, Left);
        let mirrored: Vec<Vec<Vec<u8>>> = right
            .iter()
            .map(|row| row.iter().rev().cloned().collect())
            .collect();
        assert_eq!(left, mirrored);
    }
    // The lower face of a linked column is never aligned.
    let mut lower = depth_case();
    for u in 1..5 {
        paint(&mut lower, Left, u, 0);
    }
    let mut doc = open_doc(&lower);
    assert_eq!(
        align(&mut doc, Left, [false, false, true], 4),
        (false, String::new())
    );
    assert_eq!(
        align(&mut doc, Left, NONE, 4),
        (true, "Left view aligned +1 px depth".to_owned())
    );
    // Top and Down mirror vertically.
    let mut top = cube();
    paint(&mut top, Front, 2, 0);
    paint(&mut top, Top, 3, 1);
    let mut doc = open_doc(&top);
    assert_eq!(
        align(&mut doc, Top, [true, false, false], 4),
        (true, "Top view aligned -1 px width".to_owned())
    );
    let s = doc.sprite().clone();
    let flipped: Vec<_> = face_pixels(&s, Sheet::Base, Top)
        .into_iter()
        .rev()
        .collect();
    assert_eq!(face_pixels(&s, Sheet::Base, Down), flipped);
    assert_eq!(drawn_cols(&s, Down, 6), [2]);

    // An eraser stroke that shortens the span reports; one that leaves an offset shifts.
    let mut erased = long.clone();
    put(&mut erased, ROOT_KEY, Sheet::Base, 0, Right, 1, 0, &CLEAR);
    put(&mut erased, ROOT_KEY, Sheet::Base, 0, Right, 2, 0, &CLEAR);
    let mut doc = open_doc(&erased);
    assert_eq!(
        align(&mut doc, Right, NONE, 4),
        (false, "Right: depth 3 px, Top says 4 px".to_owned())
    );
    let mut erased = long.clone();
    put(&mut erased, ROOT_KEY, Sheet::Base, 0, Right, 5, 0, &CLEAR);
    let mut doc = open_doc(&erased);
    assert!(align(&mut doc, Right, NONE, 4).0);

    // Disabled: nothing at all.
    let mut doc = open_doc(&depth_case());
    let off = AlignSettings {
        enabled: false,
        ..AlignSettings::default()
    };
    assert!(
        doc.auto_align_surface(ROOT_KEY, 0, Right, NONE, off)
            .unwrap()
            .is_none()
    );
    assert!(*doc.sprite() == depth_case());
    assert!(doc.session().undo_label().is_none());

    // A cel that does not cover the face grows to the canvas; a missing cel is skipped.
    let mut trimmed = depth_case();
    let base = layer(&trimmed, ROOT_KEY, Sheet::Base);
    let CelData::Pixels(image) = &trimmed.cel(0, base).unwrap().data else {
        panic!("not a pixel cel");
    };
    let cropped = image
        .crop(
            Rect {
                x: 0,
                y: 0,
                w: image.width() - 1,
                h: image.height(),
            },
            0,
        )
        .unwrap();
    trimmed.set_cel(0, base, Cel::image(cropped)).unwrap();
    let texture = layer(&trimmed, ROOT_KEY, Sheet::Texture);
    assert!(trimmed.clear_timeline_cel((0, texture), None).unwrap());
    let mut doc = open_doc(&trimmed);
    assert!(align(&mut doc, Right, NONE, 4).0);
    let s = doc.sprite().clone();
    let cel = s.cel(0, base).unwrap();
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    assert_eq!(
        (cel.x, cel.y, image.width(), image.height()),
        (0, 0, s.width, s.height)
    );
    assert_eq!(drawn_cols(&s, Right, 0), [2, 3, 4, 5]);
    assert_eq!(drawn_cols(&s, Top, 4), [3]);
    assert!(s.cel(0, texture).is_none());
    // An aligned view with a trimmed cel is left as it is.
    let mut settled = trimmed.clone();
    for u in 1..5 {
        put(&mut settled, ROOT_KEY, Sheet::Base, 0, Right, u, 0, &CLEAR);
    }
    for u in 2..6 {
        paint(&mut settled, Right, u, 0);
    }
    let mut doc = open_doc(&settled);
    assert_eq!(align(&mut doc, Right, NONE, 4), (false, String::new()));
    assert!(*doc.sprite() == settled);

    // The cel grows when it covers the face but not its linked partner.
    let mut half = depth_case();
    let CelData::Pixels(image) = &half.cel(0, base).unwrap().data else {
        panic!("not a pixel cel");
    };
    let top_half = image
        .crop(
            Rect {
                x: 0,
                y: 0,
                w: image.width(),
                h: 8,
            },
            0,
        )
        .unwrap();
    half.set_cel(0, base, Cel::image(top_half)).unwrap();
    let mut doc = open_doc(&half);
    assert!(align(&mut doc, Right, [false, false, true], 4).0);
    let s = doc.sprite().clone();
    assert_eq!(drawn_cols(&s, Left, 0), [2, 3, 4, 5]);

    // Indexed sheets leave the transparent index behind.
    let mut indexed = model_in([8, 8, 8], 1, Depth::Indexed, 5);
    indexed.transparent = 5;
    for v in 2..6 {
        put(&mut indexed, ROOT_KEY, Sheet::Base, 0, Top, 3, v, &[1]);
    }
    for u in 1..5 {
        put(&mut indexed, ROOT_KEY, Sheet::Base, 0, Right, u, 0, &[1]);
    }
    let mut doc = open_doc(&indexed);
    assert!(align(&mut doc, Right, NONE, 4).0);
    let pixels: Vec<u8> = row(doc.sprite(), Sheet::Base, Right, 0)
        .iter()
        .map(|p| p[0])
        .collect();
    assert_eq!(pixels, [5, 5, 1, 1, 1, 1, 5, 5]);
}

#[test]
fn surface_align_reports_shift_and_mismatch() {
    use Face::*;
    assert_eq!(
        AlignSettings::default(),
        AlignSettings {
            enabled: true,
            limit: 4
        }
    );
    assert_eq!(ALIGN_LIMIT_MAX, 16);
    for (limit, clamped) in [(-3, 0), (0, 0), (16, 16), (20, 16)] {
        assert_eq!(
            AlignSettings {
                enabled: true,
                limit
            }
            .clamped_limit(),
            clamped
        );
    }

    // Offsets up to 16 can be fixed; 17 is over even a larger limit.
    let deep = |first: i32| {
        let mut sprite = model([8, 8, 32], 1);
        for v in 0..4 {
            paint(&mut sprite, Top, 0, v);
        }
        for z in first..first + 4 {
            paint(&mut sprite, Right, 31 - z, 0);
        }
        sprite
    };
    let plan = plan_align(&deep(16), ROOT_KEY, 0, Right, NONE, 16);
    assert_eq!((plan.du, plan.dv), (16, 0));
    assert_eq!(plan.summary(), "Right view aligned +16 px depth");
    assert_eq!(plan.label(), "Align Right View");
    assert_eq!(plan.tip_millis(), 2500);
    let mut doc = open_doc(&deep(16));
    assert!(align(&mut doc, Right, NONE, 20).0);
    let mut doc = open_doc(&deep(17));
    assert_eq!(
        align(&mut doc, Right, NONE, 20),
        (
            false,
            "Right: depth offset -17 px from Top (over the 16 px auto-align limit, left as drawn)"
                .to_owned()
        )
    );
    assert!(!plan_align(&deep(17), ROOT_KEY, 0, Right, NONE, 20).shifts());
    let plan = plan_align(&deep(1), ROOT_KEY, 0, Right, NONE, -5);
    assert!(!plan.shifts());
    assert_eq!(
        plan.summary(),
        "Right: depth offset -1 px from Top (over the 0 px auto-align limit, left as drawn)"
    );
    assert_eq!(plan.tip_millis(), 5000);

    // A shift and a readout together; notes follow ` | `.
    let mut both = depth_case();
    for v in 0..2 {
        paint(&mut both, Front, 0, v);
    }
    paint(&mut both, Right, 1, 1);
    paint(&mut both, Right, 1, 2);
    let plan = plan_align(&both, ROOT_KEY, 0, Right, NONE, 4);
    assert_eq!(
        plan.summary(),
        "Right view aligned +1 px depth | Right: height 3 px, Front says 2 px"
    );
    assert_eq!((plan.du, plan.dv), (1, 0));
    assert_eq!(plan.tip_millis(), 5000);

    // Width against FRONT on Bottom, by its display name.
    let mut down = cube();
    paint(&mut down, Front, 2, 0);
    paint(&mut down, Down, 3, 0);
    let plan = plan_align(&down, ROOT_KEY, 0, Down, NONE, 4);
    assert_eq!(plan.summary(), "Bottom view aligned -1 px width");
    assert_eq!(plan.label(), "Align Bottom View");
    // Nothing to compare: empty.
    let plan = plan_align(&cube(), ROOT_KEY, 0, Right, NONE, 4);
    assert_eq!((plan.summary(), plan.shifts()), (String::new(), false));
}
