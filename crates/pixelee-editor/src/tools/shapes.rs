// SPDX-License-Identifier: GPL-2.0-only

use super::brush::stamp;
use super::ink::{InkOptions, ink_options};
use super::tilemap;
use crate::{
    Command, InkSource, Modifiers, Point, Position, Tool, ToolContext, ToolGroup, ToolInk,
    ToolSettings,
};
use pixelee_core::brush::{curve, ellipse, ellipse_fill, line, polygon, rounded_rectangle};
use pixelee_core::{Brush as Shape, Freehand, FreehandAlgorithm};
use std::f64::consts::PI;

/// Brush centers that join `points` with lines and close the outline, like
/// LibreSprite's filled line intertwiner. With `fill` and at least three
/// points, the interior is filled with the polygon rule.
pub(crate) fn lines(points: &[(i32, i32)], fill: bool) -> Vec<(i32, i32)> {
    let mut centers = Vec::new();
    let (Some(&first), Some(&last)) = (points.first(), points.last()) else {
        return centers;
    };
    if points.len() == 1 {
        centers.push(first);
    }
    for pair in points.windows(2) {
        line(pair[0].0, pair[0].1, pair[1].0, pair[1].1, |x, y| {
            centers.push((x, y))
        });
    }
    line(first.0, first.1, last.0, last.1, |x, y| {
        centers.push((x, y))
    });
    if fill && points.len() >= 3 {
        polygon(points, |x1, y, x2| {
            line(x1, y, x2, y, |x, y| centers.push((x, y)))
        });
    }
    centers
}

/// The pixels a shape tool painted in its last step. LibreSprite redraws
/// these tools from the gesture start on every step, so each step puts them
/// back before it paints again.
#[derive(Default)]
struct Preview {
    painted: Vec<Point>,
}

impl Preview {
    fn redraw(
        &mut self,
        context: &ToolContext,
        shape: &Shape,
        centers: &[(i32, i32)],
        ink: &InkOptions,
    ) -> Vec<Command> {
        let points = stamp(context, shape, centers);
        let mut commands = Vec::new();
        let painted = std::mem::replace(&mut self.painted, points.clone());
        if !painted.is_empty() {
            commands.push(if tilemap::is_draw_tiles(context) {
                Command::RestoreTiles(painted)
            } else {
                Command::Restore(painted)
            });
        }
        commands.extend(tilemap::paint_for(
            context,
            points,
            ink.paint(context),
            InkSource::Start,
            false,
        ));
        commands
    }

    fn clear(&mut self) {
        self.painted.clear();
    }
}

/// Sprays brush stamps at random spots around the pointer, like LibreSprite's
/// spray tool.
pub struct Spray {
    ink: InkOptions,
    shape: Shape,
    width: u16,
    speed: u16,
    remainder: f32,
    seed: u32,
    last: Option<(i32, i32)>,
}

impl Default for Spray {
    /// LibreSprite's defaults: a one-pixel brush, width 16 and speed 32.
    fn default() -> Self {
        Self {
            ink: InkOptions::default(),
            shape: Shape::default(),
            width: 16,
            speed: 32,
            remainder: 0.0,
            seed: 0x2545_f491,
            last: None,
        }
    }
}

