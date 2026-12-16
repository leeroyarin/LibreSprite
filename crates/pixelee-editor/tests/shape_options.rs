// SPDX-License-Identifier: GPL-2.0-only

//! Rounded and turned shapes, and custom brush flips and turns (P27).

use pixelee_codecs::Project;
use pixelee_core::brush::{ellipse, ellipse_fill, rectangle, rounded_rectangle};
use pixelee_core::{Brush, BrushTransform, BrushType, Depth, Image, Rgba, Sprite};
use pixelee_editor::tools::{self, ShapeTool};
use pixelee_editor::{Document, Tool};
use std::collections::BTreeSet;

const RED: Rgba = [255, 0, 0, 255];

fn document(width: u16, height: u16) -> Document {
    let image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
}

fn painted(document: &Document) -> Vec<String> {
    let sprite = document.sprite();
    let layer = document.layer().unwrap();
    let (Some(image), Some(cel)) = (
        sprite.image(document.frame(), layer),
        sprite.cel(document.frame(), layer),
    ) else {
        return vec![".".repeat(usize::from(sprite.width)); usize::from(sprite.height)];
    };
    (0..i32::from(sprite.height))
        .map(|y| {
            (0..i32::from(sprite.width))
                .map(|x| {
                    let pixel = u16::try_from(x - i32::from(cel.x))
                        .ok()
                        .zip(u16::try_from(y - i32::from(cel.y)).ok())
                        .and_then(|(u, v)| image.pixel(u, v));
                    if pixel.is_some_and(|pixel| pixel[3] != 0) {
                        '#'
                    } else {
                        '.'
                    }
                })
                .collect()
        })
        .collect()
}

fn drag(document: &mut Document, tool: &mut dyn Tool, from: (u16, u16), to: (u16, u16)) {
    document.press(tool, from, RED).unwrap();
    document.drag(tool, to, RED).unwrap();
    document.release(tool, RED).unwrap();
}

fn shape(mut tool: ShapeTool, size: (u16, u16), from: (u16, u16), to: (u16, u16)) -> Vec<String> {
    let mut document = document(size.0, size.1);
    drag(&mut document, &mut tool, from, to);
    painted(&document)
}

fn set(visit: impl FnOnce(&mut dyn FnMut(i32, i32))) -> BTreeSet<(i32, i32)> {
    let mut points = BTreeSet::new();
    visit(&mut |x, y| {
        points.insert((x, y));
    });
    points
}

fn rows(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| row.to_string()).collect()
}

fn rect_tool(filled: bool, radius: u16, angle: i32) -> ShapeTool {
    let mut tool = if filled {
        ShapeTool::filled_rectangle()
    } else {
        ShapeTool::rectangle()
    };
    tool.set_corner_radius(radius);
    tool.set_angle(angle);
    tool
}

fn ellipse_tool(filled: bool, angle: i32) -> ShapeTool {
    let mut tool = if filled {
        ShapeTool::filled_ellipse()
    } else {
        ShapeTool::ellipse()
    };
    tool.set_angle(angle);
    tool
}

