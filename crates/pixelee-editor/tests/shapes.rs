// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::brush;
use pixelee_core::{Brush as Shape, BrushType, Depth, FreehandAlgorithm, Image, Rgba, Sprite};
use pixelee_editor::tools::{Contour, Curve, Polygon, ShapeTool, Spray};
use pixelee_editor::{Document, Modifiers, Tool};

const RED: Rgba = [255, 0, 0, 255];

fn document(width: u16, height: u16) -> Document {
    let image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    Document::new(Project::new(Sprite::from_image(image).unwrap()))
}

fn painted(document: &Document) -> Vec<String> {
    let sprite = document.sprite();
    let layer = document.layer().unwrap();
    let image = sprite.image(document.frame(), layer).unwrap();
    let cel = sprite.cel(document.frame(), layer).unwrap();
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

fn count(rows: &[String]) -> usize {
    rows.iter().map(|row| row.matches('#').count()).sum()
}

#[test]
fn move_origin_translates_a_preview_and_resumes_sizing_with_one_undo() {
    let mut document = document(12, 10);
    let mut rectangle = ShapeTool::filled_rectangle();
    document.press(&mut rectangle, (2, 2), RED).unwrap();
    document.drag(&mut rectangle, (4, 4), RED).unwrap();

    document.set_modifiers(Modifiers {
        move_origin: true,
        ..Modifiers::default()
    });
    document.drag(&mut rectangle, (7, 5), RED).unwrap();
    let moved = painted(&document);
    assert_eq!(moved[2], "............");
    assert_eq!(moved[3], ".....###....");
    assert_eq!(moved[5], ".....###....");

    document.set_modifiers(Modifiers::default());
    document.drag(&mut rectangle, (8, 5), RED).unwrap();
    document.release(&mut rectangle, RED).unwrap();
    let finished = painted(&document);
    assert_eq!(finished[3], ".....####...");
    assert_eq!(finished[4], ".....####...");
    assert_eq!(finished[5], ".....####...");
    assert!(document.undo().is_some());
    let reverted = document.sprite().render(0, None, false).unwrap();
    assert!((0..10).all(|y| (0..12).all(|x| reverted.pixel(x, y).unwrap()[3] == 0)));
}

#[test]
fn spray_stamps_random_points_within_its_width() {
    let mut document = document(41, 41);
    let mut spray = Spray::default();
    assert_eq!(
        (spray.id(), spray.width(), spray.speed()),
        ("spray", 16, 32)
    );
    spray.set_width(6);
    spray.set_speed(100);
    spray.set_seed(7);
    document.press(&mut spray, (20, 20), RED).unwrap();
    document.release(&mut spray, RED).unwrap();
    let rows = painted(&document);
    // 6 * 6 / 4 * 100% = 9 stamps of one pixel, some of which may coincide.
    assert!((1..=9).contains(&count(&rows)), "{rows:?}");
    for (y, row) in rows.iter().enumerate() {
        for (x, cell) in row.chars().enumerate() {
            if cell == '#' {
                let (dx, dy) = (x as f64 - 20.0, y as f64 - 20.0);
                assert!(dx.hypot(dy) <= 6.5, "{x},{y} is outside the spray width");
            }
        }
    }
}

#[test]
fn spray_repeats_with_the_same_seed_and_carries_fractions() {
    let run = |seed| {
        let mut document = document(41, 41);
        let mut spray = Spray::default();
        spray.set_seed(seed);
        // 4 * 4 / 4 * 10% = 0.4 stamps a sample, so samples alternate between none and one.
        spray.set_width(4);
        spray.set_speed(10);
        document.press(&mut spray, (20, 20), RED).unwrap();
        for _ in 0..9 {
            document.drag(&mut spray, (20, 20), RED).unwrap();
        }
        document.release(&mut spray, RED).unwrap();
        painted(&document)
    };
    assert_eq!(run(3), run(3));
    // The press and nine drags spray 19 times, which adds to 7.6 stamps.
    assert!((1..=7).contains(&count(&run(3))));
}

#[test]
fn spray_uses_its_brush() {
    let mut document = document(21, 21);
    let mut spray = Spray::default();
    spray.set_shape(Shape::new(BrushType::Square, 3, 0));
    spray.set_width(2);
    spray.set_speed(100);
    document.press(&mut spray, (10, 10), RED).unwrap();
    document.release(&mut spray, RED).unwrap();
    // Every stamp is a 3x3 square, so the result has at least nine pixels.
    assert!(count(&painted(&document)) >= 9);
}

#[test]
fn contour_outlines_while_drawing_and_fills_on_release() {
    let mut document = document(7, 7);
    let mut contour = Contour::default();
    assert_eq!((contour.id(), contour.key()), ("contour", 'd'));
    document.press(&mut contour, (1, 1), RED).unwrap();
    for point in [(5, 1), (5, 5), (1, 5)] {
        document.drag(&mut contour, point, RED).unwrap();
    }
    assert_eq!(
        painted(&document),
        [
            ".......", ".#####.", ".....#.", ".....#.", ".....#.", ".#####.", ".......",
        ]
    );
    document.release(&mut contour, RED).unwrap();
    assert_eq!(
        painted(&document),
        [
            ".......", ".#####.", ".#####.", ".#####.", ".#####.", ".#####.", ".......",
        ]
    );
    document.undo().unwrap();
    assert_eq!(count(&painted(&document)), 0, "one undo step");
}

#[test]
fn contour_fills_triangles_with_the_polygon_rule() {
    let mut document = document(7, 5);
    let mut contour = Contour::default();
    document.press(&mut contour, (3, 0), RED).unwrap();
    document.drag(&mut contour, (6, 4), RED).unwrap();
    document.drag(&mut contour, (0, 4), RED).unwrap();
    document.release(&mut contour, RED).unwrap();
    assert_eq!(
        painted(&document),
        // Edges from Allegro lines: (4, 1), (5, 2), (5, 3) on the right and
        // (2, 1), (1, 2), (1, 3) on the left; the GD fill spans 2-4, 2-5 and 1-5.
        ["...#...", "..###..", ".#####.", ".#####.", "#######"]
    );
}

#[test]
fn contour_dots_and_short_strokes_do_not_fill() {
    let mut dots = document(5, 5);
    let mut contour = Contour::default();
    contour.set_algorithm(FreehandAlgorithm::Dots);
    dots.press(&mut contour, (0, 0), RED).unwrap();
    dots.drag(&mut contour, (4, 0), RED).unwrap();
    dots.drag(&mut contour, (4, 4), RED).unwrap();
    dots.release(&mut contour, RED).unwrap();
    assert_eq!(count(&painted(&dots)), 3);

    let mut document = document(5, 1);
    let mut contour = Contour::default();
    contour.set_algorithm(FreehandAlgorithm::PixelPerfect);
    assert_eq!(contour.algorithm(), FreehandAlgorithm::Regular);
    document.press(&mut contour, (0, 0), RED).unwrap();
    document.drag(&mut contour, (4, 0), RED).unwrap();
    document.release(&mut contour, RED).unwrap();
    assert_eq!(painted(&document), ["#####"]);
}

/// Rows of `#` and `.` for the given pixels.
fn grid(width: i32, height: i32, pixels: &[(i32, i32)]) -> Vec<String> {
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| if pixels.contains(&(x, y)) { '#' } else { '.' })
                .collect()
        })
        .collect()
}

