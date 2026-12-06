// SPDX-License-Identifier: GPL-2.0-only

//! Invert color, ported from `src/filters/invert_color_filter.cpp`.

use pixelee_core::Depth;
use pixelee_core::ink::Pixel;

use super::{Channels, Context};

const RGBA: [Channels; 4] = [
    Channels::RED,
    Channels::GREEN,
    Channels::BLUE,
    Channels::ALPHA,
];

pub(super) fn pixel(context: &mut Context<'_, '_>, source: Pixel) -> Pixel {
    let invert = |context: &Context<'_, '_>, mut color: Pixel, channels: &[Channels]| {
        for (value, channel) in color.iter_mut().zip(channels) {
            if context.has(*channel) {
                *value ^= 0xff;
            }
        }
        color
    };
    match context.depth() {
        Depth::Rgba => invert(context, source, &RGBA),
        Depth::Grayscale => invert(context, source, &[Channels::GRAY, Channels::ALPHA]),
        Depth::Indexed if context.has(Channels::INDEX) => [source[0] ^ 0xff, 0, 0, 0],
        Depth::Indexed => {
            let color = invert(context, context.entry(source[0]), &RGBA);
            [context.map_color(color), 0, 0, 0]
        }
    }
}
