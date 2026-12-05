// SPDX-License-Identifier: GPL-2.0-only

use crate::Point;
use pixelee_core::{Image, LayerId, Mask, Rgba, Sprite};

/// What a tool can read while it handles input.
pub struct ToolContext<'a> {
    pub sprite: &'a Sprite,
    pub frame: u16,
    pub layer: Option<LayerId>,
    pub color: Rgba,
    /// Optional composited RGBA pixels for the current frame.
    pub rendered: Option<&'a Image>,
    pub modifiers: Modifiers,
    /// Whether this press continues a gesture held open between clicks.
    pub continues: bool,
}

/// Keys held during a gesture that change how shape tools draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    /// Keeps a square aspect, or snaps lines to 45 degree steps (Shift).
    pub square_aspect: bool,
    /// Draws from the press point as the center (Ctrl).
    pub from_center: bool,
    /// Adds to the selection instead of the selection tool's mode (Shift).
    pub add_selection: bool,
    /// Subtracts from the selection (Shift+Alt, or the secondary button).
    /// This wins over `add_selection`.
    pub subtract_selection: bool,
}

/// A change that a tool asks the document to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Paints canvas points on the current cel. Points outside the selection are skipped.
    Paint { points: Vec<Point>, color: Rgba },
    /// Puts canvas points of the current cel back to how they were when the
    /// gesture began, so a tool can redraw its preview.
    Restore(Vec<Point>),
    /// Shows `mask` as the selection.
    Select(Mask),
    /// Reports a color for the frontend to make current.
    Pick(Rgba),
}

/// A pointer tool. Press, drag, and release produce commands, and the
/// document runs them. All commands of one press-to-release gesture are one
/// undo step.
pub trait Tool {
    /// The LibreSprite tool ID, which profiles use for shortcuts.
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str;
    /// The default shortcut key.
    fn key(&self) -> char;
    /// Whether the tool changes the document. Gestures of other tools record no undo step.
    fn edits(&self) -> bool;
    fn press(&mut self, context: &ToolContext, at: Point) -> Vec<Command>;
    fn drag(&mut self, context: &ToolContext, at: Point) -> Vec<Command>;
    fn release(&mut self, _context: &ToolContext, _at: Point) -> Vec<Command> {
        Vec::new()
    }
    /// Whether the gesture stays open after the release, for tools that take
    /// several clicks. Pointer moves then go to `drag` and the next press
    /// continues the same undo step.
    fn holds_gesture(&self) -> bool {
        false
    }
}
