// SPDX-License-Identifier: GPL-2.0-only

//! Skewing floating pixels from their side handles (P27).

use pixelee_codecs::Project;
use pixelee_core::{Depth, LayerId, Rect, Rgba, Sprite};
use pixelee_editor::Document;
use pixelee_editor::commands::transform::{Anchor, Handle, Transformation};

const CLEAR: Rgba = [0, 0, 0, 0];
const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const WHITE: Rgba = [255, 255, 255, 255];

/// A 10 by 6 document with a 4 by 4 block at (3, 1): rows red, green,
/// blue and white, selected.
fn open() -> (Document, LayerId) {
    let mut sprite = Sprite::empty(10, 6, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let layer = sprite.add_image_layer().unwrap();
    let mut pixels = Vec::new();
    for (row, color) in [RED, GREEN, BLUE, WHITE].into_iter().enumerate() {
        for x in 3..7 {
            pixels.push(((x, 1 + row as u16), color));
        }
    }
    sprite.paint_native(0, layer, &pixels).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(layer);
    document.set_selection(Some(Rect {
        x: 3,
        y: 1,
        w: 4,
        h: 4,
    }));
    (document, layer)
}

fn picture(document: &Document, layer: LayerId) -> Vec<String> {
    let sprite = document.sprite();
    let (cel, image) = (
        sprite.cel(0, layer).unwrap(),
        sprite.image(0, layer).unwrap(),
    );
    (0..6)
        .map(|y| {
            (0..10)
                .map(|x| {
                    let pixel: Rgba = u16::try_from(x - i32::from(cel.x))
                        .ok()
                        .zip(u16::try_from(y - i32::from(cel.y)).ok())
                        .and_then(|(u, v)| image.pixel(u, v))
                        .map_or(CLEAR, |p| p.try_into().unwrap());
                    match pixel {
                        RED => 'r',
                        GREEN => 'g',
                        BLUE => 'b',
                        WHITE => 'w',
                        CLEAR => '.',
                        _ => '?',
                    }
                })
                .collect()
        })
        .collect()
}

fn drag(document: &mut Document, handle: Handle, from: (i32, i32), to: (i32, i32)) {
    document.catch_pixels(from, handle).unwrap();
    document.drag_pixels(to).unwrap();
    document.release_pixels().unwrap();
}

fn rows(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| row.to_string()).collect()
}

const START: [&str; 6] = [
    "..........",
    "...rrrr...",
    "...gggg...",
    "...bbbb...",
    "...wwww...",
    "..........",
];

