// SPDX-License-Identifier: GPL-2.0-only

//! Selection tools, following the selection ink in LibreSprite's
//! `src/app/tools/inks.h` and the tool loop in
//! `src/app/ui/editor/tool_loop_impl.cpp`.

use super::fill::{FillReference, flood};
use super::shapes::{lines, move_origin, two_points};
use crate::{Command, Position, Tool, ToolContext, ToolGroup, ToolSettings};
use pixelee_core::brush::ellipse_fill;
use pixelee_core::{Mask, Rect, SelectionMode};

/// The selection at the gesture start and how the gesture changes it.
#[derive(Default)]
struct Selecting {
    start: Mask,
    mode: SelectionMode,
    /// Whether the pointer moved. Like LibreSprite, a click without moving
    /// leaves the start selection, which deselects in the replace mode.
    moved: bool,
}

impl Selecting {
    /// Starts a gesture. As in LibreSprite, the replace mode and a hidden
    /// selection start from an empty mask, which is shown at once.
    fn begin(context: &ToolContext, mode: SelectionMode) -> (Self, Vec<Command>) {
        let modifiers = context.modifiers;
        let mode = if modifiers.subtract_selection {
            SelectionMode::Subtract
        } else if modifiers.intersect_selection {
            SelectionMode::Intersect
        } else if modifiers.add_selection {
            SelectionMode::Add
        } else {
            mode
        };
        let start = match (mode, context.sprite.selection().active()) {
            (
                SelectionMode::Add | SelectionMode::Subtract | SelectionMode::Intersect,
                Some(mask),
            ) => mask.clone(),
            _ => Mask::default(),
        };
        let command = Command::Select(start.clone());
        let selecting = Self {
            start,
            mode,
            moved: false,
        };
        (selecting, vec![command])
    }

    /// The start selection changed by `shape`, which is clipped to the canvas.
    fn shape(&self, context: &ToolContext, shape: &Mask) -> Vec<Command> {
        let canvas = Rect {
            x: 0,
            y: 0,
            w: context.sprite.width,
            h: context.sprite.height,
        };
        let shape = shape.intersect_rect(canvas);
        vec![Command::Select(self.start.combine(&shape, self.mode))]
    }
}

fn pixels(points: &[(i32, i32)]) -> Mask {
    let spans: Vec<_> = points.iter().map(|&(x, y)| (x, y, x)).collect();
    Mask::from_spans(&spans)
}

macro_rules! selection_mode {
    () => {
        /// The mode used without the add or subtract keys.
        pub fn mode(&self) -> SelectionMode {
            self.mode
        }

        pub fn set_mode(&mut self, mode: SelectionMode) {
            self.mode = mode;
        }
    };
}

/// The rectangular and elliptical marquee tools. They select the shape
/// between the press point and the pointer, with the square-aspect and
/// from-center modifiers.
pub struct Marquee {
    ellipse: bool,
    mode: SelectionMode,
    first: (i32, i32),
    pointer: (i32, i32),
    stroke: [(i32, i32); 2],
    selecting: Selecting,
}

impl Marquee {
    fn new(ellipse: bool) -> Self {
        Self {
            ellipse,
            mode: SelectionMode::Replace,
            first: (0, 0),
            pointer: (0, 0),
            stroke: [(0, 0); 2],
            selecting: Selecting::default(),
        }
    }

    pub fn rectangle() -> Self {
        Self::new(false)
    }

    pub fn ellipse() -> Self {
        Self::new(true)
    }

    selection_mode!();
}

impl Tool for Marquee {
    fn can_move_origin(&self) -> bool {
        true
    }

    fn group(&self) -> ToolGroup {
        ToolGroup::Selection
    }

    fn id(&self) -> &'static str {
        if self.ellipse {
            "elliptical_marquee"
        } else {
            "rectangular_marquee"
        }
    }

    fn label(&self) -> &'static str {
        if self.ellipse {
            "Elliptical Marquee"
        } else {
            "Rectangular Marquee"
        }
    }

    /// LibreSprite uses Shift+M for the ellipse, which a one-character key
    /// cannot express.
    fn key(&self) -> char {
        'm'
    }

    fn edits(&self) -> bool {
        true
    }

    fn selects(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        let commands;
        (self.selecting, commands) = Selecting::begin(context, self.mode);
        self.first = point;
        self.pointer = point;
        self.stroke = [point; 2];
        commands
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.selecting.moved = true;
        if let Some((dx, dy)) = move_origin(
            &mut self.pointer,
            point,
            &mut self.stroke,
            context.modifiers,
        ) {
            self.first.0 += dx;
            self.first.1 += dy;
        } else {
            self.stroke = two_points(self.first, point, context.modifiers, false);
        }
        let [(x1, y1), (x2, y2)] = self.stroke;
        let (left, top, right, bottom) = (x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2));
        let mut spans = Vec::new();
        if self.ellipse {
            ellipse_fill(left, top, right, bottom, |x1, y, x2| {
                spans.push((x1, y, x2))
            });
        } else {
            spans.extend((top..=bottom).map(|y| (left, y, right)));
        }
        self.selecting.shape(context, &Mask::from_spans(&spans))
    }
}

