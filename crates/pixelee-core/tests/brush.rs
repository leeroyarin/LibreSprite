// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked from LibreSprite's C++ algorithms by hand
//! (`src/doc/brush.cpp`, `src/doc/algo.cpp`, `src/doc/algorithm/polygon.cpp`,
//! `src/app/tools/intertwiners.h`).

use pixelee_core::brush::{self, MAX_SIZE, MIN_SIZE};
use pixelee_core::{Brush, BrushType, Freehand, FreehandAlgorithm, Rect};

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

fn line(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let mut points = Vec::new();
    brush::line(from.0, from.1, to.0, to.1, |x, y| points.push((x, y)));
    points
}

#[test]
fn one_pixel_brushes_are_a_single_pixel_of_any_type_and_angle() {
    for kind in [BrushType::Circle, BrushType::Square, BrushType::Line] {
        let brush = Brush::new(kind, 1, 45);
        assert_eq!(mask(&brush), ["#"]);
        assert_eq!(
            brush.bounds(),
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1
            }
        );
    }
}

#[test]
fn circles_use_the_even_diameter_ellipse_fill() {
    let expected: [&[&str]; 5] = [
        &["##", "##"],
        &[".#.", "###", ".#."],
        &[".##.", "####", "####", ".##."],
        &[".###.", "#####", "#####", "#####", ".###."],
        &[".####.", "######", "######", "######", "######", ".####."],
    ];
    for (size, rows) in (2..).zip(expected) {
        let brush = Brush::new(BrushType::Circle, size, 0);
        assert_eq!(mask(&brush), rows, "circle {size}");
    }
    let bounds = Brush::new(BrushType::Circle, 4, 0).bounds();
    assert_eq!((bounds.x, bounds.y, bounds.w, bounds.h), (-2, -2, 4, 4));
    let bounds = Brush::new(BrushType::Circle, 5, 0).bounds();
    assert_eq!((bounds.x, bounds.y, bounds.w, bounds.h), (-2, -2, 5, 5));
}

#[test]
fn large_circles_are_symmetric_and_touch_every_edge() {
    for size in [7, 16, 33, 256] {
        let brush = Brush::new(BrushType::Circle, size, 0);
        let side = i32::from(size);
        for y in 0..side {
            for x in 0..side {
                assert_eq!(brush.contains(x, y), brush.contains(side - 1 - x, y));
                assert_eq!(brush.contains(x, y), brush.contains(x, side - 1 - y));
            }
        }
        let middle = side / 2;
        assert!(brush.contains(0, middle) && brush.contains(side - 1, middle));
        assert!(brush.contains(middle, 0) && brush.contains(middle, side - 1));
        assert!(!brush.contains(0, 0));
    }
}

#[test]
fn squares_fill_unless_rotated() {
    assert_eq!(mask(&Brush::new(BrushType::Square, 3, 0)), ["###"; 3]);
    // Brushes of two pixels or less ignore the angle.
    assert_eq!(mask(&Brush::new(BrushType::Square, 2, 30)), ["##"; 2]);
}

#[test]
fn rotated_squares_grow_the_mask_and_fill_the_rotated_polygon() {
    // side = (int)sqrt(2 * 4 * 4) + 2 = 7, r = 2, sa = ca = (int)(2 * 0.7071 + 0.5) = 1.
    let brush = Brush::new(BrushType::Square, 4, 45);
    assert_eq!(
        mask(&brush),
        [
            ".......", "...#...", "..###..", ".#####.", "..###..", "...#...", ".......",
        ]
    );
    assert_eq!(
        brush.bounds(),
        Rect {
            x: -3,
            y: -3,
            w: 7,
            h: 7
        }
    );
    // At 180 degrees, ca = (int)(-2 + 0.5) = -1 truncates toward zero, so the square shrinks.
    assert_eq!(
        mask(&Brush::new(BrushType::Square, 4, 180)),
        [
            ".......", ".......", "..###..", "..###..", "..###..", ".......", ".......",
        ]
    );
}

