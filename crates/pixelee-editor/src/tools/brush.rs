// SPDX-License-Identifier: GPL-2.0-only

use super::dynamics::{Dynamics, Stabilizer};
use super::ink::{InkOptions, Replace, eraser};
use super::symmetry::Symmetry;
use super::tilemap;
use crate::{
    Command, InkSource, Point, Position, Tool, ToolContext, ToolGroup, ToolInk, ToolSettings,
};
use pixelee_core::brush::BrushPattern;
use pixelee_core::ink::wrap;
use pixelee_core::{
    Brush as Shape, BrushType, Freehand, FreehandAlgorithm, Ink, InkPaint, InkType, Sprite,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pencil,
    Eraser,
    Blur,
    Jumble,
}

/// A freehand tool that stamps a brush shape along the pointer path: the
/// pencil, the eraser, and the blur and jumble tools.
pub struct Brush {
    kind: Kind,
    shape: Shape,
    algorithm: FreehandAlgorithm,
    stroke: Freehand,
    ink: InkOptions,
    replace: Replace,
    /// The last pointer position and a counter, for the jumble ink.
    last: (i32, i32),
    seed: u32,
    /// A custom brush that replaces `shape` while it is set.
    image: Option<Shape>,
    /// Whether the next image brush stamp is the first of the stroke.
    first_stamp: bool,
    dynamics: Dynamics,
    /// The stabilizer of the current stroke, when it is on.
    stabilizer: Option<Stabilizer>,
    /// The last shape sized and turned by dynamics.
    dynamic: Option<Shape>,
}

impl Brush {
    pub fn pencil() -> Self {
        Self::new(Kind::Pencil, Shape::default())
    }

    pub fn eraser() -> Self {
        Self::new(Kind::Eraser, Shape::default())
    }

    /// Blurs pixels under the brush, like LibreSprite's blur tool. Its brush
    /// starts at 16 pixels.
    pub fn blur() -> Self {
        Self::new(Kind::Blur, sized(16))
    }

    /// Moves pixels under the brush around at random, like LibreSprite's
    /// jumble tool. Its brush starts at 16 pixels.
    pub fn jumble() -> Self {
        Self::new(Kind::Jumble, sized(16))
    }

    fn new(kind: Kind, shape: Shape) -> Self {
        let algorithm = FreehandAlgorithm::default();
        Self {
            kind,
            stroke: Freehand::new(algorithm, shape.size()),
            shape,
            algorithm,
            ink: InkOptions::default(),
            replace: Replace::default(),
            last: (0, 0),
            seed: 0,
            image: None,
            first_stamp: true,
            dynamics: Dynamics::default(),
            stabilizer: None,
            dynamic: None,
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

    /// The ink option and opacity. The eraser, blur and jumble tools use
    /// only the opacity.
    pub fn ink(&self) -> InkOptions {
        self.ink
    }

    pub fn set_ink(&mut self, ink: InkOptions) {
        self.ink = ink;
    }

    /// What the eraser's secondary button replaces.
    pub fn replace(&self) -> Replace {
        self.replace
    }

    pub fn set_replace(&mut self, replace: Replace) {
        self.replace = replace;
    }

    /// The custom brush in use instead of `shape`, like LibreSprite's
    /// active image brush. `shape` keeps the tool's own brush settings.
    pub fn image_brush(&self) -> Option<&Shape> {
        self.image.as_ref()
    }

    /// Sets or discards the custom brush. Takes effect at the next press.
    /// The pencil paints its colors unless the shading ink is chosen; the
    /// other tools only use its shape.
    pub fn set_image_brush(&mut self, brush: Option<Shape>) {
        self.image = brush;
    }

    pub fn dynamics(&self) -> Dynamics {
        self.dynamics
    }

    /// Takes effect at the next pointer event; the stabilizer at the next
    /// press.
    pub fn set_dynamics(&mut self, dynamics: Dynamics) {
        self.dynamics = dynamics;
    }

    /// The brush shape for this pointer event: the tool's shape with the
    /// size and angle dynamics applied.
    fn dynamic_shape(&mut self, context: &ToolContext) -> &Shape {
        let size = self.dynamics.brush_size(self.shape.size(), context.sensor);
        let angle = self
            .dynamics
            .brush_angle(self.shape.angle(), context.sensor);
        if (size, angle) == (self.shape.size(), self.shape.angle()) {
            return &self.shape;
        }
        let kind = self.shape.kind();
        let cached = self.dynamic.as_ref().is_some_and(|shape| {
            (shape.kind(), shape.size(), shape.angle()) == (kind, size, angle)
        });
        if !cached {
            self.dynamic = Some(Shape::new(kind, size, angle));
        }
        self.dynamic.as_ref().unwrap_or(&self.shape)
    }
}

/// The gradient dynamics color of the pressed button: from the other color
/// at the minimum to the button's color at the maximum.
fn gradient_context<'a>(dynamics: &Dynamics, context: &ToolContext<'a>) -> ToolContext<'a> {
    let (color, background) = (context.color, context.background);
    let (color, background) = match context.button {
        crate::Button::Primary => (
            dynamics.color(background, color, context.sensor),
            background,
        ),
        crate::Button::Secondary => (color, dynamics.color(color, background, context.sensor)),
    };
    ToolContext {
        color,
        background,
        ..*context
    }
}

