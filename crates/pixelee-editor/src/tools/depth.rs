// SPDX-License-Identifier: GPL-2.0-only

//! The Six Surface depth tools. They show only while the studio is open, and their ink is a
//! no-op: the studio runs their strokes with [`crate::Session::depth_stroke`].

use pixelee_core::{Brush as Shape, BrushType, Rgba};
use pixelee_model3d::Face;

use crate::easymetric::{DepthStroke, DepthTool};
use crate::{Button, Command, Position, Tool, ToolContext, ToolGroup, ToolSettings};

/// Toolbar group of the depth tools.
pub const STUDIO_GROUP: &str = "easymetric_depth_tools";
/// The tool picked when the studio closes with a depth tool active.
pub const STUDIO_EXIT_TOOL: &str = "pencil";

/// A depth tool in the toolbar. Used outside the studio it paints nothing and records no step.
pub struct StudioTool {
    kind: DepthTool,
    shape: Shape,
}

impl StudioTool {
    pub fn new(kind: DepthTool) -> Self {
        let size = kind.default_size().unwrap_or(1);
        Self {
            kind,
            shape: Shape::new(BrushType::Circle, size, 0),
        }
    }

    pub fn kind(&self) -> DepthTool {
        self.kind
    }

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    /// The stroke this tool makes in `face` on `frame` with `button`, from its brush settings.
    pub fn stroke(
        &self,
        face: Face,
        frame: u16,
        button: Button,
        foreground: Rgba,
        background: Rgba,
    ) -> DepthStroke {
        DepthStroke {
            tool: self.kind,
            face,
            frame,
            button,
            size: self.shape.size(),
            square: self.shape.kind() == BrushType::Square,
            foreground,
            background,
        }
    }
}

impl Tool for StudioTool {
    fn id(&self) -> &'static str {
        self.kind.id()
    }

    fn label(&self) -> &'static str {
        self.kind.label()
    }

    fn group(&self) -> ToolGroup {
        ToolGroup::Paint
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            brush: self.kind.default_size().map(|_| &mut self.shape),
            ..ToolSettings::default()
        }
    }

    /// No shortcut.
    fn key(&self) -> char {
        '\0'
    }

    fn edits(&self) -> bool {
        false
    }

    fn press(&mut self, _context: &ToolContext, _at: Position) -> Vec<Command> {
        Vec::new()
    }

    fn drag(&mut self, _context: &ToolContext, _at: Position) -> Vec<Command> {
        Vec::new()
    }
}

/// The studio-only tools, in toolbar order.
pub fn studio() -> Vec<Box<dyn Tool>> {
    DepthTool::ALL
        .into_iter()
        .map(|kind| Box::new(StudioTool::new(kind)) as Box<dyn Tool>)
        .collect()
}

pub fn is_studio_tool(id: &str) -> bool {
    DepthTool::from_id(id).is_some()
}

/// The tool to keep active when the studio closes: [`STUDIO_EXIT_TOOL`] instead of a depth tool.
pub fn tool_after_studio(active: &str) -> &str {
    if is_studio_tool(active) {
        STUDIO_EXIT_TOOL
    } else {
        active
    }
}
