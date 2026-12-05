// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::Depth;
use pixelee_core::floodfill::{flood_fill, pixels_match};
use std::collections::BTreeSet;

/// Fills a character grid from `start` and draws the filled pixels as `*`.
fn fill(rows: &[&str], start: (i32, i32), contiguous: bool) -> Vec<String> {
    let cells: Vec<Vec<char>> = rows.iter().map(|row| row.chars().collect()).collect();
    let (width, height) = (cells[0].len() as u16, cells.len() as u16);
    let seed = cells
        .get(start.1 as usize)
        .and_then(|row| row.get(start.0 as usize))
        .copied();
    let mut filled = BTreeSet::new();
    let mut runs = 0;
    flood_fill(
        width,
        height,
        start,
        contiguous,
        |x, y| Some(cells[y as usize][x as usize]) == seed,
        |x1, y, x2| {
            assert!(x1 <= x2);
            runs += 1;
            for x in x1..=x2 {
                assert!(filled.insert((x, y)), "{x},{y} filled twice");
            }
        },
    );
    assert!(runs <= filled.len());
    cells
        .iter()
        .enumerate()
        .map(|(y, row)| {
            row.iter()
                .enumerate()
                .map(|(x, cell)| {
                    if filled.contains(&(x as i32, y as i32)) {
                        '*'
                    } else {
                        *cell
                    }
                })
                .collect()
        })
        .collect()
}

#[test]
fn contiguous_fills_stay_inside_four_connected_areas() {
    let rows = [
        "....#....",
        "....#....",
        "#####..#.",
        "...#.#...",
        "...#..#..",
    ];
    assert_eq!(
        fill(&rows, (0, 0), true),
        [
            "****#....",
            "****#....",
            "#####..#.",
            "...#.#...",
            "...#..#..",
        ]
    );
    // Diagonal gaps do not connect areas.
    assert_eq!(
        fill(&rows, (4, 3), true),
        [
            "....#....",
            "....#....",
            "#####..#.",
            "...#*#...",
            "...#**#..",
        ]
    );
    assert_eq!(
        fill(&rows, (8, 0), true),
        [
            "....#****",
            "....#****",
            "#####**#*",
            "...#.#***",
            "...#..#**",
        ]
    );
}

#[test]
fn non_contiguous_fills_every_match() {
    assert_eq!(
        fill(&["#.#", ".#.", "#.#"], (0, 0), false),
        ["*.*", ".*.", "*.*"]
    );
}

#[test]
fn starts_outside_the_area_fill_nothing() {
    for start in [(-1, 0), (0, -1), (3, 0), (0, 3)] {
        assert_eq!(fill(&["...", "...", "..."], start, true), ["..."; 3]);
        assert_eq!(fill(&["...", "...", "..."], start, false), ["..."; 3]);
    }
}

#[test]
fn rgba_pixels_compare_each_channel_and_treat_transparency_as_equal() {
    let rgba = Depth::Rgba;
    assert!(pixels_match(rgba, &[1, 2, 3, 4], &[1, 2, 3, 4], 0));
    assert!(!pixels_match(rgba, &[1, 2, 3, 4], &[1, 2, 3, 5], 0));
    assert!(pixels_match(rgba, &[9, 9, 9, 0], &[200, 0, 50, 0], 0));
    assert!(pixels_match(
        rgba,
        &[10, 20, 30, 255],
        &[15, 15, 35, 250],
        5
    ));
    assert!(!pixels_match(
        rgba,
        &[10, 20, 30, 255],
        &[16, 20, 30, 255],
        5
    ));
    assert!(!pixels_match(rgba, &[0, 0, 0, 0], &[0, 0, 0, 1], 0));
}

#[test]
fn grayscale_and_indexed_pixels_compare_their_values() {
    assert!(pixels_match(Depth::Grayscale, &[7, 0], &[90, 0], 0));
    assert!(pixels_match(Depth::Grayscale, &[100, 255], &[103, 252], 3));
    assert!(!pixels_match(Depth::Grayscale, &[100, 255], &[104, 255], 3));
    assert!(pixels_match(Depth::Indexed, &[4], &[4], 0));
    assert!(!pixels_match(Depth::Indexed, &[4], &[5], 0));
    assert!(pixels_match(Depth::Indexed, &[4], &[6], 2));
    // Index 0 has no special meaning for indexed comparisons.
    assert!(!pixels_match(Depth::Indexed, &[0], &[1], 0));
}