fn sized(size: u16) -> Shape {
    Shape::new(BrushType::Circle, size, 0)
}

/// A brush center and its symmetry copies. `brush` is the brush width and
/// height.
pub(crate) fn symmetric(
    context: &ToolContext,
    center: Position,
    brush: (u16, u16),
) -> Vec<Position> {
    let symmetry: Symmetry = context.symmetry;
    if symmetry.active() {
        symmetry.points(center, brush)
    } else {
        vec![center]
    }
}

/// Puts a run on the canvas like LibreSprite's `PointShape::doInkHline`:
/// wrapped on tiled axes and clipped on the others.
fn canvas_run(
    context: &ToolContext,
    (x1, y, x2): (i32, i32, i32),
    runs: &mut Vec<(i32, i32, i32)>,
) {
    let tiled = context.tiled;
    let width = i32::from(context.sprite.width);
    let height = i32::from(context.sprite.height);
    if width == 0 || height == 0 || x1 > x2 {
        return;
    }
    let y = if tiled.y {
        wrap(y, height)
    } else if (0..height).contains(&y) {
        y
    } else {
        return;
    };
    if !tiled.x {
        let (x1, x2) = (x1.max(0), x2.min(width - 1));
        if x1 <= x2 {
            runs.push((x1, y, x2));
        }
        return;
    }
    let length = x2 - x1 + 1;
    if length >= width {
        runs.push((0, y, width - 1));
        return;
    }
    let x = wrap(x1, width);
    if x + length - 1 < width {
        runs.push((x, y, x + length - 1));
    } else {
        runs.push((x, y, width - 1));
        runs.push((0, y, length - (width - x) - 1));
    }
}

/// Stamps `shape` at each center and its symmetry copies, and returns the
/// covered canvas pixels once each, row by row.
pub(crate) fn stamp(context: &ToolContext, shape: &Shape, centers: &[(i32, i32)]) -> Vec<Point> {
    let bounds = shape.bounds();
    let mut runs = Vec::new();
    for &center in centers {
        for (x, y) in symmetric(context, center, (bounds.w, bounds.h)) {
            shape.stamp(x, y, |x1, y, x2| {
                canvas_run(context, (x1, y, x2), &mut runs)
            });
        }
    }
    covered(context.sprite, &runs)
}

/// The pixels of canvas runs once each, row by row.
pub(crate) fn covered(sprite: &Sprite, runs: &[(i32, i32, i32)]) -> Vec<Point> {
    let (Some(left), Some(top), Some(right), Some(bottom)) = (
        runs.iter().map(|run| run.0).min(),
        runs.iter().map(|run| run.1).min(),
        runs.iter().map(|run| run.2).max(),
        runs.iter().map(|run| run.1).max(),
    ) else {
        return Vec::new();
    };
    let Some(mut area) = Area::new(sprite, left, top, right, bottom) else {
        return Vec::new();
    };
    for &(x1, y, x2) in runs {
        area.hline(x1, y, x2);
    }
    area.points()
}

/// Marks horizontal runs inside a canvas rectangle and lists the marked pixels.
pub(crate) struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    covered: Vec<bool>,
}