#[test]
fn rounded_rectangle_radius() {
    // Radius 0 is the plain rectangle, filled and outlined.
    for filled in [false, true] {
        assert_eq!(
            set(|pixel| rounded_rectangle((1, 2), (7, 6), 0, filled, pixel)),
            set(|pixel| rectangle((1, 2), (7, 6), filled, pixel))
        );
    }
    let mut tool = rect_tool(false, 0, 0);
    assert_eq!(
        shape(tool, (5, 4), (0, 0), (4, 3)),
        rows(&["#####", "#...#", "#...#", "#####"])
    );

    // Small radii cut the corners by their quarter circle.
    tool = rect_tool(false, 2, 0);
    assert_eq!(tool.corner_radius(), 2);
    let small = rows(&[
        ".#######.",
        "#.......#",
        "#.......#",
        "#.......#",
        "#.......#",
        "#.......#",
        ".#######.",
    ]);
    assert_eq!(shape(tool, (9, 7), (0, 0), (8, 6)), small);
    assert_eq!(
        shape(rect_tool(true, 2, 0), (9, 7), (8, 6), (0, 0)),
        rows(&[
            ".#######.",
            "#########",
            "#########",
            "#########",
            "#########",
            "#########",
            ".#######.",
        ])
    );
    let three = rows(&[
        "..#####..",
        ".#.....#.",
        "#.......#",
        "#.......#",
        "#.......#",
        ".#.....#.",
        "..#####..",
    ]);
    assert_eq!(shape(rect_tool(false, 3, 0), (9, 7), (0, 0), (8, 6)), three);

    // Past half the shorter side the radius is clamped, giving round ends.
    assert_eq!(shape(rect_tool(false, 9, 0), (9, 7), (0, 0), (8, 6)), three);
    assert_eq!(
        shape(rect_tool(true, 9, 0), (9, 7), (0, 0), (8, 6)),
        rows(&[
            "..#####..",
            ".#######.",
            "#########",
            "#########",
            "#########",
            ".#######.",
            "..#####..",
        ])
    );
    // On an odd square the clamped radius gives the circle.
    assert_eq!(
        set(|pixel| rounded_rectangle((0, 0), (8, 8), 40, false, pixel)),
        set(|pixel| ellipse(0, 0, 8, 8, pixel))
    );
    assert_eq!(
        set(|pixel| rounded_rectangle((0, 0), (10, 10), 40, true, pixel)),
        set(|pixel| ellipse_fill(0, 0, 10, 10, |x1, y, x2| {
            (x1..=x2).for_each(|x| pixel(x, y))
        }))
    );

    // Only rectangles offer a radius; lines do not turn.
    assert!(ShapeTool::rectangle().settings().corner_radius.is_some());
    assert!(
        ShapeTool::filled_rectangle()
            .settings()
            .corner_radius
            .is_some()
    );
    assert!(ShapeTool::ellipse().settings().corner_radius.is_none());
    assert!(ShapeTool::ellipse().settings().shape_angle.is_some());
    assert!(ShapeTool::line().settings().shape_angle.is_none());
    assert!(ShapeTool::line().settings().corner_radius.is_none());
}