fn line(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let mut pixels = Vec::new();
    brush::line(from.0, from.1, to.0, to.1, |x, y| pixels.push((x, y)));
    pixels
}

/// Presses at `from`, drags through `points` and releases.
fn drag(document: &mut Document, tool: &mut dyn Tool, from: (u16, u16), points: &[(u16, u16)]) {
    document.press(tool, from, RED).unwrap();
    for &point in points {
        document.drag(tool, point, RED).unwrap();
    }
    document.release(tool, RED).unwrap();
}

#[test]
fn shape_tools_match_libresprite_ids_and_keys() {
    let tools: Vec<Box<dyn Tool>> = vec![
        Box::new(ShapeTool::line()),
        Box::new(Curve::default()),
        Box::new(ShapeTool::rectangle()),
        Box::new(ShapeTool::filled_rectangle()),
        Box::new(ShapeTool::ellipse()),
        Box::new(ShapeTool::filled_ellipse()),
        Box::new(Polygon::default()),
    ];
    let ids: Vec<_> = tools.iter().map(|tool| (tool.id(), tool.key())).collect();
    assert_eq!(
        ids,
        [
            ("line", 'l'),
            ("curve", 'l'),
            ("rectangle", 'u'),
            ("filled_rectangle", 'u'),
            ("ellipse", 'u'),
            ("filled_ellipse", 'u'),
            ("polygon", 'd'),
        ]
    );
    assert!(tools.iter().all(|tool| tool.edits()));
    let registered: Vec<_> = pixelee_editor::tools::all()
        .iter()
        .map(|tool| tool.id())
        .collect();
    for (id, _) in ids {
        assert!(registered.contains(&id), "{id} is registered");
    }
    // The fill setting only matters for rectangles and ellipses.
    let mut line = ShapeTool::line();
    line.set_filled(true);
    assert!(!line.filled());
    assert!(ShapeTool::filled_ellipse().filled());
    assert!(!ShapeTool::ellipse().filled());
}

