// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked by hand from LibreSprite's
//! `src/app/tools/symmetry.cpp`, `src/app/tools/intertwine.cpp`,
//! `src/app/tools/point_shape.cpp` and `src/app/ui/editor/tool_loop_impl.cpp`.

use pixelee_codecs::Project;
use pixelee_core::{Brush as Shape, BrushType, Depth, Image, Rgba, Sprite, TiledMode};
use pixelee_editor::tools::{Brush, Contour, PaintBucket, Rotation, ShapeTool, Spray, Symmetry};
use pixelee_editor::{Document, Tool};
use std::collections::BTreeSet;

const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn blank(width: u16, height: u16) -> Document {
    let image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
}

fn pixel(document: &Document, x: u16, y: u16) -> Rgba {
    let sprite = document.sprite();
    let layer = document.layer().unwrap();
    let (Some(cel), Some(image)) = (sprite.cel(0, layer), sprite.image(0, layer)) else {
        return [0; 4];
    };
    let u = u16::try_from(i32::from(x) - i32::from(cel.x));
    let v = u16::try_from(i32::from(y) - i32::from(cel.y));
    match (u, v) {
        (Ok(u), Ok(v)) => image
            .pixel(u, v)
            .map_or([0; 4], |pixel| pixel.try_into().unwrap()),
        _ => [0; 4],
    }
}

/// The painted pixels as rows of `#` and `.`.
fn painted(document: &Document) -> Vec<String> {
    let sprite = document.sprite();
    (0..sprite.height)
        .map(|y| {
            (0..sprite.width)
                .map(|x| {
                    if pixel(document, x, y)[3] == 0 {
                        '.'
                    } else {
                        '#'
                    }
                })
                .collect()
        })
        .collect()
}

fn stroke(document: &mut Document, tool: &mut dyn Tool, points: &[(u16, u16)], color: Rgba) {
    document.press(tool, points[0], color).unwrap();
    for &point in &points[1..] {
        document.drag(tool, point, color).unwrap();
    }
    document.release(tool, color).unwrap();
}

fn mirror(horizontal: bool, vertical: bool, x: i32, y: i32) -> Symmetry {
    Symmetry {
        horizontal,
        vertical,
        x,
        y,
        ..Symmetry::default()
    }
}

#[test]
fn symmetry_points_follow_libresprite() {
    assert!(!Symmetry::default().active());
    // Odd brushes mirror around the pixel edge at x, even ones around the
    // same edge from their own center.
    let horizontal = mirror(true, false, 5, 0);
    assert_eq!(horizontal.points((2, 3), (1, 1)), [(2, 3), (7, 3)]);
    assert_eq!(horizontal.points((2, 3), (2, 2)), [(2, 3), (8, 3)]);
    let vertical = mirror(false, true, 0, 4);
    assert_eq!(vertical.points((2, 1), (1, 1)), [(2, 1), (2, 6)]);
    // Both axes give the four copies of LibreSprite's former "both" mode.
    assert_eq!(
        mirror(true, true, 5, 4).points((2, 1), (1, 1)),
        [(2, 1), (7, 1), (2, 6), (7, 6)]
    );
    let diagonal = |diagonal_45, diagonal_135| Symmetry {
        diagonal_45,
        diagonal_135,
        x: 5,
        y: 5,
        ..Symmetry::default()
    };
    assert_eq!(
        diagonal(true, false).points((2, 3), (1, 1)),
        [(2, 3), (6, 7)]
    );
    assert_eq!(
        diagonal(false, true).points((2, 3), (1, 1)),
        [(2, 3), (3, 2)]
    );
    let rotation = |rotation| Symmetry {
        rotation,
        horizontal: true,
        x: 5,
        y: 5,
        ..Symmetry::default()
    };
    // A rotation replaces the mirror axes.
    assert_eq!(
        rotation(Rotation::Half).points((2, 3), (1, 1)),
        [(2, 3), (7, 6)]
    );
    assert_eq!(
        rotation(Rotation::Quarter).points((2, 3), (1, 1)),
        [(2, 3), (6, 2), (7, 6), (3, 7)]
    );
}

#[test]
fn the_pencil_paints_every_copy() {
    let mut document = blank(10, 3);
    document.set_symmetry(mirror(true, false, 5, 0));
    stroke(&mut document, &mut Brush::pencil(), &[(1, 1), (2, 1)], RED);
    assert_eq!(
        painted(&document),
        ["..........", ".##....##.", ".........."]
    );
    // An even brush mirrors around the same edge.
    let mut document = blank(10, 3);
    document.set_symmetry(mirror(true, false, 5, 0));
    let mut pencil = Brush::pencil();
    pencil.set_shape(Shape::new(BrushType::Square, 2, 0));
    stroke(&mut document, &mut pencil, &[(2, 1)], RED);
    assert_eq!(
        painted(&document),
        [".##....##.", ".##....##.", ".........."]
    );
}