#[test]
fn skew_with_pivot() {
    // The default pivot is the middle, (5, 3): dragging the top edge two
    // pixels right moves the bottom edge two pixels left.
    let (mut document, layer) = open();
    drag(&mut document, Handle::Skew(Anchor::Top), (5, 1), (7, 1));
    let skewed = document.transformation().unwrap();
    assert_eq!(skewed.skew, (-1.0, 0.0));
    assert_eq!(skewed.pivot, (5.0, 3.0));
    assert_eq!(
        skewed.corners(),
        [(5.0, 1.0), (9.0, 1.0), (5.0, 5.0), (1.0, 5.0)]
    );
    let leaning = rows(&[
        "..........",
        ".....rrrr.",
        "....gggg..",
        "...bbbb...",
        "..wwww....",
        "..........",
    ]);
    assert_eq!(picture(&document, layer), leaning);
    // The bottom handle leans the other way, and a later drag adds to the
    // skew so far.
    drag(&mut document, Handle::Skew(Anchor::Bottom), (5, 5), (9, 5));
    assert_eq!(document.transformation().unwrap().skew, (1.0, 0.0));
    assert_eq!(
        picture(&document, layer),
        rows(&[
            "..........",
            "..rrrr....",
            "...gggg...",
            "....bbbb..",
            ".....wwww.",
            "..........",
        ])
    );
    // The whole movement is one undo step.
    assert!(document.drop_pixels());
    assert!(document.undo().is_some());
    assert_eq!(picture(&document, layer), rows(&START));

    // Side handles skew down too.
    let (mut document, layer) = open();
    drag(&mut document, Handle::Skew(Anchor::Right), (7, 3), (7, 4));
    assert_eq!(document.transformation().unwrap().skew, (0.0, 0.5));
    assert_eq!(
        picture(&document, layer),
        rows(&[
            "...r......",
            "...grr....",
            "...bggr...",
            "...wbbg...",
            "....wwb...",
            "......w...",
        ])
    );
    drag(&mut document, Handle::Skew(Anchor::Left), (3, 3), (3, 4));
    assert_eq!(document.transformation().unwrap().skew, (0.0, 0.0));
    assert_eq!(picture(&document, layer), rows(&START));

    // A custom pivot on the bottom edge keeps that edge in place.
    let (mut document, layer) = open();
    drag(&mut document, Handle::Pivot, (5, 3), (5, 5));
    drag(&mut document, Handle::Skew(Anchor::Top), (5, 1), (7, 1));
    let skewed = document.transformation().unwrap();
    assert_eq!((skewed.skew, skewed.pivot), ((-0.5, 0.0), (5.0, 5.0)));
    assert_eq!(
        skewed.corners(),
        [(5.0, 1.0), (9.0, 1.0), (7.0, 5.0), (3.0, 5.0)]
    );
    assert_eq!(
        picture(&document, layer),
        rows(&[
            "..........",
            ".....rrrr.",
            "....gggg..",
            "....bbbb..",
            "...wwww...",
            "..........",
        ])
    );
    // The bottom edge runs through the pivot, so it cannot skew.
    drag(&mut document, Handle::Skew(Anchor::Bottom), (5, 5), (8, 5));
    assert_eq!(document.transformation().unwrap(), skewed);

    // Moving skewed pixels follows the pointer exactly, across and down.
    drag(&mut document, Handle::Move, (5, 3), (4, 3));
    let moved = document.transformation().unwrap();
    for (after, before) in moved.corners().iter().zip(skewed.corners()) {
        assert_eq!(*after, (before.0 - 1.0, before.1));
    }
    assert_eq!(moved.skew, skewed.skew);
    drag(&mut document, Handle::Move, (4, 3), (4, 4));
    let lowered = document.transformation().unwrap();
    for (after, before) in lowered.corners().iter().zip(moved.corners()) {
        assert!(
            (after.0 - before.0).abs() < 1e-9 && (after.1 - before.1 - 1.0).abs() < 1e-9,
            "{after:?} {before:?}"
        );
    }

    // Skew drags add up.
    let (mut document, _) = open();
    drag(&mut document, Handle::Skew(Anchor::Top), (5, 1), (6, 1));
    drag(&mut document, Handle::Skew(Anchor::Top), (5, 1), (6, 1));
    assert_eq!(document.transformation().unwrap().skew, (-1.0, 0.0));
}

#[test]
fn skew_leaves_corners_and_folds_alone() {
    // Corner anchors do nothing.
    let (mut document, layer) = open();
    drag(&mut document, Handle::Skew(Anchor::TopLeft), (3, 1), (6, 2));
    assert_eq!(document.transformation().unwrap().skew, (0.0, 0.0));
    assert_eq!(picture(&document, layer), rows(&START));

    // A skew that would fold the pixels flat is refused.
    drag(&mut document, Handle::Skew(Anchor::Top), (5, 1), (7, 1));
    drag(&mut document, Handle::Skew(Anchor::Right), (7, 3), (7, 1));
    assert_eq!(document.transformation().unwrap().skew, (-1.0, 0.0));
    drag(&mut document, Handle::Skew(Anchor::Right), (7, 3), (7, 2));
    assert_eq!(document.transformation().unwrap().skew, (-1.0, -0.5));
}

#[test]
fn skewed_transformations_keep_their_corners_when_the_pivot_moves() {
    let plain = Transformation::new(Rect {
        x: 0,
        y: 0,
        w: 4,
        h: 4,
    });
    assert_eq!(plain.skew, (0.0, 0.0));
    let skewed = Transformation {
        skew: (0.5, 0.0),
        ..plain
    };
    assert_eq!(
        skewed.corners(),
        [(-1.0, 0.0), (3.0, 0.0), (5.0, 4.0), (1.0, 4.0)]
    );
    for transformation in [
        skewed,
        Transformation {
            skew: (0.5, -0.25),
            angle: 0.3,
            ..plain
        },
    ] {
        let mut moved = transformation;
        moved.displace_pivot_to((1.0, 7.0));
        assert_eq!(moved.pivot, (1.0, 7.0));
        for (after, before) in moved.corners().iter().zip(transformation.corners()) {
            assert!(
                (after.0 - before.0).abs() < 1e-3 && (after.1 - before.1).abs() < 1e-3,
                "{after:?} {before:?}"
            );
        }
    }
}