#[test]
fn lines_redraw_from_the_gesture_start_while_dragging() {
    let mut document = document(5, 2);
    let mut tool = ShapeTool::line();
    document.press(&mut tool, (0, 0), RED).unwrap();
    document.drag(&mut tool, (4, 1), RED).unwrap();
    assert_eq!(painted(&document), ["##...", "..###"]);
    // The earlier line is put back, not kept.
    document.drag(&mut tool, (4, 0), RED).unwrap();
    assert_eq!(painted(&document), ["#####", "....."]);
    document.release(&mut tool, RED).unwrap();
    assert_eq!(painted(&document), ["#####", "....."]);
    document.undo().unwrap();
    assert_eq!(count(&painted(&document)), 0, "one undo step");
}

#[test]
fn redrawing_keeps_pixels_painted_before_the_gesture() {
    let mut document = document(5, 1);
    drag(&mut document, &mut ShapeTool::line(), (0, 0), &[(1, 0)]);
    let mut tool = ShapeTool::line();
    document.press(&mut tool, (4, 0), RED).unwrap();
    document.drag(&mut tool, (0, 0), RED).unwrap();
    document.drag(&mut tool, (3, 0), RED).unwrap();
    document.release(&mut tool, RED).unwrap();
    assert_eq!(painted(&document), ["##.##"]);
}

#[test]
fn square_aspect_snaps_lines_by_angle() {
    let snapped = |from: (u16, u16), to: (u16, u16)| {
        let mut document = document(12, 12);
        document.set_modifiers(Modifiers {
            square_aspect: true,
            from_center: false,
            ..Modifiers::default()
        });
        drag(&mut document, &mut ShapeTool::line(), from, &[to]);
        painted(&document)
    };
    let expect = |from, to| grid(12, 12, &line(from, to));
    // atan(1 / 5) is 11.3 degrees, which snaps to horizontal.
    assert_eq!(snapped((0, 0), (5, 1)), expect((0, 0), (5, 0)));
    // 18.4 degrees snaps to the 2:1 slope using the longer side.
    assert_eq!(snapped((0, 0), (6, 2)), expect((0, 0), (6, 3)));
    // 36.9 degrees snaps to 45 using the shorter side.
    assert_eq!(snapped((0, 0), (4, 3)), expect((0, 0), (3, 3)));
    // 63.4 degrees keeps the 1:2 slope.
    assert_eq!(snapped((0, 0), (3, 6)), expect((0, 0), (3, 6)));
    // 76 degrees snaps to vertical.
    assert_eq!(snapped((0, 0), (1, 4)), expect((0, 0), (0, 4)));
    // Leftward and upward drags keep their direction.
    assert_eq!(snapped((5, 5), (0, 4)), expect((5, 5), (0, 5)));
    assert_eq!(snapped((6, 6), (3, 2)), expect((6, 6), (3, 3)));
}

