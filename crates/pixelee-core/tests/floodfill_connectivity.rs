// SPDX-License-Identifier: GPL-2.0-only

//! 8-connected flood fill (P27).

use pixelee_core::floodfill::{Connectivity, flood_fill_connected};
use std::collections::BTreeSet;

fn fill(rows: &[&str], start: (i32, i32), connectivity: Connectivity) -> Vec<String> {
    let cells: Vec<Vec<char>> = rows.iter().map(|row| row.chars().collect()).collect();
    let (width, height) = (cells[0].len() as u16, cells.len() as u16);
    let mut filled = BTreeSet::new();
    flood_fill_connected(
        width,
        height,
        start,
        true,
        connectivity,
        |x, y| cells[y as usize][x as usize] == '#',
        |x1, y, x2| {
            for x in x1..=x2 {
                assert!(filled.insert((x, y)), "{x},{y} filled twice");
            }
        },
    );
    (0..height as i32)
        .map(|y| {
            (0..width as i32)
                .map(|x| {
                    if filled.contains(&(x, y)) {
                        '*'
                    } else {
                        cells[y as usize][x as usize]
                    }
                })
                .collect()
        })
        .collect()
}

#[test]
fn eight_connected_fills_reach_diagonal_pixels_up_to_the_edges() {
    let rows = ["#..#", ".##.", "#..#", "...#"];
    assert_eq!(
        fill(&rows, (1, 1), Connectivity::Four),
        ["#..#", ".**.", "#..#", "...#"]
    );
    // Diagonals at both ends of a run, clamped at the left and right edges.
    assert_eq!(
        fill(&rows, (1, 1), Connectivity::Eight),
        ["*..*", ".**.", "*..*", "...*"]
    );
    // From a corner pixel the fill reaches back the same way.
    assert_eq!(
        fill(&rows, (3, 3), Connectivity::Eight),
        ["*..*", ".**.", "*..*", "...*"]
    );
    assert_eq!(
        fill(&rows, (3, 3), Connectivity::Four),
        ["#..#", ".##.", "#..*", "...*"]
    );
}