impl Spray {
    ink_options!();

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
    }

    /// The spray radius in pixels.
    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn set_width(&mut self, width: u16) {
        self.width = width;
    }

    /// Stamps per sample in percent of the sprayed area.
    pub fn speed(&self) -> u16 {
        self.speed
    }

    pub fn set_speed(&mut self, speed: u16) {
        self.speed = speed;
    }

    /// Starts the random sequence again, so sprays repeat.
    pub fn set_seed(&mut self, seed: u32) {
        self.seed = seed.max(1);
    }

    /// A number from 0 to 32767, like `rand()` on Windows.
    fn random(&mut self) -> i32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed & 0x7fff) as i32
    }

    /// The stamp centers for one spray at `(x, y)`.
    fn spray(&mut self, (x, y): (i32, i32), centers: &mut Vec<(i32, i32)>) {
        let width = f32::from(self.width);
        let count = width * width / 4.0 * f32::from(self.speed) / 100.0 + self.remainder;
        let whole = count as i32;
        self.remainder = count - whole as f32;
        for _ in 0..whole {
            // A binary angle of 256 steps and a radius up to the width, as in LibreSprite.
            let angle = f64::from(self.random() * 255 / 0x7fff) * PI / 128.0;
            let radius = f64::from(self.random() * i32::from(self.width) / 0x7fff);
            let u = (radius * angle.cos() + 0.5).floor() as i32;
            let v = (radius * angle.sin() + 0.5).floor() as i32;
            centers.push((x + u, y + v));
        }
    }
}

impl Tool for Spray {
    fn can_start_from_last_point(&self) -> bool {
        true
    }

    fn group(&self) -> ToolGroup {
        ToolGroup::Paint
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            brush: Some(&mut self.shape),
            ink: Some(ToolInk::Paint(&mut self.ink)),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        "spray"
    }

    fn label(&self) -> &'static str {
        "Spray"
    }

    /// LibreSprite uses Shift+B, which a one-character key cannot express.
    fn key(&self) -> char {
        'b'
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        let mut centers = Vec::new();
        self.remainder = 0.0;
        self.last = Some(point);
        self.spray(point, &mut centers);
        tilemap::paint_for(
            context,
            stamp(context, &self.shape, &centers),
            self.ink.paint(context),
            InkSource::Current,
            false,
        )
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        // Each step sprays the previous and the current sample, as LibreSprite does.
        let mut centers = Vec::new();
        if let Some(previous) = self.last.replace(point) {
            self.spray(previous, &mut centers);
        }
        self.spray(point, &mut centers);
        tilemap::paint_for(
            context,
            stamp(context, &self.shape, &centers),
            self.ink.paint(context),
            InkSource::Current,
            false,
        )
    }

    fn release(&mut self, _context: &ToolContext, _point: Position) -> Vec<Command> {
        self.last = None;
        Vec::new()
    }
}

/// Draws a freehand outline and fills it when the button is released, like
/// LibreSprite's contour tool.
pub struct Contour {
    ink: InkOptions,
    shape: Shape,
    algorithm: FreehandAlgorithm,
    stroke: Freehand,
    samples: Vec<(i32, i32)>,
}

impl Default for Contour {
    fn default() -> Self {
        Self {
            ink: InkOptions::default(),
            shape: Shape::default(),
            algorithm: FreehandAlgorithm::Regular,
            stroke: Freehand::new(FreehandAlgorithm::Regular, 1),
            samples: Vec::new(),
        }
    }
}

impl Contour {
    ink_options!();

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
    }

    pub fn algorithm(&self) -> FreehandAlgorithm {
        self.algorithm
    }

    /// Pixel-perfect outlines are drawn as regular lines.
    pub fn set_algorithm(&mut self, algorithm: FreehandAlgorithm) {
        self.algorithm = match algorithm {
            FreehandAlgorithm::PixelPerfect => FreehandAlgorithm::Regular,
            algorithm => algorithm,
        };
    }

    /// The outline and interior of the whole stroke, as the final step of
    /// LibreSprite's filled freehand tools draws them.
    fn fill(&self) -> Vec<(i32, i32)> {
        if self.algorithm == FreehandAlgorithm::Dots {
            return self.samples.clone();
        }
        lines(&self.samples, true)
    }
}

impl Tool for Contour {
    fn can_start_from_last_point(&self) -> bool {
        true
    }

    fn group(&self) -> ToolGroup {
        ToolGroup::Paint
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            brush: Some(&mut self.shape),
            ink: Some(ToolInk::Paint(&mut self.ink)),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        "contour"
    }

