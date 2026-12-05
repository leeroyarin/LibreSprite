// SPDX-License-Identifier: GPL-2.0-only

use crate::{Command, Point, Tool, ToolContext};
use pixelee_core::{Brush as Shape, Freehand, FreehandAlgorithm};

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

    /// Stamps the brush at each center and returns the covered canvas pixels once each.
    fn paint(&self, context: &ToolContext, centers: &[(i32, i32)]) -> Vec<Command> {
        let bounds = self.shape.bounds();
        let (Some(left), Some(top), Some(right), Some(bottom)) = (
            centers.iter().map(|center| center.0).min(),
            centers.iter().map(|center| center.1).min(),
            centers.iter().map(|center| center.0).max(),
            centers.iter().map(|center| center.1).max(),
        ) else {
            return Vec::new();
        };
        let left = (left + bounds.x).max(0);
        let top = (top + bounds.y).max(0);
        let right =
            (right + bounds.x + i32::from(bounds.w) - 1).min(i32::from(context.sprite.width) - 1);
        let bottom =
            (bottom + bounds.y + i32::from(bounds.h) - 1).min(i32::from(context.sprite.height) - 1);
        if left > right || top > bottom {
            return Vec::new();
        }
        let width = (right - left + 1) as usize;
        let mut covered = vec![false; width * (bottom - top + 1) as usize];
        for &(x, y) in centers {
            self.shape.stamp(x, y, |x1, y, x2| {
                let (x1, x2) = (x1.max(left), x2.min(right));
                if (top..=bottom).contains(&y) && x1 <= x2 {
                    let row = (y - top) as usize * width;
                    covered[row + (x1 - left) as usize..=row + (x2 - left) as usize].fill(true);
                }
            });
        }
        let points: Vec<Point> = covered
            .iter()
            .enumerate()
            .filter(|(_, covered)| **covered)
            .map(|(index, _)| {
                (
                    (left + (index % width) as i32) as u16,
                    (top + (index / width) as i32) as u16,
                )
            })
            .collect();
        if points.is_empty() {
            return Vec::new();
        }
        let color = if self.eraser { [0; 4] } else { context.color };
        vec![Command::Paint { points, color }]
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
