// SPDX-License-Identifier: GPL-2.0-only

use pixelee_core::Rect;

/// A canvas pixel position.
pub type Point = (u16, u16);

/// The smallest rectangle that contains both corners.
pub fn rect_between(from: Point, to: Point) -> Rect {
    Rect {
        x: i32::from(from.0.min(to.0)),
        y: i32::from(from.1.min(to.1)),
        w: from.0.abs_diff(to.0) + 1,
        h: from.1.abs_diff(to.1) + 1,
    }
}

pub(crate) fn contains(area: Rect, (x, y): Point) -> bool {
    (area.x..area.x + i32::from(area.w)).contains(&i32::from(x))
        && (area.y..area.y + i32::from(area.h)).contains(&i32::from(y))
}

/// The pixels of a Bresenham line, both ends included.
pub fn line(from: Point, to: Point) -> Vec<Point> {
    let (mut x, mut y) = (i32::from(from.0), i32::from(from.1));
    let (finish_x, finish_y) = (i32::from(to.0), i32::from(to.1));
    let dx = (finish_x - x).abs();
    let dy = -(finish_y - y).abs();
    let mut error = dx + dy;
    let mut points = Vec::new();
    loop {
        points.push((x as u16, y as u16));
        if x == finish_x && y == finish_y {
            return points;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += (finish_x - x).signum();
        }
        if doubled <= dx {
            error += dx;
            y += (finish_y - y).signum();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_include_both_ends_without_gaps() {
        assert_eq!(line((2, 2), (2, 2)), [(2, 2)]);
        let points = line((0, 0), (5, 2));
        assert_eq!(points.first(), Some(&(0, 0)));
        assert_eq!(points.last(), Some(&(5, 2)));
        assert_eq!(points.len(), 6);
        assert!(points.windows(2).all(|pair| {
            pair[0].0.abs_diff(pair[1].0) <= 1 && pair[0].1.abs_diff(pair[1].1) <= 1
        }));
    }

    #[test]
    fn rectangles_are_normalized() {
        let area = rect_between((5, 1), (2, 4));
        assert_eq!(
            area,
            Rect {
                x: 2,
                y: 1,
                w: 4,
                h: 4
            }
        );
        assert!(contains(area, (5, 4)));
        assert!(!contains(area, (6, 4)));
    }
}