    fn label(&self) -> &'static str {
        "Contour"
    }

    fn key(&self) -> char {
        'd'
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        let (x, y) = point;
        self.stroke = Freehand::new(self.algorithm, self.shape.size());
        self.samples = vec![(x, y)];
        let centers = self.stroke.press(x, y);
        tilemap::paint_for(
            context,
            stamp(context, &self.shape, &centers),
            self.ink.paint(context),
            InkSource::Start,
            false,
        )
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        let (x, y) = point;
        self.samples.push((x, y));
        let centers = self.stroke.movement(x, y);
        tilemap::paint_for(
            context,
            stamp(context, &self.shape, &centers),
            self.ink.paint(context),
            InkSource::Start,
            false,
        )
    }

    fn release(&mut self, context: &ToolContext, _point: Position) -> Vec<Command> {
        let centers = self.fill();
        self.samples.clear();
        tilemap::paint_for(
            context,
            stamp(context, &self.shape, &centers),
            self.ink.paint(context),
            InkSource::Start,
            false,
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outline {
    Line,
    Rectangle,
    Ellipse,
}

/// The line, rectangle and ellipse tools. They draw between the press point
/// and the pointer, and redraw on every move.
pub struct ShapeTool {
    ink: InkOptions,
    outline: Outline,
    always_filled: bool,
    filled: bool,
    preview_filled: bool,
    corner_radius: u16,
    angle: i32,
    shape: Shape,
    first: (i32, i32),
    pointer: (i32, i32),
    stroke: [(i32, i32); 2],
    preview: Preview,
}

impl ShapeTool {
    fn new(outline: Outline, always_filled: bool) -> Self {
        Self {
            ink: InkOptions::default(),
            outline,
            always_filled,
            filled: false,
            preview_filled: false,
            corner_radius: 0,
            angle: 0,
            shape: Shape::default(),
            first: (0, 0),
            pointer: (0, 0),
            stroke: [(0, 0); 2],
            preview: Preview::default(),
        }
    }

    pub fn line() -> Self {
        Self::new(Outline::Line, false)
    }

    pub fn rectangle() -> Self {
        Self::new(Outline::Rectangle, false)
    }

    pub fn filled_rectangle() -> Self {
        Self::new(Outline::Rectangle, true)
    }

    pub fn ellipse() -> Self {
        Self::new(Outline::Ellipse, false)
    }

    pub fn filled_ellipse() -> Self {
        Self::new(Outline::Ellipse, true)
    }

    ink_options!();

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
    }

    /// Whether the release fills the shape. Lines are never filled, and the
    /// filled tools always are.
    pub fn filled(&self) -> bool {
        self.outline != Outline::Line && (self.always_filled || self.filled)
    }

    pub fn set_filled(&mut self, filled: bool) {
        self.filled = filled;
    }

    /// Whether filled shapes are also filled while dragging, instead of only
    /// outlined.
    pub fn preview_filled(&self) -> bool {
        self.preview_filled
    }

    pub fn set_preview_filled(&mut self, preview_filled: bool) {
        self.preview_filled = preview_filled;
    }

    /// The corner radius of rectangles; see [`rounded_rectangle`].
    pub fn corner_radius(&self) -> u16 {
        self.corner_radius
    }

    pub fn set_corner_radius(&mut self, radius: u16) {
        self.corner_radius = radius;
    }

    /// The degrees that rectangles and ellipses turn about their middle,
    /// clockwise on screen like brush angles.
    pub fn angle(&self) -> i32 {
        self.angle
    }

    pub fn set_angle(&mut self, angle: i32) {
        self.angle = angle;
    }

    fn movement(&mut self, point: (i32, i32), modifiers: Modifiers) {
        if let Some((dx, dy)) = move_origin(&mut self.pointer, point, &mut self.stroke, modifiers) {
            self.first.0 += dx;
            self.first.1 += dy;
        } else {
            self.stroke = two_points(self.first, point, modifiers, self.outline == Outline::Line);
        }
    }

    /// The corners of the stroke's turned rectangle, with points along its
    /// rounded corners, or points along its turned ellipse.
    fn turned_outline(&self, angle: i32) -> Vec<(i32, i32)> {
        let [(x1, y1), (x2, y2)] = self.stroke;
        let (left, right) = (f64::from(x1.min(x2)), f64::from(x1.max(x2)));
        let (top, bottom) = (f64::from(y1.min(y2)), f64::from(y1.max(y2)));
        let (cx, cy) = ((left + right) / 2.0, (top + bottom) / 2.0);
        let (rx, ry) = ((right - left) / 2.0, (bottom - top) / 2.0);
        let mut outline = Vec::new();
        if self.outline == Outline::Ellipse {
            let steps = ((rx + ry).ceil() as usize).max(2) * 4;
            for step in 0..steps {
                let t = 2.0 * PI * step as f64 / steps as f64;
                outline.push((rx * t.cos(), ry * t.sin()));
            }
        } else {
            let radius = f64::from(self.corner_radius)
                .min(rx.floor())
                .min(ry.floor());
            let steps = (radius as usize) * 2;
            for (quarter, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
                .into_iter()
                .enumerate()
            {
                for step in 0..=steps {
                    let t = (quarter as f64 + step as f64 / steps.max(1) as f64) * PI / 2.0;
                    outline.push((
                        sx * (rx - radius) + radius * t.cos(),
                        sy * (ry - radius) + radius * t.sin(),
                    ));
                }
            }
        }
        let (sin, cos) = f64::from(angle).to_radians().sin_cos();
        outline
            .into_iter()
            .map(|(dx, dy)| {
                (
                    (cx + dx * cos - dy * sin).round() as i32,
                    (cy + dx * sin + dy * cos).round() as i32,
                )
            })
            .collect()
    }

    /// The brush centers for the current stroke, outlined or filled.
    fn centers(&self, fill: bool) -> Vec<(i32, i32)> {
        let [(x1, y1), (x2, y2)] = self.stroke;
        let angle = self.angle.rem_euclid(360);
        if self.outline != Outline::Line && angle != 0 {
            return lines(&self.turned_outline(angle), fill);
        }
        let mut centers = Vec::new();
        let mut hline = |x1, y, x2| line(x1, y, x2, y, |x, y| centers.push((x, y)));
        match (self.outline, fill) {
            (Outline::Line, _) => line(x1, y1, x2, y2, |x, y| centers.push((x, y))),
            (Outline::Rectangle, fill) => {
                rounded_rectangle((x1, y1), (x2, y2), self.corner_radius, fill, |x, y| {
                    centers.push((x, y))
                })
            }
            (Outline::Ellipse, false) => {
                ellipse(x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2), |x, y| {
                    centers.push((x, y))
                })
            }
            (Outline::Ellipse, true) => {
                ellipse_fill(x1.min(x2), y1.min(y2), x1.max(x2), y1.max(y2), &mut hline)
            }
        }
        centers
    }

    fn step(&mut self, context: &ToolContext, last: bool) -> Vec<Command> {
        let fill = self.filled() && (last || self.preview_filled);
        let centers = self.centers(fill);
        self.preview
            .redraw(context, &self.shape, &centers, &self.ink)
    }
}

pub(super) fn move_origin(
    previous: &mut (i32, i32),
    point: (i32, i32),
    stroke: &mut [(i32, i32)],
    modifiers: Modifiers,
) -> Option<(i32, i32)> {
    let last = std::mem::replace(previous, point);
    if !modifiers.move_origin {
        return None;
    }
    let delta = (point.0 - last.0, point.1 - last.1);
    for (x, y) in stroke {
        *x += delta.0;
        *y += delta.1;
    }
    Some(delta)
}

/// The two corners of a shape from the press point `first` to `(x, y)`,
/// with the modifiers applied like LibreSprite's two-point controller. Lines
/// snap by angle; other shapes keep a square aspect.
pub(crate) fn two_points(
    first: (i32, i32),
    (x, y): (i32, i32),
    modifiers: Modifiers,
    snap_by_angle: bool,
) -> [(i32, i32); 2] {
    let mut end = (x, y);
    if modifiers.square_aspect {
        let (dx, dy) = (x - first.0, y - first.1);
        let (sx, sy) = (sign(dx), sign(dy));
        let min = dx.abs().min(dy.abs());
        let max = dx.abs().max(dy.abs());
        end = if snap_by_angle {
            let angle = (f64::from(-dy) / f64::from(dx)).atan().to_degrees().abs();
            if angle < 18.0 {
                (x, first.1)
            } else if angle < 36.0 {
                (first.0 + sx * max, first.1 + sy * max / 2)
            } else if angle < 54.0 {
                (first.0 + sx * min, first.1 + sy * min)
            } else if angle < 72.0 {
                (first.0 + sx * max / 2, first.1 + sy * max)
            } else {
                (first.0, y)
            }
        } else {
            (first.0 + sx * min, first.1 + sy * min)
        };
    }
    if modifiers.from_center {
        let (rx, ry) = (end.0 - first.0, end.1 - first.1);
        return [(first.0 - rx, first.1 - ry), (first.0 + rx, first.1 + ry)];
    }
    [first, end]
}

/// LibreSprite's `SGN`, which counts zero as positive.
fn sign(value: i32) -> i32 {
    if value >= 0 { 1 } else { -1 }
}

impl Tool for ShapeTool {
    fn can_move_origin(&self) -> bool {
        true
    }

    fn group(&self) -> ToolGroup {
        ToolGroup::Shape
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        let shaped = self.outline != Outline::Line;
        ToolSettings {
            brush: Some(&mut self.shape),
            ink: Some(ToolInk::Paint(&mut self.ink)),
            corner_radius: (self.outline == Outline::Rectangle).then_some(&mut self.corner_radius),
            shape_angle: shaped.then_some(&mut self.angle),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        match (self.outline, self.always_filled) {
            (Outline::Line, _) => "line",
            (Outline::Rectangle, false) => "rectangle",
            (Outline::Rectangle, true) => "filled_rectangle",
            (Outline::Ellipse, false) => "ellipse",
            (Outline::Ellipse, true) => "filled_ellipse",
        }
    }

    fn label(&self) -> &'static str {
        match (self.outline, self.always_filled) {
            (Outline::Line, _) => "Line",
            (Outline::Rectangle, false) => "Rectangle",
            (Outline::Rectangle, true) => "Filled Rectangle",
            (Outline::Ellipse, false) => "Ellipse",
            (Outline::Ellipse, true) => "Filled Ellipse",
        }
    }

    /// LibreSprite uses Shift+U for the ellipses, which a one-character key
    /// cannot express.
    fn key(&self) -> char {
        match self.outline {
            Outline::Line => 'l',
            Outline::Rectangle | Outline::Ellipse => 'u',
        }
    }

    fn edits(&self) -> bool {
        true
    }

    fn traces_last(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.preview.clear();
        self.first = point;
        self.pointer = point;
        self.stroke = [self.first; 2];
        self.step(context, false)
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.movement(point, context.modifiers);
        self.step(context, false)
    }

    fn release(&mut self, context: &ToolContext, _point: Position) -> Vec<Command> {
        let commands = if self.filled() {
            self.step(context, true)
        } else {
            Vec::new()
        };
        self.preview.clear();
        commands
    }
}

/// Draws a curve over three clicks, like LibreSprite's curve tool: the first
/// drag sets the ends, and the next two clicks set the control points.
#[derive(Default)]
pub struct Curve {
    ink: InkOptions,
    shape: Shape,
    stroke: [(i32, i32); 4],
    pointer: (i32, i32),
    clicks: u8,
    preview: Preview,
}

impl Curve {
    ink_options!();

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
    }

    fn step(&mut self, context: &ToolContext) -> Vec<Command> {
        let mut centers = Vec::new();
        curve(&self.stroke, |x, y| centers.push((x, y)));
        self.preview
            .redraw(context, &self.shape, &centers, &self.ink)
    }
}