#[test]
fn rectangles_follow_the_square_and_center_modifiers() {
    let mut document = document(7, 7);
    document.set_modifiers(Modifiers {
        square_aspect: false,
        from_center: true,
        ..Modifiers::default()
    });
    drag(
        &mut document,
        &mut ShapeTool::rectangle(),
        (3, 3),
        &[(5, 4)],
    );
    assert_eq!(
        painted(&document),
        [
            ".......", ".......", ".#####.", ".#...#.", ".#####.", ".......", ".......",
        ]
    );
    document.undo().unwrap();
    document.set_modifiers(Modifiers {
        square_aspect: true,
        from_center: true,
        ..Modifiers::default()
    });
    drag(
        &mut document,
        &mut ShapeTool::rectangle(),
        (3, 3),
        &[(5, 4)],
    );
    assert_eq!(
        painted(&document),
        [
            ".......", ".......", "..###..", "..#.#..", "..###..", ".......", ".......",
        ]
    );
    document.undo().unwrap();
    // Without the center option the square grows from the press point, by
    // the shorter side: (-4, 2) becomes (-2, 2).
    document.set_modifiers(Modifiers {
        square_aspect: true,
        from_center: false,
        ..Modifiers::default()
    });
    drag(
        &mut document,
        &mut ShapeTool::rectangle(),
        (4, 4),
        &[(0, 6)],
    );
    assert_eq!(
        painted(&document),
        [
            ".......", ".......", ".......", ".......", "..###..", "..#.#..", "..###..",
        ]
    );
}

#[test]
fn filled_rectangles_outline_while_dragging_and_fill_on_release() {
    let mut document = document(5, 5);
    let mut tool = ShapeTool::filled_rectangle();
    document.press(&mut tool, (0, 0), RED).unwrap();
    document.drag(&mut tool, (3, 3), RED).unwrap();
    assert_eq!(
        painted(&document),
        ["####.", "#..#.", "#..#.", "####.", "....."]
    );
    document.release(&mut tool, RED).unwrap();
    assert_eq!(
        painted(&document),
        ["####.", "####.", "####.", "####.", "....."]
    );
    document.undo().unwrap();
    assert_eq!(count(&painted(&document)), 0, "one undo step");

    // With a filled preview the fill shows while dragging.
    let mut tool = ShapeTool::rectangle();
    tool.set_filled(true);
    tool.set_preview_filled(true);
    document.press(&mut tool, (1, 1), RED).unwrap();
    document.drag(&mut tool, (3, 2), RED).unwrap();
    assert_eq!(
        painted(&document),
        [".....", ".###.", ".###.", ".....", "....."]
    );
}

#[test]
fn ellipses_outline_or_fill_between_the_corners() {
    let mut document = document(5, 5);
    drag(&mut document, &mut ShapeTool::ellipse(), (4, 4), &[(0, 0)]);
    assert_eq!(
        painted(&document),
        [".###.", "#...#", "#...#", "#...#", ".###."]
    );
    document.undo().unwrap();
    let mut tool = ShapeTool::filled_ellipse();
    document.press(&mut tool, (0, 0), RED).unwrap();
    document.drag(&mut tool, (4, 4), RED).unwrap();
    assert_eq!(
        painted(&document),
        [".###.", "#...#", "#...#", "#...#", ".###."],
        "the outline while dragging"
    );
    document.release(&mut tool, RED).unwrap();
    assert_eq!(
        painted(&document),
        [".###.", "#####", "#####", "#####", ".###."]
    );
}

