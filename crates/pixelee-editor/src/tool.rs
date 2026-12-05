// SPDX-License-Identifier: GPL-2.0-only

use crate::Point;
use pixelee_core::{Image, LayerId, Rect, Rgba, Sprite};

/// What a tool can read while it handles input.
pub struct ToolContext<'a> {
    pub sprite: &'a Sprite,
    pub frame: u16,
    pub layer: Option<LayerId>,
    pub color: Rgba,
    /// Optional composited RGBA pixels for the current frame.
    pub rendered: Option<&'a Image>,
}

/// A change that a tool asks the document to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Paints canvas points on the current cel. Points outside the selection are skipped.
    Paint { points: Vec<Point>, color: Rgba },
    /// Replaces the selection.
    Select(Option<Rect>),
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
}