impl Area {
    /// The rectangle is clipped to the canvas; `None` when nothing is left.
    pub(crate) fn new(
        sprite: &Sprite,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    ) -> Option<Self> {
        let (left, top) = (left.max(0), top.max(0));
        let right = right.min(i32::from(sprite.width) - 1);
        let bottom = bottom.min(i32::from(sprite.height) - 1);
        if left > right || top > bottom {
            return None;
        }
        let size = (right - left + 1) as usize * (bottom - top + 1) as usize;
        Some(Self {
            left,
            top,
            right,
            bottom,
            covered: vec![false; size],
        })
    }

    pub(crate) fn hline(&mut self, x1: i32, y: i32, x2: i32) {
        let (x1, x2) = (x1.min(x2).max(self.left), x1.max(x2).min(self.right));
        if (self.top..=self.bottom).contains(&y) && x1 <= x2 {
            let width = (self.right - self.left + 1) as usize;
            let row = (y - self.top) as usize * width;
            self.covered[row + (x1 - self.left) as usize..=row + (x2 - self.left) as usize]
                .fill(true);
        }
    }

    pub(crate) fn points(&self) -> Vec<Point> {
        let width = (self.right - self.left + 1) as usize;
        self.covered
            .iter()
            .enumerate()
            .filter(|(_, covered)| **covered)
            .map(|(index, _)| {
                (
                    (self.left + (index % width) as i32) as u16,
                    (self.top + (index / width) as i32) as u16,
                )
            })
            .collect()
    }
}

/// One paint command, or none when no pixel is covered.
pub(crate) fn paint(points: Vec<Point>, ink: InkPaint, source: InkSource) -> Vec<Command> {
    if points.is_empty() {
        return Vec::new();
    }
    vec![Command::Paint {
        points,
        ink,
        source,
    }]
}

impl Brush {
    fn paint(
        &mut self,
        context: &ToolContext,
        centers: &[(i32, i32)],
        at: (i32, i32),
    ) -> Vec<Command> {
        let (ink, source) = match self.kind {
            Kind::Pencil => (
                self.ink.paint(&gradient_context(&self.dynamics, context)),
                InkSource::Start,
            ),
            Kind::Eraser => (
                eraser(context, self.ink.opacity, self.replace),
                InkSource::Start,
            ),
            Kind::Blur => (self.ink.effect(context, Ink::Blur), InkSource::Start),
            Kind::Jumble => {
                // LibreSprite moves pixels against the pointer movement and
                // reads each step's result.
                let speed = (at.0 - self.last.0, at.1 - self.last.1);
                self.seed = self.seed.wrapping_add(1);
                let ink = Ink::Jumble {
                    speed,
                    seed: self.seed,
                };
                (self.ink.effect(context, ink), InkSource::Current)
            }
        };
        self.last = at;
        if self.image.is_some() {
            return self.paint_image(context, centers, ink, source);
        }
        let shape = self.dynamic_shape(context);
        let points = stamp(context, shape, centers);
        match self.kind {
            Kind::Pencil | Kind::Eraser => {
                tilemap::paint_for(context, points, ink, source, self.kind == Kind::Eraser)
            }
            Kind::Blur | Kind::Jumble => {
                if tilemap::is_draw_tiles(context) {
                    Vec::new()
                } else {
                    paint(points, ink, source)
                }
            }
        }
    }