#[test]
fn rotated_rectangle_and_ellipse() {
    // A quarter turn swaps the sides about the middle.
    let wide = ((9, 9), (1, 3), (7, 5));
    let (size, from, to) = wide;
    assert_eq!(
        shape(rect_tool(false, 0, 90), size, from, to),
        rows(&[
            ".........",
            "...###...",
            "...#.#...",
            "...#.#...",
            "...#.#...",
            "...#.#...",
            "...#.#...",
            "...###...",
            ".........",
        ])
    );
    let tall_filled = rows(&[
        ".........",
        "...###...",
        "...###...",
        "...###...",
        "...###...",
        "...###...",
        "...###...",
        "...###...",
        ".........",
    ]);
    assert_eq!(shape(rect_tool(true, 0, 90), size, from, to), tall_filled);
    // Angles wrap, so -270 is 90.
    assert_eq!(shape(rect_tool(true, 0, -270), size, from, to), tall_filled);

    // An eighth turn makes a square a diamond.
    assert_eq!(
        shape(rect_tool(false, 0, 45), (13, 13), (3, 3), (9, 9)),
        rows(&[
            ".............",
            ".............",
            "......#......",
            ".....#.#.....",
            "....#...#....",
            "...#.....#...",
            "..#.......#..",
            "...#.....#...",
            "....#...#....",
            ".....#.#.....",
            "......#......",
            ".............",
            ".............",
        ])
    );
    assert_eq!(
        shape(rect_tool(true, 0, 45), (13, 13), (3, 3), (9, 9)),
        rows(&[
            ".............",
            ".............",
            "......#......",
            ".....###.....",
            "....#####....",
            "...#######...",
            "..#########..",
            "...#######...",
            "....#####....",
            ".....###.....",
            "......#......",
            ".............",
            ".............",
        ])
    );

    // Turned rectangles keep their rounded corners.
    assert_eq!(
        shape(rect_tool(false, 2, 90), (11, 11), (1, 3), (9, 7)),
        rows(&[
            "...........",
            "....###....",
            "...##.##...",
            "...#...#...",
            "...#...#...",
            "...#...#...",
            "...#...#...",
            "...#...#...",
            "...##.##...",
            "....###....",
            "...........",
        ])
    );

    // A turned radius past half the shorter side is clamped too.
    assert_eq!(
        shape(rect_tool(false, 9, 90), (11, 11), (1, 3), (9, 7)),
        shape(rect_tool(false, 2, 90), (11, 11), (1, 3), (9, 7))
    );
    // Lines ignore an angle.
    let mut line = ShapeTool::line();
    line.set_angle(90);
    assert_eq!(
        shape(line, (7, 7), (0, 3), (6, 3)),
        shape(ShapeTool::line(), (7, 7), (0, 3), (6, 3))
    );

    // Ellipses turn too; a full turn is no turn.
    let (size, from, to) = ((15, 15), (2, 5), (12, 9));
    let tall = shape(ellipse_tool(false, 90), size, from, to);
    assert_eq!(
        tall,
        rows(&[
            "...............",
            "...............",
            "......###......",
            "......#.#......",
            ".....#...#.....",
            ".....#...#.....",
            ".....#...#.....",
            ".....#...#.....",
            ".....#...#.....",
            ".....#...#.....",
            ".....#...#.....",
            "......#.#......",
            "......###......",
            "...............",
            "...............",
        ])
    );
    assert_eq!(
        shape(ellipse_tool(true, 90), size, from, to),
        rows(&[
            "...............",
            "...............",
            "......###......",
            "......###......",
            ".....#####.....",
            ".....#####.....",
            ".....#####.....",
            ".....#####.....",
            ".....#####.....",
            ".....#####.....",
            ".....#####.....",
            "......###......",
            "......###......",
            "...............",
            "...............",
        ])
    );
    assert_eq!(
        shape(ellipse_tool(false, 360), size, from, to),
        shape(ellipse_tool(false, 0), size, from, to)
    );

    // At other angles the filled shape covers its outline, and a
    // clockwise turn lowers the right end.
    for tool in [
        |filled| rect_tool(filled, 0, 30),
        |filled| ellipse_tool(filled, 30),
    ] {
        let outline = shape(tool(false), size, from, to);
        let filled = shape(tool(true), size, from, to);
        let count = |rows: &[String]| rows.iter().map(|r| r.matches('#').count()).sum::<usize>();
        assert!(count(&filled) > count(&outline));
        for (line, full) in outline.iter().zip(&filled) {
            for (a, b) in line.chars().zip(full.chars()) {
                assert!(a == '.' || b == '#');
            }
        }
        let top = outline.iter().position(|row| row.contains('#')).unwrap();
        assert!(outline[top].find('#').unwrap() < 7, "{outline:?}");
        assert!(
            shape(tool(false), size, from, to) != shape(ellipse_tool(false, 0), size, from, to)
        );
    }
}

/// An image brush with `#` for set pixels.
fn image_brush(rows: &[&str]) -> Brush {
    let (width, height) = (rows[0].len() as u16, rows.len() as u16);
    let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    for (y, row) in rows.iter().enumerate() {
        for (x, cell) in row.chars().enumerate() {
            if cell == '#' {
                assert!(image.set_pixel(x as u16, y as u16, &RED));
            }
        }
    }
    Brush::from_image(image, 0)
}

fn mask(brush: &Brush) -> Vec<String> {
    let bounds = brush.bounds();
    (0..i32::from(bounds.h))
        .map(|y| {
            (0..i32::from(bounds.w))
                .map(|x| if brush.contains(x, y) { '#' } else { '.' })
                .collect()
        })
        .collect()
}

