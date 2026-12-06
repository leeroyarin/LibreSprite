// SPDX-License-Identifier: GPL-2.0-only

//! The Move tool, ported from LibreSprite's `MovingCelState`
//! (`src/app/ui/editor/moving_cel_state.cpp`).

use crate::commands::transform::cel_movement_error;
use crate::{Command, Position, Tool, ToolContext};

/// Moves the current cel, the cels linked to it, and the shown selection.
/// Background, hidden, locked and empty cels do not move.
#[derive(Clone, Debug, Default)]
pub struct MoveTool {
    start: Position,
    active: bool,
}

impl Tool for MoveTool {
    fn id(&self) -> &'static str {
        "move"
    }

    fn label(&self) -> &'static str {
        "Move Tool"
    }

    fn key(&self) -> char {
        'v'
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.start = at;
        self.active = cel_movement_error(context.sprite, context.frame, context.layer).is_none();
        // An unmovable cel reports why once, at the press.
        vec![Command::MoveCel { dx: 0, dy: 0 }]
    }

    fn drag(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        if !self.active {
            return Vec::new();
        }
        let (mut dx, mut dy) = (at.0 - self.start.0, at.1 - self.start.1);
        if context.modifiers.lock_axis {
            if dx.abs() < dy.abs() {
                dx = 0;
            } else {
                dy = 0;
            }
        }
        vec![Command::MoveCel { dx, dy }]
    }
}
