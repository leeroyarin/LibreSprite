// SPDX-License-Identifier: GPL-2.0-only

use crate::{Command, Point, Tool, ToolContext, rect_between};

/// Selects the rectangle between the press and the pointer.
#[derive(Default)]
pub struct RectangleSelect {
    start: Point,
}

impl Tool for RectangleSelect {
    fn id(&self) -> &'static str {
        "rectangular_marquee"
    }

    fn label(&self) -> &'static str {
        "Select"
    }

    fn key(&self) -> char {
        'm'
    }

    fn edits(&self) -> bool {
        false
    }

    fn press(&mut self, _context: &ToolContext, at: Point) -> Vec<Command> {
        self.start = at;
        vec![Command::Select(Some(rect_between(at, at)))]
    }

    fn drag(&mut self, _context: &ToolContext, at: Point) -> Vec<Command> {
        vec![Command::Select(Some(rect_between(self.start, at)))]
    }
}
