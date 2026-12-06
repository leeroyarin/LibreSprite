// SPDX-License-Identifier: GPL-2.0-only

//! Image filters, ported from LibreSprite's `src/filters/` and the filter
//! manager in `src/app/commands/filters/filter_manager_impl.cpp`. Outline,
//! Hue/Saturation and Brightness/Contrast are clean-room filters written
//! from Aseprite's public documentation.
//!
//! [`Filter::apply`] computes the new pixels of one cel inside an area,
//! which serves both previews and [`Session::apply_filter`], the command
//! that applies a filter to the target cels as one undo step.
//!
//! [`Session::apply_filter`]: crate::Session::apply_filter

mod brightness_contrast;
mod color_curve;
mod commands;
mod convolution;
mod hue_saturation;
mod invert;
mod median;
mod outline;
mod replace;

use std::ops::{BitOr, BitOrAssign};

use pixelee_core::ink::{Pixel, RgbMap};
use pixelee_core::{Depth, Image, Mask, PaletteEntry, Rect, Rgba, TiledMode};

pub use brightness_contrast::BrightnessContrast;
pub use color_curve::ColorCurve;
pub use commands::{CelTarget, FilterTarget, filter_preview};
pub use convolution::ConvolutionMatrix;
pub use hue_saturation::{ColorModel, HueSaturation};
pub use median::Despeckle;
pub use outline::{Outline, OutlineMatrix, OutlinePlace};
pub use replace::ReplaceColor;

/// The channels a filter changes, like LibreSprite's `TARGET_*_CHANNEL`
/// flags in `src/filters/target.h`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Channels(u8);

impl Channels {
    pub const NONE: Self = Self(0);
    pub const RED: Self = Self(1);
    pub const GREEN: Self = Self(2);
    pub const BLUE: Self = Self(4);
    pub const ALPHA: Self = Self(8);
    pub const GRAY: Self = Self(16);
    pub const INDEX: Self = Self(32);
    /// LibreSprite's `TARGET_ALL_CHANNELS`, which leaves out the index.
    pub const ALL: Self = Self(1 | 2 | 4 | 8 | 16);

    pub fn bits(self) -> u8 {
        self.0
    }

