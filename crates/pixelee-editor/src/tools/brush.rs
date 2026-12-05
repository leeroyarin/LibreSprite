// SPDX-License-Identifier: GPL-2.0-only

use crate::{Command, Point, Tool, ToolContext, line};

/// A one-pixel freehand brush that paints the current color or erases.
pub struct Brush {
    eraser: bool,
    last: Option<Point>,
}

impl Brush {
    pub fn pencil() -> Self {
        Self {
            eraser: false,
            last: None,
        }
    }

    pub fn eraser() -> Self {
        Self {
            eraser: true,
            last: None,
        }
    }

    fn stroke(&mut self, context: &ToolContext, to: Point) -> Vec<Command> {
        let from = self.last.replace(to).unwrap_or(to);
        let color = if self.eraser { [0; 4] } else { context.color };
        vec![Command::Paint {
            points: line(from, to),
            color,
        }]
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
        self.last = None;
        self.stroke(context, at)
    }

    fn drag(&mut self, context: &ToolContext, at: Point) -> Vec<Command> {
        self.stroke(context, at)
    }

    fn release(&mut self, _context: &ToolContext, _at: Point) -> Vec<Command> {
        self.last = None;
        Vec::new()
    }
}
