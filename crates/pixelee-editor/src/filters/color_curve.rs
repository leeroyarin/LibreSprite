// SPDX-License-Identifier: GPL-2.0-only

//! Color curve, ported from `src/filters/color_curve.cpp` and
//! `src/filters/color_curve_filter.cpp`.

use pixelee_core::Depth;
use pixelee_core::ink::Pixel;

use super::{Channels, Context};

/// A linear curve through points kept in order of `x`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColorCurve {
    points: Vec<(i32, i32)>,
}

impl ColorCurve {
    /// A curve without points, which maps every value to 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// The identity curve that LibreSprite's command starts with.
    pub fn identity() -> Self {
        let mut curve = Self::new();
        curve.add_point(0, 0);
        curve.add_point(255, 255);
        curve
    }

    pub fn points(&self) -> &[(i32, i32)] {
        &self.points
    }

    /// Inserts a point before the first point at or after its `x`.
    pub fn add_point(&mut self, x: i32, y: i32) {
        let index = self
            .points
            .iter()
            .position(|point| point.0 >= x)
            .unwrap_or(self.points.len());
        self.points.insert(index, (x, y));
    }

    /// Removes the first point equal to (`x`, `y`).
    pub fn remove_point(&mut self, x: i32, y: i32) {
        if let Some(index) = self.points.iter().position(|&point| point == (x, y)) {
            self.points.remove(index);
        }
    }

    /// The curve at `x1..=x2`, like `ColorCurve::getValues`.
    pub fn values(&self, x1: i32, x2: i32) -> Vec<i32> {
        let points = &self.points;
        match points.len() {
            0 => return (x1..=x2).map(|_| 0).collect(),
            1 => return (x1..=x2).map(|_| points[0].1).collect(),
            _ => {}
        }
        let mut next = points
            .iter()
            .position(|point| point.0 >= x1)
            .unwrap_or(points.len());
        (x1..=x2)
            .map(|x| {
                while next < points.len() && x > points[next].0 {
                    next += 1;
                }
                match next {
                    0 => points[0].1,
                    _ if next == points.len() => points[next - 1].1,
                    _ => {
                        let (p, n) = (points[next - 1], points[next]);
                        p.1 + (n.1 - p.1) * (x - p.0) / (n.0 - p.0)
                    }
                }
            })
            .collect()
    }

    /// The value map of `ColorCurveFilter::setCurve`.
    pub(super) fn map(&self) -> [u8; 256] {
        let mut map = [0; 256];
        for (slot, value) in map.iter_mut().zip(self.values(0, 255)) {
            *slot = value.clamp(0, 255) as u8;
        }
        map
    }
}

pub(super) fn pixel(context: &mut Context<'_, '_>, map: &[u8; 256], source: Pixel) -> Pixel {
    let apply = |context: &Context<'_, '_>, mut color: Pixel, channels: &[Channels]| {
        for (value, channel) in color.iter_mut().zip(channels) {
            if context.has(*channel) {
                *value = map[usize::from(*value)];
            }
        }
        color
    };
    let rgba = [
        Channels::RED,
        Channels::GREEN,
        Channels::BLUE,
        Channels::ALPHA,
    ];
    match context.depth() {
        Depth::Rgba => apply(context, source, &rgba),
        Depth::Grayscale => apply(context, source, &[Channels::GRAY, Channels::ALPHA]),
        Depth::Indexed => {
            let index = if context.has(Channels::INDEX) {
                map[usize::from(source[0])]
            } else {
                let color = apply(context, context.entry(source[0]), &rgba);
                context.map_color(color)
            };
            // `MID(0, c, pal->size()-1)`.
            let last = context.source.palette.len() as i32 - 1;
            [i32::from(index).min(last).max(0) as u8, 0, 0, 0]
        }
    }
}