/// Whether the painted pixels of a `size` by `size` canvas mirror across
/// both middle lines.
fn mirrored_both_ways(document: &Document, size: u16) -> bool {
    let painted: BTreeSet<_> = (0..size)
        .flat_map(|y| (0..size).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(document, x, y)[3] != 0)
        .collect();
    !painted.is_empty()
        && painted.iter().all(|&(x, y)| {
            painted.contains(&(size - 1 - x, y)) && painted.contains(&(x, size - 1 - y))
        })
}

#[test]
fn every_painting_tool_mirrors_its_stroke() {
    let mut spray = Spray::default();
    spray.set_seed(7);
    let tools: Vec<Box<dyn Tool>> = vec![
        Box::new(Brush::pencil()),
        Box::new(ShapeTool::line()),
        Box::new(ShapeTool::rectangle()),
        Box::new(ShapeTool::filled_rectangle()),
        Box::new(ShapeTool::ellipse()),
        Box::new(ShapeTool::filled_ellipse()),
        Box::new(Contour::default()),
        Box::new(spray),
    ];
    for mut tool in tools {
        let mut document = blank(12, 12);
        document.set_symmetry(mirror(true, true, 6, 6));
        stroke(&mut document, tool.as_mut(), &[(1, 1), (3, 4), (4, 2)], RED);
        assert!(mirrored_both_ways(&document, 12), "{}", tool.id());
    }
    // The eraser clears every copy.
    let mut document = blank(12, 12);
    let mut big = Brush::pencil();
    big.set_shape(Shape::new(BrushType::Square, 12, 0));
    stroke(&mut document, &mut big, &[(6, 6)], RED);
    document.set_symmetry(mirror(true, true, 6, 6));
    stroke(&mut document, &mut Brush::eraser(), &[(1, 1), (3, 4)], RED);
    let erased: Vec<_> = [(1, 1), (10, 1), (1, 10), (10, 10)]
        .map(|(x, y)| pixel(&document, x, y)[3])
        .to_vec();
    assert_eq!(erased, [0; 4]);
}

#[test]
fn shape_previews_restore_their_copies() {
    let mut document = blank(6, 1);
    document.set_symmetry(mirror(true, false, 3, 0));
    let mut line = ShapeTool::line();
    stroke(&mut document, &mut line, &[(0, 0), (2, 0), (0, 0)], RED);
    assert_eq!(painted(&document), ["#....#"]);
}

#[test]
fn the_paint_bucket_fills_from_each_copy() {
    let mut document = blank(6, 1);
    let clear = [0; 4];
    for (x, color) in [RED, clear, BLUE, BLUE, clear, RED].into_iter().enumerate() {
        if color != clear {
            stroke(&mut document, &mut Brush::pencil(), &[(x as u16, 0)], color);
        }
    }
    document.set_symmetry(mirror(true, false, 3, 0));
    stroke(&mut document, &mut PaintBucket::default(), &[(1, 0)], GREEN);
    assert_eq!(
        (0..6).map(|x| pixel(&document, x, 0)).collect::<Vec<_>>(),
        [RED, GREEN, BLUE, BLUE, GREEN, RED]
    );
}

#[test]
fn tiled_mode_wraps_the_brush_at_the_edges() {
    let mut square = Brush::pencil();
    square.set_shape(Shape::new(BrushType::Square, 3, 0));
    let mut document = blank(6, 3);
    stroke(&mut document, &mut square, &[(0, 1)], RED);
    assert_eq!(painted(&document), ["##....", "##....", "##...."]);
    let mut document = blank(6, 3);
    document.set_tiled_mode(TiledMode { x: true, y: false });
    stroke(&mut document, &mut square, &[(0, 1)], RED);
    assert_eq!(painted(&document), ["##...#", "##...#", "##...#"]);
    let mut document = blank(6, 4);
    document.set_tiled_mode(TiledMode { x: true, y: true });
    stroke(&mut document, &mut square, &[(0, 0)], RED);
    assert_eq!(painted(&document), ["##...#", "##...#", "......", "##...#"]);
    // A brush wider than the canvas covers whole rows once.
    let mut document = blank(2, 1);
    document.set_tiled_mode(TiledMode { x: true, y: false });
    stroke(&mut document, &mut square, &[(0, 0)], RED);
    assert_eq!(painted(&document), ["##"]);
}

#[test]
fn tiled_strokes_cross_the_edge() {
    let mut document = blank(8, 1);
    document.set_tiled_mode(TiledMode { x: true, y: false });
    // The pointer comes back in at the left: the stroke continues past
    // the right edge instead of crossing the canvas.
    stroke(&mut document, &mut Brush::pencil(), &[(6, 0), (1, 0)], RED);
    assert_eq!(painted(&document), ["##....##"]);
    let mut document = blank(8, 1);
    stroke(&mut document, &mut Brush::pencil(), &[(6, 0), (1, 0)], RED);
    assert_eq!(painted(&document), [".######."]);
    // Lines cross the edge too.
    let mut document = blank(8, 1);
    document.set_tiled_mode(TiledMode { x: true, y: false });
    stroke(
        &mut document,
        &mut ShapeTool::line(),
        &[(1, 0), (6, 0)],
        RED,
    );
    assert_eq!(painted(&document), ["##....##"]);
}