impl Tool for Curve {
    fn can_move_origin(&self) -> bool {
        true
    }

    fn group(&self) -> ToolGroup {
        ToolGroup::Shape
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            brush: Some(&mut self.shape),
            ink: Some(ToolInk::Paint(&mut self.ink)),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        "curve"
    }

    fn label(&self) -> &'static str {
        "Curve"
    }

    /// LibreSprite uses Shift+L, which a one-character key cannot express.
    fn key(&self) -> char {
        'l'
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.pointer = point;
        if context.continues {
            self.clicks += 1;
        } else {
            self.preview.clear();
            self.stroke = [point; 4];
            self.clicks = 0;
        }
        self.step(context)
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        if move_origin(
            &mut self.pointer,
            point,
            &mut self.stroke,
            context.modifiers,
        )
        .is_some()
        {
            return self.step(context);
        }
        match self.clicks {
            0 => self.stroke[1..].fill(point),
            1 | 2 => self.stroke[1..3].fill(point),
            3 => self.stroke[2] = point,
            _ => {}
        }
        self.step(context)
    }

    fn release(&mut self, _context: &ToolContext, _point: Position) -> Vec<Command> {
        self.clicks += 1;
        if !self.holds_gesture() {
            self.preview.clear();
        }
        Vec::new()
    }

    fn holds_gesture(&self) -> bool {
        self.clicks < 4
    }

    fn traces_last(&self) -> bool {
        true
    }
}

