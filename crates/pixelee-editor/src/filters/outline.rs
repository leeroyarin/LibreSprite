// SPDX-License-Identifier: GPL-2.0-only

//! Outline, a clean-room filter written from Aseprite's public scripting
//! reference for `app.command.Outline`. See
//! `docs/migration/coverage/upstream-filters.md` for the choices made where
//! the reference is silent.

use pixelee_core::ink::Pixel;
use pixelee_core::{Depth, LayerId, Sprite, TiledMode};

use super::{Channels, Context, FilterSource, neighbors};

/// Where the outline goes relative to the shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OutlinePlace {
    /// On the shape's own pixels that touch the background.
    Inside,
    /// On the background pixels that touch the shape.
    #[default]
    Outside,
}

/// The neighbors of a pixel that count as touching it: a set of the eight
/// cells around the center of a 3x3 grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OutlineMatrix(u16);

impl OutlineMatrix {
    /// No neighbors, so nothing is outlined.
    pub const NONE: Self = Self(0);
    /// The four neighbors that share an edge: a 3x3 circle.
    pub const CIRCLE: Self = Self(bit(0, -1) | bit(-1, 0) | bit(1, 0) | bit(0, 1));
    /// All eight neighbors.
    pub const SQUARE: Self = Self(0b1_1111_1111 & !bit(0, 0));
    /// The left and right neighbors.
    pub const HORIZONTAL: Self = Self(bit(-1, 0) | bit(1, 0));
    /// The neighbors above and below.
    pub const VERTICAL: Self = Self(bit(0, -1) | bit(0, 1));

    /// Whether the neighbor at (`dx`, `dy`), each in `-1..=1`, counts. The
    /// center never counts.
    pub fn contains(self, dx: i32, dy: i32) -> bool {
        Self::cell(dx, dy).is_some_and(|cell| self.0 & (1 << cell) != 0)
    }

    /// The matrix with the neighbor at (`dx`, `dy`) turned on or off. The
    /// center and cells outside the grid are ignored.
    #[must_use]
    pub fn with(self, dx: i32, dy: i32, on: bool) -> Self {
        match Self::cell(dx, dy) {
            Some(cell) if on => Self(self.0 | 1 << cell),
            Some(cell) => Self(self.0 & !(1 << cell)),
            None => self,
        }
    }

    /// A matrix from the integer form that scripts pass: 256 for the top
    /// left neighbor, then each cell in reading order halves the value, down
    /// to 1 for the bottom right. The center (16) is ignored.
    pub fn from_code(code: u16) -> Self {
        let mut matrix = Self::NONE;
        for cell in 0..9 {
            if code & (1 << (8 - cell)) != 0 {
                matrix = matrix.with(cell % 3 - 1, cell / 3 - 1, true);
            }
        }
        matrix
    }

    /// The integer form of [`OutlineMatrix::from_code`].
    pub fn code(self) -> u16 {
        (0..9)
            .filter(|&cell| self.0 & (1 << cell) != 0)
            .map(|cell| 1 << (8 - cell))
            .sum()
    }

    /// The cell index in reading order, or `None` for the center and cells
    /// outside the grid.
    fn cell(dx: i32, dy: i32) -> Option<u16> {
        ((-1..=1).contains(&dx) && (-1..=1).contains(&dy) && (dx, dy) != (0, 0))
            .then(|| ((dy + 1) * 3 + dx + 1) as u16)
    }
}

impl Default for OutlineMatrix {
    fn default() -> Self {
        Self::CIRCLE
    }
}

const fn bit(dx: i32, dy: i32) -> u16 {
    1 << ((dy + 1) * 3 + dx + 1)
}

/// Draws `color` along the edge between the background and the rest.
/// Colors are in the sprite's format, like [`super::ReplaceColor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    pub color: Pixel,
    /// The color that is not part of a shape. A clear background matches
    /// every pixel with zero alpha; otherwise the match is exact.
    pub background: Pixel,
    pub place: OutlinePlace,
    pub matrix: OutlineMatrix,
    /// Wraps neighbors at the canvas edges instead of repeating the edge.
    pub tiled: TiledMode,
}

impl Outline {
    /// The background the outline dialog starts with: the top-left canvas
    /// pixel of the cel on a background layer, and the clear color on other
    /// layers (the transparent index on indexed sprites).
    pub fn default_background(sprite: &Sprite, frame: u16, layer: LayerId) -> Pixel {
        let indexed = sprite.depth == Depth::Indexed;
        let clear = [if indexed { sprite.transparent } else { 0 }, 0, 0, 0];
        let background = sprite.layer(layer).is_some_and(|info| info.background());
        let (Some(cel), Some(image)) = (sprite.cel(frame, layer), sprite.image(frame, layer))
        else {
            return clear;
        };
        if !background {
            return clear;
        }
        FilterSource {
            image,
            x: cel.x.into(),
            y: cel.y.into(),
            width: sprite.width,
            height: sprite.height,
            palette: sprite.palette(frame),
            mask_index: None,
            fill: clear[0],
        }
        .read(0, 0)
    }

    /// Whether `pixel` is the background.
    fn is_background(&self, depth: Depth, pixel: Pixel) -> bool {
        let alpha = match depth {
            Depth::Rgba => 3,
            Depth::Grayscale => 1,
            Depth::Indexed => return pixel[0] == self.background[0],
        };
        if self.background[alpha] == 0 {
            pixel[alpha] == 0
        } else {
            pixel[..=alpha] == self.background[..=alpha]
        }
    }

    pub(super) fn pixel(
        &self,
        context: &mut Context<'_, '_>,
        at: (i32, i32),
        source: Pixel,
    ) -> Pixel {
        let depth = context.depth();
        let mut window = [[0; 4]; 9];
        let mut cells = window.iter_mut();
        neighbors(context.source, at, (3, 3), (1, 1), self.tiled, |color| {
            *cells.next().expect("nine neighbors") = color;
        });
        let inside = !self.is_background(depth, source);
        if inside != (self.place == OutlinePlace::Inside) {
            return source;
        }
        let touches = window.iter().enumerate().any(|(cell, &color)| {
            let (dx, dy) = (cell as i32 % 3 - 1, cell as i32 / 3 - 1);
            self.matrix.contains(dx, dy) && self.is_background(depth, color) == inside
        });
        if !touches {
            return source;
        }
        let paint =
            |context: &Context<'_, '_>, mut color: Pixel, outline: Pixel, channels: &[Channels]| {
                for ((value, channel), new) in color.iter_mut().zip(channels).zip(outline) {
                    if context.has(*channel) {
                        *value = new;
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
        match depth {
            Depth::Rgba => paint(context, source, self.color, &rgba),
            Depth::Grayscale => paint(
                context,
                source,
                self.color,
                &[Channels::GRAY, Channels::ALPHA],
            ),
            Depth::Indexed if context.has(Channels::INDEX) => [self.color[0], 0, 0, 0],
            Depth::Indexed => {
                let outline = context.entry(self.color[0]);
                let color = paint(context, context.entry(source[0]), outline, &rgba);
                [context.map_color(color), 0, 0, 0]
            }
        }
    }
}