#[test]
fn lines_follow_the_angle_with_c_rounding() {
    assert_eq!(
        mask(&Brush::new(BrushType::Line, 5, 0)),
        [".....", ".....", "#####", ".....", "....."]
    );
    assert_eq!(
        mask(&Brush::new(BrushType::Line, 5, 90)),
        ["..#..", "..#..", "..#..", "..#..", "..#.."]
    );
    assert_eq!(
        mask(&Brush::new(BrushType::Line, 5, 45)),
        [".....", ".#...", "..#..", "...#.", "....."]
    );
    // cos(135) * 2 + 0.5 = -0.91 truncates to 0, which makes the line vertical.
    assert_eq!(
        mask(&Brush::new(BrushType::Line, 5, 135)),
        [".....", "..#..", "..#..", "..#..", "....."]
    );
    // The end point of an even-sized line falls outside the mask.
    assert_eq!(
        mask(&Brush::new(BrushType::Line, 4, 0)),
        ["....", "....", "####", "...."]
    );
}

#[test]
fn sizes_are_clamped_and_settings_are_kept() {
    let brush = Brush::new(BrushType::Line, 0, 30);
    assert_eq!(
        (brush.kind(), brush.size(), brush.angle()),
        (BrushType::Line, MIN_SIZE, 30)
    );
    let brush = Brush::new(BrushType::Square, 1000, 0);
    assert_eq!(brush.size(), MAX_SIZE);
    assert_eq!(brush.bounds().w, MAX_SIZE);
    let rotated = Brush::new(BrushType::Square, MAX_SIZE, 10);
    assert_eq!(rotated.bounds().w, 364);
    assert_eq!(Brush::default(), Brush::new(BrushType::Circle, 1, 0));
}

#[test]
fn spans_and_stamps_cover_exactly_the_mask() {
    let brush = Brush::new(BrushType::Circle, 4, 0);
    let mut covered = Vec::new();
    brush.stamp(10, 20, |x1, y, x2| {
        assert!(x1 <= x2);
        covered.extend((x1..=x2).map(|x| (x, y)));
    });
    let mut expected = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            if brush.contains(x, y) {
                expected.push((10 - 2 + x, 20 - 2 + y));
            }
        }
    }
    assert_eq!(covered, expected);
    assert_eq!(brush.spans().len(), 4);
}

#[test]
fn lines_match_allegro_in_every_octant() {
    assert_eq!(line((3, 3), (3, 3)), [(3, 3)]);
    assert_eq!(
        line((0, 0), (5, 2)),
        [(0, 0), (1, 0), (2, 1), (3, 1), (4, 2), (5, 2)]
    );
    // The direction changes which pixel is chosen.
    assert_eq!(
        line((0, 0), (4, 1)),
        [(0, 0), (1, 0), (2, 1), (3, 1), (4, 1)]
    );
    assert_eq!(
        line((4, 1), (0, 0)),
        [(4, 1), (3, 1), (2, 0), (1, 0), (0, 0)]
    );
    for (dx, dy) in [
        (7, 3),
        (3, 7),
        (7, -3),
        (3, -7),
        (-7, 3),
        (-3, 7),
        (-7, -3),
        (-3, -7),
        (5, 5),
        (-5, 5),
        (0, -4),
        (-4, 0),
    ] {
        let points = line((0, 0), (dx, dy));
        assert_eq!(points.first(), Some(&(0, 0)));
        assert_eq!(points.last(), Some(&(dx, dy)));
        assert_eq!(points.len() as i32, dx.abs().max(dy.abs()) + 1);
        assert!(points.windows(2).all(|pair| {
            (pair[0].0 - pair[1].0).abs() <= 1 && (pair[0].1 - pair[1].1).abs() <= 1
        }));
    }
}

#[test]
fn ellipse_fill_handles_thin_rectangles() {
    let mut runs = Vec::new();
    brush::ellipse_fill(2, 5, 2, 7, |x1, y, x2| runs.push((x1, y, x2)));
    assert_eq!(runs, [(2, 5, 2), (2, 6, 2), (2, 7, 2)]);
    runs.clear();
    brush::ellipse_fill(0, 0, 4, 1, |x1, y, x2| runs.push((x1, y, x2)));
    assert_eq!(runs, [(0, 1, 4), (0, 0, 4)]);
}

#[test]
fn polygons_round_crossings_and_close_the_bottom_row() {
    let mut runs = Vec::new();
    brush::polygon(&[(3, 1), (1, 3), (3, 5), (5, 3)], |x1, y, x2| {
        runs.push((x1, y, x2))
    });
    assert_eq!(
        runs,
        [(3, 1, 3), (2, 2, 4), (1, 3, 5), (2, 4, 4), (3, 5, 3)]
    );
    runs.clear();
    brush::polygon(&[], |x1, y, x2| runs.push((x1, y, x2)));
    assert!(runs.is_empty());
}