/// Draws a filled polygon, like LibreSprite's polygon tool. Each drag adds a
/// corner, and a click without moving finishes the shape.
#[derive(Default)]
pub struct Polygon {
    ink: InkOptions,
    shape: Shape,
    points: Vec<(i32, i32)>,
    pointer: (i32, i32),
    open: bool,
    preview: Preview,
}

impl Polygon {
    ink_options!();

    pub fn shape(&self) -> &Shape {
        &self.shape
    }

    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
    }
}

impl Tool for Polygon {
    fn can_move_origin(&self) -> bool {
        true
    }

    fn group(&self) -> ToolGroup {
        ToolGroup::Shape
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            brush: Some(&mut self.shape),
            ink: Some(ToolInk::Paint(&mut self.ink)),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        "polygon"
    }

    fn label(&self) -> &'static str {
        "Polygon"
    }

    /// LibreSprite uses Shift+D, which a one-character key cannot express.
    fn key(&self) -> char {
        'd'
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        if !context.continues {
            self.preview.clear();
            self.points.clear();
        }
        self.pointer = point;
        self.points.extend([point; 2]);
        let centers = lines(&self.points, false);
        self.preview
            .redraw(context, &self.shape, &centers, &self.ink)
    }

    fn drag(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        if move_origin(
            &mut self.pointer,
            point,
            &mut self.points,
            context.modifiers,
        )
        .is_none()
            && let Some(last) = self.points.last_mut()
        {
            *last = point;
        }
        let centers = lines(&self.points, false);
        self.preview
            .redraw(context, &self.shape, &centers, &self.ink)
    }

    fn release(&mut self, context: &ToolContext, point: Position) -> Vec<Command> {
        self.open = !self.points.ends_with(&[point, point]);
        if self.open {
            return Vec::new();
        }
        let centers = lines(&self.points, true);
        let commands = self
            .preview
            .redraw(context, &self.shape, &centers, &self.ink);
        self.preview.clear();
        self.points.clear();
        commands
    }

    fn holds_gesture(&self) -> bool {
        self.open
    }

    fn traces_last(&self) -> bool {
        true
    }
}
