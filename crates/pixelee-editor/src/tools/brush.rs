// SPDX-License-Identifier: GPL-2.0-only

use crate::{Command, Point, Tool, ToolContext};
use pixelee_core::{Brush as Shape, Freehand, FreehandAlgorithm, Rgba, Sprite};

/// A freehand tool that stamps a brush shape along the pointer path, painting
/// the current color or erasing.
pub struct Brush {
    eraser: bool,
    shape: Shape,
    algorithm: FreehandAlgorithm,
    stroke: Freehand,
}

impl Brush {
    pub fn pencil() -> Self {
        Self::new(false)
    }

    pub fn eraser() -> Self {
        Self::new(true)
    }

    fn new(eraser: bool) -> Self {
        let shape = Shape::default();
        let algorithm = FreehandAlgorithm::default();
        Self {
            eraser,
            stroke: Freehand::new(algorithm, shape.size()),
            shape,
            algorithm,
        }
    }

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// Takes effect at the next press.
    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
    }

    pub fn algorithm(&self) -> FreehandAlgorithm {
        self.algorithm
    }

    /// Takes effect at the next press.
    pub fn set_algorithm(&mut self, algorithm: FreehandAlgorithm) {
        self.algorithm = algorithm;
    }
}

/// Stamps `shape` at each center and returns the covered canvas pixels once
/// each, row by row.
pub(crate) fn stamp(sprite: &Sprite, shape: &Shape, centers: &[(i32, i32)]) -> Vec<Point> {
    let bounds = shape.bounds();
    let (Some(left), Some(top), Some(right), Some(bottom)) = (
        centers.iter().map(|center| center.0).min(),
        centers.iter().map(|center| center.1).min(),
        centers.iter().map(|center| center.0).max(),
        centers.iter().map(|center| center.1).max(),
    ) else {
        return Vec::new();
    };
    let area = Area::new(
        sprite,
        left + bounds.x,
        top + bounds.y,
        right + bounds.x + i32::from(bounds.w) - 1,
        bottom + bounds.y + i32::from(bounds.h) - 1,
    );
    let Some(mut area) = area else {
        return Vec::new();
    };
    for &(x, y) in centers {
        shape.stamp(x, y, |x1, y, x2| area.hline(x1, y, x2));
    }
    area.points()
}

/// Marks horizontal runs inside a canvas rectangle and lists the marked pixels.
pub(crate) struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    covered: Vec<bool>,
}

impl Area {
    /// The rectangle is clipped to the canvas; `None` when nothing is left.
    pub(crate) fn new(
        sprite: &Sprite,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    ) -> Option<Self> {
        let (left, top) = (left.max(0), top.max(0));
        let right = right.min(i32::from(sprite.width) - 1);
        let bottom = bottom.min(i32::from(sprite.height) - 1);
        if left > right || top > bottom {
            return None;
        }
        let size = (right - left + 1) as usize * (bottom - top + 1) as usize;
        Some(Self {
            left,
            top,
            right,
            bottom,
            covered: vec![false; size],
        })
    }

    pub(crate) fn hline(&mut self, x1: i32, y: i32, x2: i32) {
        let (x1, x2) = (x1.min(x2).max(self.left), x1.max(x2).min(self.right));
        if (self.top..=self.bottom).contains(&y) && x1 <= x2 {
            let width = (self.right - self.left + 1) as usize;
            let row = (y - self.top) as usize * width;
            self.covered[row + (x1 - self.left) as usize..=row + (x2 - self.left) as usize]
                .fill(true);
        }
    }

    pub(crate) fn points(&self) -> Vec<Point> {
        let width = (self.right - self.left + 1) as usize;
        self.covered
            .iter()
            .enumerate()
            .filter(|(_, covered)| **covered)
            .map(|(index, _)| {
                (
                    (self.left + (index % width) as i32) as u16,
                    (self.top + (index / width) as i32) as u16,
                )
            })
            .collect()
    }
}

/// One paint command, or none when no pixel is covered.
pub(crate) fn paint(points: Vec<Point>, color: Rgba) -> Vec<Command> {
    if points.is_empty() {
        return Vec::new();
    }
    vec![Command::Paint { points, color }]
}

impl Brush {
    fn paint(&self, context: &ToolContext, centers: &[(i32, i32)]) -> Vec<Command> {
        let color = if self.eraser { [0; 4] } else { context.color };
        paint(stamp(context.sprite, &self.shape, centers), color)
    }
}

impl Tool for Brush {
    fn id(&self) -> &'static str {
        if self.eraser { "eraser" } else { "pencil" }
    }

    fn label(&self) -> &'static str {
        if self.eraser { "Eraser" } else { "Pencil" }
    }

    fn key(&self) -> char {
        if self.eraser { 'e' } else { 'b' }
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, at: Point) -> Vec<Command> {
        self.stroke = Freehand::new(self.algorithm, self.shape.size());
        let centers = self.stroke.press(i32::from(at.0), i32::from(at.1));
        self.paint(context, &centers)
    }

    fn drag(&mut self, context: &ToolContext, at: Point) -> Vec<Command> {
        let centers = self.stroke.movement(i32::from(at.0), i32::from(at.1));
        self.paint(context, &centers)
    }

    fn release(&mut self, context: &ToolContext, _at: Point) -> Vec<Command> {
        let centers = self.stroke.release();
        self.paint(context, &centers)
    }
}
