// SPDX-License-Identifier: GPL-2.0-only

//! Despeckle, the median filter of `src/filters/median_filter.cpp`.

use pixelee_codecs::{Error, Result};
use pixelee_core::ink::Pixel;
use pixelee_core::{Depth, TiledMode};

use super::{Channels, Context, neighbors};

/// A median filter over a `width` x `height` window centered on each pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Despeckle {
    width: u16,
    height: u16,
    tiled: TiledMode,
}

impl Default for Despeckle {
    /// The 3 x 3 window of LibreSprite's command.
    fn default() -> Self {
        Self {
            width: 3,
            height: 3,
            tiled: TiledMode::default(),
        }
    }
}

impl Despeckle {
    /// The four-digit size entries of `despeckle.xml` limit sizes to 9999.
    pub const MAX_SIZE: u16 = 9999;

    pub fn new(width: u16, height: u16, tiled: TiledMode) -> Result<Self> {
        if !(1..=Self::MAX_SIZE).contains(&width) || !(1..=Self::MAX_SIZE).contains(&height) {
            return Err(Error::Invalid("despeckle sizes are 1 to 9999"));
        }
        Ok(Self {
            width,
            height,
            tiled,
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn tiled(&self) -> TiledMode {
        self.tiled
    }

    pub(super) fn buffers(&self) -> [Vec<u8>; 4] {
        let count = usize::from(self.width) * usize::from(self.height);
        std::array::from_fn(|_| vec![0; count])
    }

    pub(super) fn pixel(
        &self,
        context: &mut Context<'_, '_>,
        buffers: &mut [Vec<u8>; 4],
        at: (i32, i32),
        source: Pixel,
    ) -> Pixel {
        let depth = context.depth();
        let reader = context.source;
        let indices = context.has(Channels::INDEX);
        let mut count = 0;
        neighbors(
            reader,
            at,
            (i32::from(self.width), i32::from(self.height)),
            (i32::from(self.width / 2), i32::from(self.height / 2)),
            self.tiled,
            |color| {
                let channels = match depth {
                    Depth::Rgba => color,
                    Depth::Grayscale => color,
                    Depth::Indexed if indices => color,
                    Depth::Indexed => reader.entry(color[0]),
                };
                for (buffer, value) in buffers.iter_mut().zip(channels) {
                    buffer[count] = value;
                }
                count += 1;
            },
        );
        let middle = count / 2;
        let mut median = |channel: usize| *buffers[channel].select_nth_unstable(middle).1;
        let mut filter = |context: &Context<'_, '_>, color: Pixel, channels: &[Channels]| {
            let mut filtered = color;
            for (index, channel) in channels.iter().enumerate() {
                if context.has(*channel) {
                    filtered[index] = median(index);
                }
            }
            filtered
        };
        let rgba = [
            Channels::RED,
            Channels::GREEN,
            Channels::BLUE,
            Channels::ALPHA,
        ];
        match depth {
            Depth::Rgba => filter(context, source, &rgba),
            Depth::Grayscale => filter(context, source, &[Channels::GRAY, Channels::ALPHA]),
            Depth::Indexed if indices => [median(0), 0, 0, 0],
            Depth::Indexed => {
                let color = filter(context, context.entry(source[0]), &rgba);
                [context.map_color(color), 0, 0, 0]
            }
        }
    }
}
