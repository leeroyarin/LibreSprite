// SPDX-License-Identifier: GPL-2.0-only

//! Expected values are worked from LibreSprite's C++ algorithms by hand
//! (`src/doc/algo.cpp` and `src/app/tools/intertwiners.h`).

use pixelee_core::brush;
use std::collections::BTreeSet;

/// Draws visited pixels into rows of `#` and `.`.
fn grid(width: i32, height: i32, pixels: &[(i32, i32)]) -> Vec<String> {
    let set: BTreeSet<_> = pixels.iter().copied().collect();
    assert!(
        set.iter()
            .all(|&(x, y)| (0..width).contains(&x) && (0..height).contains(&y)),
        "{set:?}"
    );
    (0..height)
        .map(|y| {
            (0..width)
                .map(|x| if set.contains(&(x, y)) { '#' } else { '.' })
                .collect()
        })
        .collect()
}

fn ellipse(x1: i32, y1: i32, x2: i32, y2: i32) -> Vec<(i32, i32)> {
    let mut pixels = Vec::new();
    brush::ellipse(x1, y1, x2, y2, |x, y| pixels.push((x, y)));
    pixels
}

#[test]
fn ellipse_outlines_use_the_even_diameter_adjustment() {
    assert_eq!(
        grid(5, 5, &ellipse(0, 0, 4, 4)),
        [".###.", "#...#", "#...#", "#...#", ".###."]
    );
    assert_eq!(
        grid(4, 4, &ellipse(0, 0, 3, 3)),
        [".##.", "#..#", "#..#", ".##."]
    );
    // Swapped corners draw the same pixels.
    let mut forward = ellipse(0, 0, 6, 4);
    let mut backward = ellipse(6, 4, 0, 0);
    forward.sort_unstable();
    backward.sort_unstable();
    forward.dedup();
    backward.dedup();
    assert_eq!(forward, backward);
}

#[test]
fn thin_ellipses_become_lines() {
    assert_eq!(grid(5, 2, &ellipse(0, 0, 4, 1)), ["#####", "#####"]);
    assert_eq!(grid(1, 3, &ellipse(0, 0, 0, 2)), ["#", "#", "#"]);
    assert_eq!(grid(2, 3, &ellipse(0, 0, 1, 2)), ["##", "##", "##"]);
}

#[test]
fn every_ellipse_outline_is_closed_and_symmetric() {
    for (w, h) in [(5, 9), (8, 3), (12, 12), (31, 17), (2, 6)] {
        let pixels = ellipse(0, 0, w - 1, h - 1);
        let set: BTreeSet<_> = pixels.iter().copied().collect();
        for &(x, y) in &set {
            assert!(set.contains(&(w - 1 - x, y)), "{w}x{h} mirrors in x");
            assert!(set.contains(&(x, h - 1 - y)), "{w}x{h} mirrors in y");
        }
        // Each pixel has an 8-connected neighbour, so the outline has no gaps.
        for &(x, y) in &set {
            let neighbours = (-1..=1)
                .flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
                .filter(|point| *point != (x, y) && set.contains(point))
                .count();
            assert!(neighbours >= 1, "{w}x{h} at {x},{y}");
        }
    }
}

#[test]
fn rectangles_draw_outlines_or_fill() {
    let mut outline = Vec::new();
    brush::rectangle((3, 3), (0, 0), false, |x, y| outline.push((x, y)));
    assert_eq!(grid(4, 4, &outline), ["####", "#..#", "#..#", "####"]);
    let mut filled = Vec::new();
    brush::rectangle((0, 3), (3, 0), true, |x, y| filled.push((x, y)));
    assert_eq!(grid(4, 4, &filled), ["####"; 4]);
    let mut point = Vec::new();
    brush::rectangle((2, 1), (2, 1), false, |x, y| point.push((x, y)));
    assert_eq!(grid(3, 2, &point), ["...", "..#"]);
}

#[test]
fn splines_step_like_allegro() {
    let mut segments = Vec::new();
    brush::spline([(0, 0), (3, 0), (6, 0), (9, 0)], |x1, y1, x2, y2| {
        segments.push((x1, y1, x2, y2))
    });
    // sqrt(3 + 3 + 3) * 1.2 rounds down to 3 points, raised to the minimum of 4.
    assert_eq!(segments, [(0, 0, 3, 0), (3, 0, 6, 0), (6, 0, 9, 0)]);

    segments.clear();
    brush::spline(
        [(0, 0), (100, 0), (100, 100), (0, 100)],
        |x1, y1, x2, y2| segments.push((x1, y1, x2, y2)),
    );
    // sqrt(300) * 1.2 = 20.78, so 20 points make 19 segments.
    assert_eq!(segments.len(), 19);
    assert_eq!(segments.first().map(|s| (s.0, s.1)), Some((0, 0)));
    assert_eq!(segments.last().map(|s| (s.2, s.3)), Some((0, 100)));
    assert!(
        segments
            .windows(2)
            .all(|pair| (pair[0].2, pair[0].3) == (pair[1].0, pair[1].1))
    );

    segments.clear();
    let far = (10_000, 10_000);
    brush::spline([(0, 0), far, (0, 0), far], |x1, y1, x2, y2| {
        segments.push((x1, y1, x2, y2))
    });
    assert_eq!(segments.len(), 63, "at most 64 points");
}

#[test]
fn curves_handle_one_to_four_control_points() {
    let mut pixels = Vec::new();
    brush::curve(&[(2, 1)], |x, y| pixels.push((x, y)));
    assert_eq!(pixels, [(2, 1)]);

    pixels.clear();
    brush::curve(&[(0, 0), (4, 1)], |x, y| pixels.push((x, y)));
    assert_eq!(pixels, [(0, 0), (1, 0), (2, 1), (3, 1), (4, 1)]);

    // Three points use the middle one twice.
    let mut three = Vec::new();
    brush::curve(&[(0, 0), (5, 9), (10, 0)], |x, y| three.push((x, y)));
    let mut four = Vec::new();
    brush::curve(&[(0, 0), (5, 9), (5, 9), (10, 0)], |x, y| four.push((x, y)));
    assert_eq!(three, four);
    assert_eq!(three.first(), Some(&(0, 0)));
    assert_eq!(three.last(), Some(&(10, 0)));

    pixels.clear();
    brush::curve(&[], |x, y| pixels.push((x, y)));
    assert!(pixels.is_empty());
}