#[test]
fn shapes_use_the_tool_brush() {
    let mut document = document(7, 7);
    let mut tool = ShapeTool::line();
    tool.set_shape(Shape::new(BrushType::Square, 3, 0));
    drag(&mut document, &mut tool, (1, 3), &[(5, 3)]);
    assert_eq!(
        painted(&document),
        [
            ".......", ".......", "#######", "#######", "#######", ".......", ".......",
        ]
    );
}

#[test]
fn curves_take_three_clicks_in_one_gesture() {
    let mut document = document(10, 8);
    let mut tool = Curve::default();
    // The first drag sets both ends.
    drag(&mut document, &mut tool, (0, 0), &[(9, 0)]);
    assert_eq!(painted(&document)[0], "##########");
    assert!(document.in_tool_gesture(), "the gesture stays open");
    // Moving without a button bends the curve through both control points.
    document.hover(&mut tool, (5, 7), RED).unwrap();
    let mut bent = Vec::new();
    brush::curve(&[(0, 0), (5, 7), (5, 7), (9, 0)], |x, y| bent.push((x, y)));
    assert_eq!(painted(&document), grid(10, 8, &bent));
    document.press(&mut tool, (5, 7), RED).unwrap();
    document.release(&mut tool, RED).unwrap();
    assert!(document.in_tool_gesture());
    // The third click moves only the second control point.
    document.hover(&mut tool, (9, 7), RED).unwrap();
    document.press(&mut tool, (9, 7), RED).unwrap();
    document.release(&mut tool, RED).unwrap();
    assert!(
        !document.in_tool_gesture(),
        "the third click ends the curve"
    );
    let mut done = Vec::new();
    brush::curve(&[(0, 0), (5, 7), (9, 7), (9, 0)], |x, y| done.push((x, y)));
    assert_eq!(painted(&document), grid(10, 8, &done));
    document.undo().unwrap();
    assert_eq!(count(&painted(&document)), 0, "one undo step");
}

#[test]
fn a_finished_gesture_starts_a_new_curve() {
    let mut document = document(6, 2);
    let mut tool = Curve::default();
    drag(&mut document, &mut tool, (0, 0), &[(5, 0)]);
    // Another tool or a cursor change ends the open gesture.
    document.finish();
    drag(&mut document, &mut tool, (0, 1), &[(5, 1)]);
    assert_eq!(painted(&document), ["######", "######"]);
    // Hovering over the canvas outside an open gesture does nothing.
    document.finish();
    assert!(
        document
            .hover(&mut tool, (2, 0), RED)
            .unwrap()
            .edits
            .is_empty()
    );
}

#[test]
fn polygons_add_corners_by_dragging_and_finish_with_a_click() {
    let mut document = document(7, 5);
    let mut tool = Polygon::default();
    drag(&mut document, &mut tool, (3, 0), &[(6, 4)]);
    assert!(document.in_tool_gesture());
    // As in LibreSprite, a move between clicks moves the last corner.
    document.hover(&mut tool, (0, 4), RED).unwrap();
    assert_eq!(
        painted(&document),
        ["...#...", "..#....", ".#.....", ".#.....", "#......"]
    );
    drag(&mut document, &mut tool, (0, 4), &[(6, 4)]);
    assert!(document.in_tool_gesture());
    // The outline is closed while drawing.
    assert_eq!(
        painted(&document),
        ["...#...", "..#.#..", ".#...#.", ".#...#.", "#######"]
    );
    // A click without moving finishes and fills the polygon.
    drag(&mut document, &mut tool, (6, 4), &[]);
    assert!(!document.in_tool_gesture());
    assert_eq!(
        painted(&document),
        ["...#...", "..###..", ".#####.", ".#####.", "#######"]
    );
    document.undo().unwrap();
    assert_eq!(count(&painted(&document)), 0, "one undo step");
}

#[test]
fn a_single_polygon_click_paints_one_point() {
    let mut document = document(3, 3);
    let mut tool = Polygon::default();
    drag(&mut document, &mut tool, (1, 1), &[]);
    assert!(!document.in_tool_gesture());
    assert_eq!(painted(&document), ["...", ".#.", "..."]);
}