    /// Stamps the custom brush like LibreSprite's `BrushPointShape`, which
    /// moves the pattern origin to a stamp's corner at the first stamp of a
    /// stroke when aligned to the destination, and at every stamp in paint
    /// brush mode. The pencil paints with the brush ink and the tool
    /// opacity, as `PaintInk` and `ToolLoopImpl` do for image brushes.
    fn paint_image(
        &mut self,
        context: &ToolContext,
        centers: &[(i32, i32)],
        ink: InkPaint,
        source: InkSource,
    ) -> Vec<Command> {
        let brush_ink = self.kind == Kind::Pencil && self.ink.ink != InkType::Shading;
        let opacity = self.ink.opacity;
        let Some(image) = self.image.as_mut() else {
            return Vec::new();
        };
        let bounds = image.bounds();
        let pattern = image.pattern();
        let ink_for = |image: &Shape| match image.ink().filter(|_| brush_ink) {
            Some(brush) => InkPaint {
                ink: brush,
                opacity,
                ..ink.clone()
            },
            None => ink.clone(),
        };
        let mut commands = Vec::new();
        let mut runs = Vec::new();
        for &center in centers {
            for (x, y) in symmetric(context, center, (bounds.w, bounds.h)) {
                let corner = (x + bounds.x, y + bounds.y);
                let first = std::mem::take(&mut self.first_stamp);
                if (first && pattern != BrushPattern::AlignedToSource)
                    || (!first && pattern == BrushPattern::PaintBrush)
                {
                    image.set_pattern_origin(corner);
                }
                image.stamp(x, y, |x1, y, x2| {
                    canvas_run(context, (x1, y, x2), &mut runs)
                });
                // Each paint brush stamp has its own origin; later stamps win.
                if pattern == BrushPattern::PaintBrush {
                    let points = covered(context.sprite, &runs);
                    commands.extend(match self.kind {
                        Kind::Pencil | Kind::Eraser => tilemap::paint_for(
                            context,
                            points,
                            ink_for(image),
                            source,
                            self.kind == Kind::Eraser,
                        ),
                        Kind::Blur | Kind::Jumble => {
                            if tilemap::is_draw_tiles(context) {
                                Vec::new()
                            } else {
                                paint(points, ink_for(image), source)
                            }
                        }
                    });
                    runs.clear();
                }
            }
        }
        if !runs.is_empty() {
            let points = covered(context.sprite, &runs);
            commands.extend(match self.kind {
                Kind::Pencil | Kind::Eraser => tilemap::paint_for(
                    context,
                    points,
                    ink_for(image),
                    source,
                    self.kind == Kind::Eraser,
                ),
                Kind::Blur | Kind::Jumble => paint(points, ink_for(image), source),
            });
        }
        commands
    }
}

impl Tool for Brush {
    fn can_start_from_last_point(&self) -> bool {
        true
    }

    fn group(&self) -> ToolGroup {
        match self.kind {
            Kind::Pencil | Kind::Eraser => ToolGroup::Paint,
            Kind::Blur | Kind::Jumble => ToolGroup::Effect,
        }
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        let ink = if self.kind == Kind::Pencil {
            ToolInk::Paint(&mut self.ink)
        } else {
            ToolInk::Effect(&mut self.ink.opacity)
        };
        ToolSettings {
            brush: Some(&mut self.shape),
            freehand: Some(&mut self.algorithm),
            dynamics: Some(&mut self.dynamics),
            ink: Some(ink),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        match self.kind {
            Kind::Pencil => "pencil",
            Kind::Eraser => "eraser",
            Kind::Blur => "blur",
            Kind::Jumble => "jumble",
        }
    }

    fn label(&self) -> &'static str {
        match self.kind {
            Kind::Pencil => "Pencil",
            Kind::Eraser => "Eraser",
            Kind::Blur => "Blur",
            Kind::Jumble => "Jumble",
        }
    }

    fn key(&self) -> char {
        match self.kind {
            Kind::Pencil => 'b',
            Kind::Eraser => 'e',
            Kind::Blur | Kind::Jumble => 'r',
        }
    }

    fn edits(&self) -> bool {
        true
    }

    fn press(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.stroke = Freehand::new(self.algorithm, self.shape.size());
        self.last = at;
        self.first_stamp = true;
        // A Shift straight line ignores the stabilizer.
        self.stabilizer = (self.dynamics.stabilizer() && !context.modifiers.straight_line)
            .then(|| Stabilizer::new(self.dynamics.stabilizer_distance(), at));
        let centers = self.stroke.press(at.0, at.1);
        self.paint(context, &centers, at)
    }

    fn drag(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        let at = match &mut self.stabilizer {
            Some(stabilizer) => match stabilizer.follow(at) {
                Some(at) => at,
                None => return Vec::new(),
            },
            None => at,
        };
        let centers = self.stroke.movement(at.0, at.1);
        self.paint(context, &centers, at)
    }

    fn release(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        let centers = self.stroke.release();
        self.paint(context, &centers, at)
    }
}