    /// Unknown bits are dropped.
    pub fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & 63)
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl BitOr for Channels {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Channels {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

/// A filter and its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    InvertColor,
    ReplaceColor(ReplaceColor),
    ConvolutionMatrix {
        matrix: ConvolutionMatrix,
        /// Wraps neighbors at the canvas edges instead of repeating the edge.
        tiled: TiledMode,
    },
    ColorCurve(ColorCurve),
    /// LibreSprite's despeckle command, a median filter.
    Despeckle(Despeckle),
    Outline(Outline),
    HueSaturation(HueSaturation),
    BrightnessContrast(BrightnessContrast),
}

impl Filter {
    /// The undo label LibreSprite gives the filter.
    pub fn name(&self) -> &'static str {
        match self {
            Self::InvertColor => "Invert Color",
            Self::ReplaceColor(_) => "Replace Color",
            Self::ConvolutionMatrix { .. } => "Convolution Matrix",
            Self::ColorCurve(_) => "Color Curve",
            Self::Despeckle(_) => "Median Blur",
            Self::Outline(_) => "Outline",
            Self::HueSaturation(_) => "Hue/Saturation",
            Self::BrightnessContrast(_) => "Brightness/Contrast",
        }
    }

    /// The channels LibreSprite's command selects when it opens, from the
    /// `cmd_*.cpp` files; a convolution matrix uses its own default. The
    /// upstream filters follow Aseprite's scripting reference.
    pub fn default_channels(&self) -> Channels {
        let rgb = Channels::RED | Channels::GREEN | Channels::BLUE | Channels::GRAY;
        match self {
            Self::InvertColor | Self::Despeckle(_) => rgb,
            Self::ReplaceColor(_) => rgb | Channels::ALPHA | Channels::INDEX,
            Self::ConvolutionMatrix { matrix, .. } => matrix.default_channels(),
            Self::ColorCurve(_) => rgb | Channels::ALPHA,
            Self::Outline(_) => Channels::ALL | Channels::INDEX,
            Self::HueSaturation(_) | Self::BrightnessContrast(_) => rgb,
        }
    }

    /// The new values of the pixels inside `area` and `mask` that the filter
    /// changes, in canvas coordinates and the source's format. Like
    /// LibreSprite's filter manager, every pixel reads the unfiltered source,
    /// and `area` is clipped to the canvas.
    pub fn apply(
        &self,
        source: &FilterSource<'_>,
        channels: Channels,
        area: Rect,
        mask: Option<&Mask>,
    ) -> Vec<((u16, u16), Pixel)> {
        let Some(area) = clip(area, source.width, source.height) else {
            return Vec::new();
        };
        let mut context = Context {
            source,
            channels,
            rgbmap: RgbMap::new(source.palette, source.mask_index),
        };
        let mut state = State::new(self);
        let mut changed = Vec::new();
        for y in area.y..area.y + i32::from(area.h) {
            for x in area.x..area.x + i32::from(area.w) {
                if mask.is_some_and(|mask| !mask.contains(x, y)) {
                    continue;
                }
                let before = source.read(x, y);
                let after = match (self, &mut state) {
                    (Self::InvertColor, _) => invert::pixel(&mut context, before),
                    (Self::ReplaceColor(replace), _) => replace.pixel(&mut context, before),
                    (Self::ConvolutionMatrix { matrix, tiled }, _) => {
                        matrix.pixel(&mut context, *tiled, (x, y), before)
                    }
                    (Self::ColorCurve(_), State::Curve(map)) => {
                        color_curve::pixel(&mut context, map, before)
                    }
                    (Self::Despeckle(despeckle), State::Median(buffers)) => {
                        despeckle.pixel(&mut context, buffers, (x, y), before)
                    }
                    (Self::Outline(outline), _) => outline.pixel(&mut context, (x, y), before),
                    (Self::HueSaturation(adjust), _) => adjust.pixel(&mut context, before),
                    (Self::BrightnessContrast(adjust), State::Curve(map)) => {
                        adjust.pixel(&mut context, map, before)
                    }
                    _ => unreachable!("the state matches the filter"),
                };
                if after != before {
                    changed.push(((x as u16, y as u16), after));
                }
            }
        }
        changed
    }

    /// The whole of `image` filtered, as if it were the canvas.
    pub fn apply_to_image(
        &self,
        image: &Image,
        palette: &[PaletteEntry],
        channels: Channels,
    ) -> Image {
        let source = FilterSource::new(image, palette);
        let area = Rect {
            x: 0,
            y: 0,
            w: image.width(),
            h: image.height(),
        };
        let channel_count = image.depth().channels();
        let mut filtered = image.clone();
        for ((x, y), pixel) in self.apply(&source, channels, area, None) {
            filtered.set_pixel(x, y, &pixel[..channel_count]);
        }
        filtered
    }
}

/// The pixels a filter reads: a cel image placed on a canvas, like the
/// canvas-sized copy of the cel that LibreSprite's filter manager makes.
#[derive(Clone, Copy, Debug)]
pub struct FilterSource<'a> {
    pub image: &'a Image,
    /// The canvas position of the image's top-left pixel.
    pub x: i32,
    pub y: i32,
    /// The canvas size. Neighbors repeat or wrap at the canvas edges.
    pub width: u16,
    pub height: u16,
    /// The palette of indexed images.
    pub palette: &'a [PaletteEntry],
    /// The index that indexed results never map to: the transparent index
    /// when the sprite has no background layer, as in `Sprite::rgbMap`.
    pub mask_index: Option<u8>,
    /// The index of indexed canvas pixels outside the image. RGBA and
    /// grayscale pixels outside the image are transparent black.
    pub fill: u8,
}

impl<'a> FilterSource<'a> {
    /// `image` as the whole canvas.
    pub fn new(image: &'a Image, palette: &'a [PaletteEntry]) -> Self {
        Self {
            image,
            x: 0,
            y: 0,
            width: image.width(),
            height: image.height(),
            palette,
            mask_index: None,
            fill: 0,
        }
    }

    fn depth(&self) -> Depth {
        self.image.depth()
    }

    /// The pixel at a canvas point, with unused channels zero.
    fn read(&self, x: i32, y: i32) -> Pixel {
        let mut pixel = [0; 4];
        let inside = u16::try_from(x - self.x)
            .ok()
            .zip(u16::try_from(y - self.y).ok())
            .and_then(|(u, v)| self.image.pixel(u, v));
        match inside {
            Some(value) => pixel[..value.len()].copy_from_slice(value),
            None if self.depth() == Depth::Indexed => pixel[0] = self.fill,
            None => {}
        }
        pixel
    }

