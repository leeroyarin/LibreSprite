// SPDX-License-Identifier: GPL-2.0-only

//! Symmetry drawing, ported from LibreSprite's `src/app/tools/symmetry.cpp`
//! and the mode choice in `src/app/ui/editor/tool_loop_impl.cpp`.

use crate::Position;

/// A rotational symmetry. It replaces the mirror axes when set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    None,
    /// One copy turned 180 degrees around the center.
    Half,
    /// Three copies, each turned 90 degrees clockwise from the last.
    Quarter,
}

/// The symmetry options of a document. Each mirror axis doubles the brush
/// points; LibreSprite's horizontal and vertical modes together are the
/// former "both" mode. `x` and `y` place the axes and the center. Like
/// LibreSprite, they are a pixel edge for odd brush sizes and a pixel
/// center for even ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Symmetry {
    /// Mirrors left and right of the vertical line at `x`.
    pub horizontal: bool,
    /// Mirrors above and below the horizontal line at `y`.
    pub vertical: bool,
    /// Mirrors across the "/" diagonal through (`x`, `y`).
    pub diagonal_45: bool,
    /// Mirrors across the "\" diagonal through (`x`, `y`).
    pub diagonal_135: bool,
    pub rotation: Rotation,
    pub x: i32,
    pub y: i32,
}

impl Symmetry {
    pub fn active(&self) -> bool {
        self.horizontal
            || self.vertical
            || self.diagonal_45
            || self.diagonal_135
            || self.rotation != Rotation::None
    }

    /// `point` followed by its copies, in LibreSprite's order. `brush` is
    /// the brush width and height, whose odd sizes shift the copies by one.
    pub fn points(&self, point: Position, (width, height): (u16, u16)) -> Vec<Position> {
        let (mx, my) = (self.x, self.y);
        let (ax, ay) = (i32::from(width % 2), i32::from(height % 2));
        let mut points = vec![point];
        match self.rotation {
            Rotation::Half => points.push((mx - (point.0 - mx + ax), my - (point.1 - my + ay))),
            Rotation::Quarter => {
                let mut previous = point;
                for _ in 0..3 {
                    let (dx, dy) = (previous.0 - mx, previous.1 - my);
                    previous = (mx - dy - ax, my + dx);
                    points.push(previous);
                }
            }
            Rotation::None => {
                let axes: [(bool, &dyn Fn(Position) -> Position); 4] = [
                    (self.horizontal, &|(x, y)| (mx - (x - mx + ax), y)),
                    (self.vertical, &|(x, y)| (x, my - (y - my + ay))),
                    (self.diagonal_45, &|(x, y)| {
                        (mx - (y - my) - ax, my - (x - mx) - ay)
                    }),
                    (self.diagonal_135, &|(x, y)| (mx + (y - my), my + (x - mx))),
                ];
                for (on, mirror) in axes {
                    if on {
                        let copies: Vec<_> = points.iter().map(|&point| mirror(point)).collect();
                        points.extend(copies);
                    }
                }
            }
        }
        points
    }
}
