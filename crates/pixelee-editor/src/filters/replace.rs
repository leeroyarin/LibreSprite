// SPDX-License-Identifier: GPL-2.0-only

//! Replace color, ported from `src/filters/replace_color_filter.cpp`.

use pixelee_core::Depth;
use pixelee_core::ink::Pixel;

use super::{Channels, Context};

/// Replaces colors within `tolerance` of `from` with `to`, channel by
/// channel. Colors are in the sprite's format: RGBA values, a gray value
/// and alpha, or a palette index. Frontends convert picked colors with
/// [`pixelee_core::Sprite::native_color`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplaceColor {
    pub from: Pixel,
    pub to: Pixel,
    pub tolerance: u8,
}

impl ReplaceColor {
    pub(super) fn pixel(&self, context: &mut Context<'_, '_>, source: Pixel) -> Pixel {
        let tolerance = i32::from(self.tolerance);
        let near = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs() <= tolerance;
        // Untargeted channels always match, and keep their source value.
        let replace = |context: &Context<'_, '_>,
                       source: Pixel,
                       from: Pixel,
                       to: Pixel,
                       channels: &[Channels]|
         -> Option<Pixel> {
            let mut result = source;
            for (index, channel) in channels.iter().enumerate() {
                if context.has(*channel) {
                    if !near(source[index], from[index]) {
                        return None;
                    }
                    result[index] = to[index];
                }
            }
            Some(result)
        };
        let rgba = [
            Channels::RED,
            Channels::GREEN,
            Channels::BLUE,
            Channels::ALPHA,
        ];
        match context.depth() {
            Depth::Rgba => replace(context, source, self.from, self.to, &rgba).unwrap_or(source),
            Depth::Grayscale => {
                let channels = [Channels::GRAY, Channels::ALPHA];
                replace(context, source, self.from, self.to, &channels).unwrap_or(source)
            }
            Depth::Indexed if context.has(Channels::INDEX) => {
                if near(source[0], self.from[0]) {
                    [self.to[0], 0, 0, 0]
                } else {
                    source
                }
            }
            Depth::Indexed => {
                let from = context.entry(self.from[0]);
                let to = context.entry(self.to[0]);
                let color = context.entry(source[0]);
                match replace(context, color, from, to, &rgba) {
                    Some(color) => [context.map_color(color), 0, 0, 0],
                    None => source,
                }
            }
        }
    }
}