    /// A palette entry, like `Palette::getEntry`; missing entries are clear.
    fn entry(&self, index: u8) -> Rgba {
        self.palette
            .get(usize::from(index))
            .map_or([0; 4], |entry| entry.color)
    }
}

/// What a filter needs for one pixel, like LibreSprite's `FilterManager`.
struct Context<'a, 'b> {
    source: &'b FilterSource<'a>,
    channels: Channels,
    rgbmap: RgbMap<'a>,
}

impl Context<'_, '_> {
    fn depth(&self) -> Depth {
        self.source.depth()
    }

    fn has(&self, channel: Channels) -> bool {
        self.channels.contains(channel)
    }

    fn entry(&self, index: u8) -> Rgba {
        self.source.entry(index)
    }

    fn map_color(&mut self, color: Rgba) -> u8 {
        self.rgbmap.map_color(color)
    }
}

/// Settings that are worked out once for each run.
enum State {
    None,
    Curve([u8; 256]),
    Median([Vec<u8>; 4]),
}

impl State {
    fn new(filter: &Filter) -> Self {
        match filter {
            Filter::ColorCurve(curve) => Self::Curve(curve.map()),
            Filter::BrightnessContrast(adjust) => Self::Curve(adjust.map()),
            Filter::Despeckle(despeckle) => Self::Median(despeckle.buffers()),
            _ => Self::None,
        }
    }
}

/// Calls `visit` for each pixel of a `width` x `height` window whose
/// `center` is at (`x`, `y`), row by row. A literal port of
/// `get_neighboring_pixels` in `src/filters/neighboring_pixels.h`: outside
/// the canvas the edge repeats, or the canvas wraps on tiled axes.
#[allow(clippy::too_many_arguments)]
fn neighbors(
    source: &FilterSource<'_>,
    (x, y): (i32, i32),
    (width, height): (i32, i32),
    (center_x, center_y): (i32, i32),
    tiled: TiledMode,
    mut visit: impl FnMut(Pixel),
) {
    let (canvas_w, canvas_h) = (i32::from(source.width), i32::from(source.height));
    let mut get_y = y - center_y;
    let mut add_y = 0;
    if get_y < 0 {
        if tiled.y {
            get_y = canvas_h - (-(get_y + 1) % canvas_h) - 1;
        } else {
            add_y = -get_y;
            get_y = 0;
        }
    } else if get_y >= canvas_h {
        get_y = if tiled.y {
            get_y % canvas_h
        } else {
            canvas_h - 1
        };
    }
    for _ in 0..height {
        let mut get_x = x - center_x;
        let mut add_x = 0;
        if get_x < 0 {
            if tiled.x {
                get_x = canvas_w - (-(get_x + 1) % canvas_w) - 1;
            } else {
                add_x = -get_x;
                get_x = 0;
            }
        } else if get_x >= canvas_w {
            get_x = if tiled.x {
                get_x % canvas_w
            } else {
                canvas_w - 1
            };
        }
        // The column read. Like the C++ address, it lags `get_x` while
        // `add_x` counts down.
        let mut address = get_x;
        for _ in 0..width {
            visit(source.read(address, get_y));
            if get_x < canvas_w - 1 {
                get_x += 1;
                if add_x == 0 {
                    address += 1;
                } else {
                    add_x -= 1;
                }
            } else if tiled.x {
                get_x = 0;
                address = 0;
            }
        }
        if get_y < canvas_h - 1 {
            if add_y == 0 {
                get_y += 1;
            } else {
                add_y -= 1;
            }
        } else if tiled.y {
            get_y = 0;
        }
    }
}

fn clip(rect: Rect, width: u16, height: u16) -> Option<Rect> {
    let left = rect.x.max(0);
    let top = rect.y.max(0);
    let right = (rect.x + i32::from(rect.w)).min(i32::from(width));
    let bottom = (rect.y + i32::from(rect.h)).min(i32::from(height));
    (left < right && top < bottom).then(|| Rect {
        x: left,
        y: top,
        w: (right - left) as u16,
        h: (bottom - top) as u16,
    })
}
