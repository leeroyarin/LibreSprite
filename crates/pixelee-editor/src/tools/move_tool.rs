// SPDX-License-Identifier: GPL-2.0-only

//! The Move tool, ported from LibreSprite's `MovingCelState`
//! (`src/app/ui/editor/moving_cel_state.cpp`), with aseprite2's multi-cel
//! routing.

use crate::commands::range::range_movement_error;
use crate::commands::transform::cel_movement_error;
use crate::{Command, Position, Tool, ToolContext};

/// Moves the current cel, the cels linked to it, and the shown selection.
/// Background, hidden, locked and empty cels do not move. With a Timeline
/// range, every movable cel of the range moves instead, whatever the
/// current layer is, and the release snaps them to the move grid.
#[derive(Clone, Debug, Default)]
pub struct MoveTool {
    start: Position,
    active: bool,
}

impl MoveTool {
    fn offset(&self, context: &ToolContext, at: Position) -> (i32, i32) {
        let (mut dx, mut dy) = (at.0 - self.start.0, at.1 - self.start.1);
        if context.modifiers.lock_axis {
            if dx.abs() < dy.abs() {
                dx = 0;
            } else {
                dy = 0;
            }
        }
        (dx, dy)
    }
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
        self.active = match context.range {
            Some(range) => {
                range_movement_error(context.sprite, range, context.layer, context.frame).is_none()
            }
            None => cel_movement_error(context.sprite, context.frame, context.layer).is_none(),
        };
        // A press that cannot move reports why once.
        vec![Command::MoveCel {
            dx: 0,
            dy: 0,
            snap: false,
        }]
    }

    fn drag(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        if !self.active {
            return Vec::new();
        }
        let (dx, dy) = self.offset(context, at);
        vec![Command::MoveCel {
            dx,
            dy,
            snap: false,
        }]
    }

    fn release(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        let (dx, dy) = self.offset(context, at);
        if !self.active || (dx, dy) == (0, 0) {
            return Vec::new();
        }
        vec![Command::MoveCel { dx, dy, snap: true }]
    }
}
