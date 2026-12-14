// SPDX-License-Identifier: GPL-2.0-only

use super::ink::InkOptions;
use super::shapes::two_points;
use crate::{
    Command, InkSource, Modifiers, Point, Position, Tool, ToolContext, ToolGroup, ToolInk,
    ToolSettings,
};
use pixelee_core::Rgba;
use pixelee_core::quantize::DitheringMatrix;

/// Shape of a gradient stroke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GradientShape {
    #[default]
    Linear,
    Radial,
}

/// Color interpolation space for smooth gradients.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GradientSpace {
    #[default]
    Rgb,
    Hsl,
}

/// Ordered dithering configuration for a gradient stroke.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GradientDither {
    #[default]
    None,
    Ordered(DitheringMatrix),
}

/// Configuration for [`Gradient`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GradientOptions {
    pub shape: GradientShape,
    pub space: GradientSpace,
    pub dither: GradientDither,
    pub ink: InkOptions,
}

/// Draws linear or radial gradients from foreground to background, with optional
/// HSL interpolation and ordered dithering.
#[derive(Default)]
pub struct Gradient {
    options: GradientOptions,
    start: Option<Position>,
    painted: Vec<Point>,
}

impl Gradient {
    pub fn new(options: GradientOptions) -> Self {
        Self {
            options,
            ..Self::default()
        }
    }

    pub fn options(&self) -> &GradientOptions {
        &self.options
    }

    pub fn set_options(&mut self, options: GradientOptions) {
        self.options = options;
    }

    pub fn shape(&self) -> GradientShape {
        self.options.shape
    }

    pub fn set_shape(&mut self, shape: GradientShape) {
        self.options.shape = shape;
    }

    pub fn space(&self) -> GradientSpace {
        self.options.space
    }

    pub fn set_space(&mut self, space: GradientSpace) {
        self.options.space = space;
    }

    pub fn dither(&self) -> &GradientDither {
        &self.options.dither
    }

    pub fn set_dither(&mut self, dither: GradientDither) {
        self.options.dither = dither;
    }

    pub fn ink(&self) -> InkOptions {
        self.options.ink
    }

    pub fn set_ink(&mut self, ink: InkOptions) {
        self.options.ink = ink;
    }

    fn redraw(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        let Some(first) = self.start else {
            return Vec::new();
        };
        let mut commands = Vec::new();
        let prev = std::mem::take(&mut self.painted);
        if !prev.is_empty() {
            commands.push(Command::Restore(prev));
        }

        let snap = Modifiers {
            square_aspect: context.modifiers.square_aspect,
            ..Modifiers::default()
        };
        let [start, end] = two_points(first, at, snap, true);
        let dx = f64::from(end.0 - start.0);
        let dy = f64::from(end.1 - start.1);
        let len_sq = dx * dx + dy * dy;
        if len_sq == 0.0 {
            return commands;
        }
        let radius = len_sq.sqrt();

        let (from, to) = match context.button {
            crate::Button::Primary => (context.color, context.background),
            crate::Button::Secondary => (context.background, context.color),
        };
        let mask = context.sprite.selection().active();
        let w = context.sprite.width;
        let h = context.sprite.height;
        let (x0, y0, x1, y1) = match mask {
            Some(mask) => {
                let Some(bounds) = mask.bounds() else {
                    return commands;
                };
                let x0 = bounds.x.max(0).min(i32::from(w)) as u16;
                let y0 = bounds.y.max(0).min(i32::from(h)) as u16;
                let x1 = (bounds.x + i32::from(bounds.w)).max(0).min(i32::from(w)) as u16;
                let y1 = (bounds.y + i32::from(bounds.h)).max(0).min(i32::from(h)) as u16;
                (x0, y0, x1, y1)
            }
            None => (0, 0, w, h),
        };
        let area = usize::from(x1.saturating_sub(x0)) * usize::from(y1.saturating_sub(y0));
        let mut pixels = Vec::with_capacity(area);
        let mut points = Vec::with_capacity(area);

        for y in y0..y1 {
            for x in x0..x1 {
                if let Some(mask) = mask
                    && !mask.contains(x.into(), y.into())
                {
                    continue;
                }
                let px = f64::from(i32::from(x) - start.0);
                let py = f64::from(i32::from(y) - start.1);
                let t = match self.options.shape {
                    GradientShape::Linear => ((px * dx + py * dy) / len_sq).clamp(0.0, 1.0),
                    GradientShape::Radial => ((px * px + py * py).sqrt() / radius).clamp(0.0, 1.0),
                };
                let color =
                    sample_gradient(from, to, t, x, y, self.options.space, &self.options.dither);
                points.push((x, y));
                pixels.push(((x, y), color));
            }
        }

        if !pixels.is_empty() {
            self.painted = points;
            commands.push(Command::PaintPixels {
                pixels,
                ink: self.options.ink.paint_per_pixel(context),
                source: InkSource::Start,
            });
        }
        commands
    }
}