#[test]
fn regular_strokes_join_samples_with_lines() {
    let mut stroke = Freehand::new(FreehandAlgorithm::Regular, 3);
    assert_eq!(stroke.press(0, 0), [(0, 0)]);
    assert_eq!(
        stroke.movement(4, 1),
        [(0, 0), (1, 0), (2, 1), (3, 1), (4, 1)]
    );
    assert_eq!(stroke.movement(0, 0), line((4, 1), (0, 0)));
    assert!(stroke.release().is_empty());
}

#[test]
fn dots_draw_only_the_samples() {
    let mut stroke = Freehand::new(FreehandAlgorithm::Dots, 8);
    assert_eq!(stroke.press(1, 1), [(1, 1)]);
    assert_eq!(stroke.movement(9, 4), [(9, 4)]);
    assert!(stroke.release().is_empty());
}

#[test]
fn pixel_perfect_needs_a_one_pixel_brush() {
    let stroke = Freehand::new(FreehandAlgorithm::PixelPerfect, 2);
    assert_eq!(stroke.algorithm(), FreehandAlgorithm::Regular);
    let stroke = Freehand::new(FreehandAlgorithm::PixelPerfect, 1);
    assert_eq!(stroke.algorithm(), FreehandAlgorithm::PixelPerfect);
}

#[test]
fn pixel_perfect_drops_l_corners_once_the_next_pixel_decides() {
    let mut stroke = Freehand::new(FreehandAlgorithm::PixelPerfect, 1);
    assert_eq!(stroke.press(0, 0), [(0, 0)]);
    // (1, 0) may still become a corner.
    assert!(stroke.movement(1, 0).is_empty());
    assert_eq!(stroke.movement(1, 1), [(1, 1)]);
    assert!(stroke.movement(2, 1).is_empty());
    assert_eq!(stroke.movement(2, 2), [(2, 2)]);
    assert!(stroke.movement(2, 3).is_empty());
    assert_eq!(stroke.release(), [(2, 3)]);
    // A repeated sample adds nothing.
    let mut stroke = Freehand::new(FreehandAlgorithm::PixelPerfect, 1);
    stroke.press(4, 4);
    assert!(stroke.movement(4, 4).is_empty());
    assert!(stroke.release().is_empty());
}

/// LibreSprite's `IntertwineAsPixelPerfect::joinStroke` redraw after all samples.
fn libresprite_pixel_perfect(samples: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut pts: Vec<(i32, i32)> = vec![samples[0]];
    for pair in samples.windows(2) {
        brush::line(pair[0].0, pair[0].1, pair[1].0, pair[1].1, |x, y| {
            if pts.last() != Some(&(x, y)) {
                pts.push((x, y));
            }
        });
    }
    let mut drawn = Vec::new();
    let mut c = 0;
    while c < pts.len() {
        if c > 0
            && c + 1 < pts.len()
            && (pts[c - 1].0 == pts[c].0 || pts[c - 1].1 == pts[c].1)
            && (pts[c + 1].0 == pts[c].0 || pts[c + 1].1 == pts[c].1)
            && pts[c - 1].0 != pts[c + 1].0
            && pts[c - 1].1 != pts[c + 1].1
        {
            c += 1;
        }
        drawn.push(pts[c]);
        c += 1;
    }
    drawn
}

#[test]
fn pixel_perfect_strokes_match_the_full_redraw() {
    let mut seed = 0x2545_f491_u32;
    let mut next = |range: i32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % range as u32) as i32
    };
    for _ in 0..500 {
        let count = 1 + next(12) as usize;
        let mut samples = vec![(next(20), next(20))];
        for _ in 1..count {
            let &(x, y) = samples.last().unwrap();
            samples.push((x + next(7) - 3, y + next(7) - 3));
        }
        let mut stroke = Freehand::new(FreehandAlgorithm::PixelPerfect, 1);
        let mut drawn = stroke.press(samples[0].0, samples[0].1);
        for (index, &(x, y)) in samples.iter().enumerate().skip(1) {
            drawn.extend(stroke.movement(x, y));
            // While drawing, only LibreSprite's tentative end pixel may be missing.
            let redraw = libresprite_pixel_perfect(&samples[..=index]);
            assert!(redraw.starts_with(&drawn) && redraw.len() - drawn.len() <= 1);
        }
        drawn.extend(stroke.release());
        assert_eq!(drawn, libresprite_pixel_perfect(&samples), "{samples:?}");
    }
}