/// Selects the area inside a freehand outline, like LibreSprite's lasso.
#[derive(Default)]
pub struct Lasso {
    mode: SelectionMode,
    points: Vec<(i32, i32)>,
    selecting: Selecting,
}

impl Lasso {
    selection_mode!();
}

impl Tool for Lasso {
    fn group(&self) -> ToolGroup {
        ToolGroup::Selection
    }

    fn id(&self) -> &'static str {
        "lasso"
    }

    fn label(&self) -> &'static str {
        "Lasso"
    }

    fn key(&self) -> char {
        'q'
    }

    fn edits(&self) -> bool {
        true
    }

    fn selects(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        let commands;
        (self.selecting, commands) = Selecting::begin(context, self.mode);
        self.points = vec![point];
        commands
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.selecting.moved = true;
        self.points.push(point);
        self.selecting
            .shape(context, &pixels(&lines(&self.points, true)))
    }

    fn release(&mut self, _context: &ToolContext, _point: Position) -> Vec<Command> {
        self.points.clear();
        Vec::new()
    }
}

/// Selects a polygon over several clicks, like LibreSprite's polygonal
/// lasso. Each drag adds a corner, and a click without moving finishes.
#[derive(Default)]
pub struct PolygonalLasso {
    mode: SelectionMode,
    points: Vec<(i32, i32)>,
    open: bool,
    selecting: Selecting,
}

impl PolygonalLasso {
    selection_mode!();
}

impl Tool for PolygonalLasso {
    fn group(&self) -> ToolGroup {
        ToolGroup::Selection
    }

    fn id(&self) -> &'static str {
        "polygonal_lasso"
    }

    fn label(&self) -> &'static str {
        "Polygonal Lasso"
    }

    /// LibreSprite uses Shift+Q, which a one-character key cannot express.
    fn key(&self) -> char {
        'q'
    }

    fn edits(&self) -> bool {
        true
    }

    fn selects(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        let mut commands = Vec::new();
        if !context.continues {
            (self.selecting, commands) = Selecting::begin(context, self.mode);
            self.points.clear();
        }
        self.points.extend([point; 2]);
        commands
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.selecting.moved = true;
        if let Some(last) = self.points.last_mut() {
            *last = point;
        }
        self.selecting
            .shape(context, &pixels(&lines(&self.points, true)))
    }

    fn release(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.open = self.selecting.moved && !self.points.ends_with(&[point, point]);
        if self.open || !self.selecting.moved {
            return Vec::new();
        }
        let commands = self
            .selecting
            .shape(context, &pixels(&lines(&self.points, true)));
        self.points.clear();
        commands
    }

    fn holds_gesture(&self) -> bool {
        self.open
    }
}

/// Selects the area around the pressed pixel that matches its color, like
/// LibreSprite's magic wand. It ignores the current selection.
pub struct MagicWand {
    mode: SelectionMode,
    tolerance: u8,
    contiguous: bool,
    reference: FillReference,
    selecting: Selecting,
}

impl Default for MagicWand {
    /// LibreSprite's defaults: tolerance 0, contiguous, active layer.
    fn default() -> Self {
        Self {
            mode: SelectionMode::Replace,
            tolerance: 0,
            contiguous: true,
            reference: FillReference::ActiveLayer,
            selecting: Selecting::default(),
        }
    }
}

impl MagicWand {
    selection_mode!();

    pub fn tolerance(&self) -> u8 {
        self.tolerance
    }

    pub fn set_tolerance(&mut self, tolerance: u8) {
        self.tolerance = tolerance;
    }

    pub fn contiguous(&self) -> bool {
        self.contiguous
    }

    pub fn set_contiguous(&mut self, contiguous: bool) {
        self.contiguous = contiguous;
    }

    pub fn reference(&self) -> FillReference {
        self.reference
    }

    pub fn set_reference(&mut self, reference: FillReference) {
        self.reference = reference;
    }
}

impl Tool for MagicWand {
    fn group(&self) -> ToolGroup {
        ToolGroup::Selection
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            tolerance: Some(&mut self.tolerance),
            contiguous: Some(&mut self.contiguous),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        "magic_wand"
    }

    fn label(&self) -> &'static str {
        "Magic Wand"
    }

    fn key(&self) -> char {
        'w'
    }

    fn edits(&self) -> bool {
        true
    }

    fn selects(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        let mut commands;
        (self.selecting, commands) = Selecting::begin(context, self.mode);
        let mut spans = Vec::new();
        let settings = (self.tolerance, self.contiguous, self.reference);
        flood(context, point, settings, None, |x1, y, x2| {
            spans.push((x1, y, x2))
        });
        commands.extend(self.selecting.shape(context, &Mask::from_spans(&spans)));
        commands
    }

    fn drag(&mut self, _context: &ToolContext, _point: Position) -> Vec<Command> {
        Vec::new()
    }
}