#[test]
fn custom_brush_flip_and_rotate() {
    let original = image_brush(&["##.", "#.."]);
    let turned = |transform| {
        let mut brush = original.clone();
        brush.transform(transform).unwrap();
        brush
    };
    assert_eq!(mask(&turned(BrushTransform::FlipX)), [".##", "..#"]);
    assert_eq!(mask(&turned(BrushTransform::FlipY)), ["#..", "##."]);
    assert_eq!(
        mask(&turned(BrushTransform::FlipDiagonal)),
        ["##", "#.", ".."]
    );
    assert_eq!(mask(&turned(BrushTransform::Rotate)), ["##", ".#", ".."]);
    // The image moves with the mask, and four turns or two flips undo.
    let flipped = turned(BrushTransform::FlipX);
    assert_eq!(flipped.image().unwrap().pixel(2, 0), Some(&RED[..]));
    assert_eq!(flipped.image().unwrap().pixel(0, 0), Some(&[0; 4][..]));
    let mut brush = original.clone();
    for _ in 0..4 {
        brush.transform(BrushTransform::Rotate).unwrap();
    }
    assert_eq!(brush, original);
    for transform in [
        BrushTransform::FlipX,
        BrushTransform::FlipY,
        BrushTransform::FlipDiagonal,
    ] {
        let mut brush = turned(transform);
        brush.transform(transform).unwrap();
        assert_eq!(brush, original);
    }

    // A recolored brush keeps its original pixels in step, so a later
    // recolor does not undo the flip.
    use pixelee_core::brush::ImageColor;
    let mut recolored = original.clone();
    recolored.set_image_color(ImageColor::Main, [0, 255, 0, 255]);
    recolored.transform(BrushTransform::FlipX).unwrap();
    recolored.set_image_color(ImageColor::Main, [0, 0, 255, 255]);
    let mut expected = turned(BrushTransform::FlipX);
    expected.set_image_color(ImageColor::Main, [0, 0, 255, 255]);
    assert_eq!(recolored.image(), expected.image());
    assert_eq!(mask(&recolored), mask(&expected));

    // Stamping the turned brush paints its turned shape.
    let mut document = document(5, 5);
    let mut pencil = tools::Brush::pencil();
    pencil.set_shape(turned(BrushTransform::Rotate));
    document.press(&mut pencil, (2, 2), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();
    assert_eq!(
        painted(&document),
        rows(&[".....", ".##..", "..#..", ".....", "....."])
    );

    // Generated brushes change their angle, keeping their pattern.
    let mut line = Brush::new(BrushType::Line, 5, 30);
    line.set_pattern_origin((3, 4));
    for (transform, angle) in [
        (BrushTransform::FlipX, 150),
        (BrushTransform::FlipY, 330),
        (BrushTransform::FlipDiagonal, 60),
        (BrushTransform::Rotate, 120),
    ] {
        let mut brush = line.clone();
        brush.transform(transform).unwrap();
        assert_eq!(brush.angle(), angle, "{transform:?}");
        assert_eq!((brush.kind(), brush.size()), (BrushType::Line, 5));
        assert_eq!(brush.pattern_origin(), (3, 4));
        assert_eq!(mask(&brush), mask(&Brush::new(BrushType::Line, 5, angle)));
    }
    // A diagonal flip or a quarter turn stands a level line upright, and a
    // second diagonal flip lays it down again.
    let level = Brush::new(BrushType::Line, 5, 0);
    let transposed: Vec<String> = (0..5)
        .map(|x| {
            mask(&level)
                .iter()
                .map(|row| row.as_bytes()[x] as char)
                .collect()
        })
        .collect();
    assert_ne!(transposed, mask(&level));
    let mut upright = level.clone();
    upright.transform(BrushTransform::Rotate).unwrap();
    assert_eq!(mask(&upright), transposed);
    let mut upright = level.clone();
    upright.transform(BrushTransform::FlipDiagonal).unwrap();
    assert_eq!(mask(&upright), transposed);
    upright.transform(BrushTransform::FlipDiagonal).unwrap();
    assert_eq!(upright, level);
}