impl Tool for Gradient {
    fn group(&self) -> ToolGroup {
        ToolGroup::Paint
    }

    fn settings(&mut self) -> ToolSettings<'_> {
        ToolSettings {
            ink: Some(ToolInk::Paint(&mut self.options.ink)),
            ..ToolSettings::default()
        }
    }

    fn id(&self) -> &'static str {
        "gradient"
    }

    fn label(&self) -> &'static str {
        "Gradient"
    }

    fn key(&self) -> char {
        'g'
    }

    fn edits(&self) -> bool {
        true
    }

    fn traces_last(&self) -> bool {
        true
    }

    fn press(&mut self, _context: &ToolContext, at: Position) -> Vec<Command> {
        self.painted.clear();
        self.start = Some(at);
        Vec::new()
    }

    fn drag(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        self.redraw(context, at)
    }

    fn release(&mut self, context: &ToolContext, at: Position) -> Vec<Command> {
        let commands = self.redraw(context, at);
        self.start = None;
        self.painted.clear();
        commands
    }
}

fn sample_gradient(
    from: Rgba,
    to: Rgba,
    t: f64,
    x: u16,
    y: u16,
    space: GradientSpace,
    dither: &GradientDither,
) -> Rgba {
    match dither {
        GradientDither::Ordered(matrix) => {
            let threshold = (f64::from(matrix.value(usize::from(x), usize::from(y))) + 0.5)
                / (f64::from(matrix.max()) + 1.0);
            if t < threshold { from } else { to }
        }
        GradientDither::None => {
            if t <= 0.0 {
                return from;
            }
            if t >= 1.0 {
                return to;
            }
            match space {
                GradientSpace::Rgb => lerp_rgba(from, to, t),
                GradientSpace::Hsl => lerp_hsla(from, to, t),
            }
        }
    }
}

fn lerp_channel(a: u8, b: u8, t: f64) -> u8 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

fn lerp_rgba(from: Rgba, to: Rgba, t: f64) -> Rgba {
    [
        lerp_channel(from[0], to[0], t),
        lerp_channel(from[1], to[1], t),
        lerp_channel(from[2], to[2], t),
        lerp_channel(from[3], to[3], t),
    ]
}

fn lerp_hsla(from: Rgba, to: Rgba, t: f64) -> Rgba {
    let (h0, s0, l0) = rgb_to_hsl(from);
    let (h1, s1, l1) = rgb_to_hsl(to);
    let h = if s0 <= 1e-9 && s1 <= 1e-9 {
        0.0
    } else if s0 <= 1e-9 {
        h1
    } else if s1 <= 1e-9 {
        h0
    } else {
        let mut diff = h1 - h0;
        if diff > 180.0 {
            diff -= 360.0;
        } else if diff < -180.0 {
            diff += 360.0;
        }
        (h0 + diff * t).rem_euclid(360.0)
    };
    let s = (s0 + (s1 - s0) * t).clamp(0.0, 1.0);
    let l = (l0 + (l1 - l0) * t).clamp(0.0, 1.0);
    let [r, g, b] = hsl_to_rgb(h, s, l);
    [r, g, b, lerp_channel(from[3], to[3], t)]
}

fn rgb_to_hsl(color: Rgba) -> (f64, f64, f64) {
    let r = f64::from(color[0]) / 255.0;
    let g = f64::from(color[1]) / 255.0;
    let b = f64::from(color[2]) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let l = (max + min) * 0.5;
    if delta <= 1e-12 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let mut h = if (max - r).abs() <= 1e-12 {
        ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() <= 1e-12 {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    } * 60.0;
    if h < 0.0 {
        h += 360.0;
    }
    (h, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    if s <= 1e-12 {
        let v = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return [v, v, v];
    }
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - ((hp % 2.0) - 1.0).abs());
    let (r1, g1, b1) = match hp as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    let to_u8 = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    [to_u8(r1), to_u8(g1), to_u8(b1)]
}
