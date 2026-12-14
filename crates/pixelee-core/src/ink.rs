// SPDX-License-Identifier: GPL-2.0-only
// Blend and palette formulas follow the Aseprite document library (MIT), copyright 2001-2015 David Capello.

//! Inks decide the new value of each painted pixel. They are ported from
//! LibreSprite's `src/app/tools/ink_processing.h`, with the blenders of
//! `src/doc/blend_funcs.cpp` and the palette search of `src/doc/palette.cpp`.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{Depth, Image, LayerId, Mask, PaletteEntry, Rgba, Sprite};

/// The ink option of a painting tool, as in LibreSprite's context bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InkType {
    /// Paints opaque colors as they are and blends others.
    #[default]
    Simple,
    /// Blends the color with the tool opacity.
    AlphaCompositing,
    /// Writes the color, alpha included.
    CopyColor,
    /// Blends the color with the tool opacity and keeps each pixel's alpha.
    LockAlpha,
    /// Steps pixels through the palette.
    Shading,
}

impl InkType {
    /// Whether the tool opacity applies. Other inks paint at full opacity.
    pub fn has_opacity(self) -> bool {
        matches!(self, Self::AlphaCompositing | Self::LockAlpha)
    }
}

/// How a painted pixel gets its new value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ink {
    /// Writes the primary color. Background layers stay opaque.
    Copy,
    /// Blends the primary color over the pixel.
    Transparent,
    /// Moves the pixel toward the primary color, alpha included.
    Merge,
    /// Blends the primary color and keeps the pixel's alpha.
    LockAlpha,
    /// Merges the secondary color into pixels of the primary color and
    /// leaves other pixels alone.
    Replace,
    /// Blends the average of the 3 by 3 neighbourhood.
    Blur,
    /// Merges a random nearby pixel, shifted against the pointer movement.
    /// `seed` drives the random choice.
    Jumble { speed: (i32, i32), seed: u32 },
    /// Steps the pixel's palette entry one place, or along `ramp`, a list of
    /// palette indices, when it has two or more entries. `forward` steps
    /// toward later entries, as LibreSprite's right button does.
    Shading { ramp: Vec<u8>, forward: bool },
    /// Paints the colors of an image brush, like LibreSprite's brush ink.
    /// The image repeats from `origin`: each canvas pixel takes the image
    /// pixel at its offset from `origin`, wrapped to the image size.
    Brush {
        image: Arc<Image>,
        origin: (i32, i32),
    },
}

/// LibreSprite's tiled mode: painting past an edge continues on the
/// opposite edge, along the x axis, the y axis or both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TiledMode {
    pub x: bool,
    pub y: bool,
}

impl TiledMode {
    pub fn any(self) -> bool {
        self.x || self.y
    }
}

/// `value` wrapped into `0..size`, like LibreSprite's `wrap_value`.
pub fn wrap(value: i32, size: i32) -> i32 {
    value.rem_euclid(size.max(1))
}

/// One ink application. Colors become the target layer's pixel format as in
/// LibreSprite: RGBA as they are, grayscale by HSV value, and indexed by
/// the first exact palette match or else the closest entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InkPaint {
    pub ink: Ink,
    pub primary: Rgba,
    pub secondary: Rgba,
    pub opacity: u8,
    /// Wraps the neighbours that blur and jumble read.
    pub tiled: TiledMode,
}

/// A pixel value in the sprite's format; only the first channels are used.
pub type Pixel = [u8; 4];

/// `MUL_UN8` from LibreSprite: a rounded `a * b / 255` that also takes
/// negative `a`.
fn mul(a: i32, b: i32) -> i32 {
    let t = a * b + 0x80;
    ((t >> 8) + t) >> 8
}

pub(crate) fn rgba_normal(backdrop: Rgba, src: Rgba, opacity: u8) -> Rgba {
    if backdrop[3] == 0 {
        return [
            src[0],
            src[1],
            src[2],
            mul(src[3].into(), opacity.into()) as u8,
        ];
    }
    if src[3] == 0 {
        return backdrop;
    }
    let sa = mul(src[3].into(), opacity.into());
    let ba = i32::from(backdrop[3]);
    let ra = ba + sa - mul(ba, sa);
    let channel = |i: usize| {
        let (b, s) = (i32::from(backdrop[i]), i32::from(src[i]));
        (b + (s - b) * sa / ra) as u8
    };
    [channel(0), channel(1), channel(2), ra as u8]
}

fn rgba_merge(backdrop: Rgba, src: Rgba, opacity: u8) -> Rgba {
    let opacity = i32::from(opacity);
    let mut result = [0; 4];
    for i in 0..3 {
        let (b, s) = (i32::from(backdrop[i]), i32::from(src[i]));
        result[i] = if backdrop[3] == 0 {
            s
        } else if src[3] == 0 {
            b
        } else {
            b + mul(s - b, opacity)
        } as u8;
    }
    let ba = i32::from(backdrop[3]);
    result[3] = (ba + mul(i32::from(src[3]) - ba, opacity)) as u8;
    if result[3] == 0 {
        result = [0; 4];
    }
    result
}

/// Grayscale blenders work like the RGBA ones on a value and an alpha.
pub(crate) fn gray_normal(backdrop: Pixel, src: Pixel, opacity: u8) -> Pixel {
    let [v, _, _, a] = rgba_normal(gray(backdrop), gray(src), opacity);
    [v, a, 0, 0]
}

fn gray_merge(backdrop: Pixel, src: Pixel, opacity: u8) -> Pixel {
    let [v, _, _, a] = rgba_merge(gray(backdrop), gray(src), opacity);
    [v, a, 0, 0]
}

fn gray([v, a, ..]: Pixel) -> Rgba {
    [v, v, v, a]
}

/// The brush ink's grayscale value, `graya(r + g + b / 3, a)` with the
/// missing parentheses and the 8-bit truncation of LibreSprite.
fn brush_gray([r, g, b, a]: Rgba) -> Pixel {
    let value = i32::from(r) + i32::from(g) + i32::from(b) / 3;
    [value as u8, a, 0, 0]
}

/// LibreSprite's grayscale value of a color: its HSV value.
fn hsv_value([r, g, b, _]: Rgba) -> u8 {
    let value = f64::from(r.max(g).max(b)) / 255.0;
    (255.0 * value) as u8
}

/// Like LibreSprite's `Palette::findExactMatch`: the first entry equal to
/// `color` that is not `mask`.
pub fn find_exact_match(palette: &[PaletteEntry], color: Rgba, mask: Option<u8>) -> Option<u8> {
    palette
        .iter()
        .take(256)
        .enumerate()
        .find(|(index, entry)| entry.color == color && Some(*index as u8) != mask)
        .map(|(index, _)| index as u8)
}

/// Like LibreSprite's `Palette::findBestfit`: the closest entry in 5-bit
/// steps, weighting green, red, blue and alpha. Without alpha it gives
/// `mask` when there is one.
pub fn find_bestfit(palette: &[PaletteEntry], color: Rgba, mask: Option<u8>) -> u8 {
    let [r, g, b, a] = color.map(|channel| i32::from(channel >> 3));
    if let (0, Some(mask)) = (a, mask) {
        return mask;
    }
    let cost = |difference: i32, weight: i32| difference * difference * weight * weight;
    let mut best = 0;
    let mut lowest = i32::MAX;
    for (index, entry) in palette.iter().take(256).enumerate() {
        let [er, eg, eb, ea] = entry.color.map(|channel| i32::from(channel >> 3));
        let mut difference = cost(eg - g, 59);
        if difference >= lowest {
            continue;
        }
        difference += cost(er - r, 30);
        if difference >= lowest {
            continue;
        }
        difference += cost(eb - b, 11);
        if difference >= lowest {
            continue;
        }
        difference += cost(ea - a, 8);
        if difference < lowest && Some(index as u8) != mask {
            if difference == 0 {
                return index as u8;
            }
            best = index as u8;
            lowest = difference;
        }
    }
    best
}

const SCALE_5: [u8; 32] = [
    0, 8, 16, 24, 33, 41, 49, 57, 66, 74, 82, 90, 99, 107, 115, 123, 132, 140, 148, 156, 165, 173,
    181, 189, 198, 206, 214, 222, 231, 239, 247, 255,
];
const SCALE_3: [u8; 8] = [0, 36, 72, 109, 145, 182, 218, 255];

/// Where an ink writes and reads: the layer's pixel format and palette, and
/// the source pixels.
struct Target<'a> {
    depth: Depth,
    width: u16,
    height: u16,
    palette: &'a [PaletteEntry],
    /// The transparent index on transparent layers.
    mask: Option<u8>,
    background: bool,
    transparent: u8,
    tiled: TiledMode,
    cel: Option<(&'a Image, i32, i32)>,
    tilemap: Option<(&'a Sprite, u16, LayerId)>,
    rgbmap: RgbMap<'a>,
}

/// LibreSprite's `RgbMap`: the closest palette entry for colors reduced to
/// 5 bits per color channel and 3 bits of alpha, filled as colors are used.
pub struct RgbMap<'a> {
    palette: &'a [PaletteEntry],
    mask: Option<u8>,
    map: HashMap<usize, u8>,
}

impl<'a> RgbMap<'a> {
    /// `mask` is the transparent index that colors never map to.
    pub fn new(palette: &'a [PaletteEntry], mask: Option<u8>) -> Self {
        Self {
            palette,
            mask,
            map: HashMap::new(),
        }
    }

    /// The closest entry for `color`, found once per reduced color.
    pub fn map_color(&mut self, [r, g, b, a]: Rgba) -> u8 {
        let key = usize::from(a >> 5)
            | usize::from(b >> 3) << 3
            | usize::from(g >> 3) << 8
            | usize::from(r >> 3) << 13;
        let (palette, mask) = (self.palette, self.mask);
        *self.map.entry(key).or_insert_with(|| {
            let color = [
                SCALE_5[usize::from(r >> 3)],
                SCALE_5[usize::from(g >> 3)],
                SCALE_5[usize::from(b >> 3)],
                SCALE_3[usize::from(a >> 5)],
            ];
            find_bestfit(palette, color, mask)
        })
    }
}

impl Target<'_> {
    fn entry(&self, index: u8) -> Rgba {
        self.palette
            .get(usize::from(index))
            .map_or([0; 4], |entry| entry.color)
    }

    /// A palette entry as a blend input; the transparent index has no alpha.
    fn indexed_rgba(&self, index: u8) -> Rgba {
        let mut color = self.entry(index);
        if Some(index) == self.mask {
            color[3] = 0;
        }
        color
    }

    fn map_color(&mut self, color: Rgba) -> u8 {
        self.rgbmap.map_color(color)
    }

    /// An application color in the layer's format, like LibreSprite's
    /// `color_for_target_mask`.
    fn color(&self, color: Rgba) -> Pixel {
        match self.depth {
            Depth::Rgba => color,
            Depth::Grayscale => [hsv_value(color), color[3], 0, 0],
            // The mask color, which the eraser uses on transparent layers.
            Depth::Indexed if color[3] == 0 && self.mask.is_some() => [self.transparent, 0, 0, 0],
            Depth::Indexed => {
                let index = find_exact_match(self.palette, color, self.mask)
                    .unwrap_or_else(|| find_bestfit(self.palette, color, self.mask));
                [index, 0, 0, 0]
            }
        }
    }

    /// The source pixel at a canvas point, wrapped in tiled mode and
    /// clamped to the canvas otherwise. Pixels outside the cel are
    /// transparent.
    fn source(&self, x: i32, y: i32) -> Pixel {
        let (width, height) = (i32::from(self.width), i32::from(self.height));
        let x = if self.tiled.x {
            wrap(x, width)
        } else {
            x.clamp(0, width - 1)
        };
        let y = if self.tiled.y {
            wrap(y, height)
        } else {
            y.clamp(0, height - 1)
        };
        let inside = if let Some((sprite, frame, layer)) = self.tilemap {
            sprite.tilemap_pixel(frame, layer, x, y)
        } else {
            self.cel.and_then(|(image, left, top)| {
                let u = u16::try_from(x - left).ok()?;
                let v = u16::try_from(y - top).ok()?;
                image.pixel(u, v)
            })
        };
        let mut pixel = [0; 4];
        match inside {
            Some(value) => pixel[..value.len()].copy_from_slice(value),
            None if self.depth == Depth::Indexed => pixel[0] = self.transparent,
            None => {}
        }
        pixel
    }
}

/// A small xorshift generator standing in for C's `rand`.
struct Random(u32);

impl Random {
    fn next(&mut self) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 1) as i32
    }
}

impl InkPaint {
    fn pixel(&self, target: &mut Target, random: &mut Random, (x, y): (i32, i32)) -> Option<Pixel> {
        let depth = target.depth;
        let src = target.source(x, y);
        let primary = target.color(self.primary);
        let secondary = target.color(self.secondary);
        let opacity = self.opacity;
        Some(match &self.ink {
            Ink::Copy => {
                let mut color = primary;
                if target.background {
                    match depth {
                        Depth::Rgba => color[3] = 255,
                        Depth::Grayscale => color[1] = 255,
                        Depth::Indexed => {}
                    }
                }
                color
            }
            Ink::Transparent | Ink::Merge | Ink::LockAlpha => {
                let merge = self.ink == Ink::Merge;
                match depth {
                    Depth::Rgba => {
                        let mut result = if merge {
                            rgba_merge(src, primary, opacity)
                        } else {
                            rgba_normal(src, primary, opacity)
                        };
                        if self.ink == Ink::LockAlpha {
                            result[3] = src[3];
                        }
                        result
                    }
                    Depth::Grayscale => {
                        let mut result = if merge {
                            gray_merge(src, primary, opacity)
                        } else {
                            gray_normal(src, primary, opacity)
                        };
                        if self.ink == Ink::LockAlpha {
                            result[1] = src[1];
                        }
                        result
                    }
                    Depth::Indexed => {
                        let backdrop = target.indexed_rgba(src[0]);
                        let color = if merge {
                            target.indexed_rgba(primary[0])
                        } else {
                            target.entry(primary[0])
                        };
                        if self.ink == Ink::LockAlpha {
                            let [r, g, b, _] = rgba_normal(backdrop, color, opacity);
                            let index =
                                find_bestfit(target.palette, [r, g, b, backdrop[3]], target.mask);
                            return Some([index, 0, 0, 0]);
                        }
                        let result = if merge {
                            rgba_merge(backdrop, color, opacity)
                        } else {
                            rgba_normal(backdrop, color, opacity)
                        };
                        [target.map_color(result), 0, 0, 0]
                    }
                }
            }
            Ink::Replace => match depth {
                Depth::Rgba => {
                    let matches = (src[3] == 0 && primary[3] == 0)
                        || (src[3] > 0 && primary[3] > 0 && src[..3] == primary[..3]);
                    if !matches {
                        return None;
                    }
                    rgba_merge(src, secondary, opacity)
                }
                Depth::Grayscale => {
                    let matches = (src[1] == 0 && primary[1] == 0)
                        || (src[1] > 0 && primary[1] > 0 && src[0] == primary[0]);
                    if !matches {
                        return None;
                    }
                    gray_merge(src, secondary, opacity)
                }
                Depth::Indexed => {
                    if src[0] != primary[0] {
                        return None;
                    }
                    if opacity == 255 {
                        return Some(secondary);
                    }
                    let color = target.entry(secondary[0]);
                    let result = rgba_normal(target.entry(src[0]), color, opacity);
                    [target.map_color(result), 0, 0, 0]
                }
            },
            Ink::Blur => {
                let mut sum = [0i32; 4];
                let mut count = 0;
                for v in y - 1..=y + 1 {
                    for u in x - 1..=x + 1 {
                        let pixel = target.source(u, v);
                        let color = match depth {
                            Depth::Rgba => pixel,
                            Depth::Grayscale => gray(pixel),
                            Depth::Indexed if Some(pixel[0]) == target.mask => continue,
                            Depth::Indexed => target.entry(pixel[0]),
                        };
                        if color[3] > 0 {
                            for (total, channel) in sum.iter_mut().zip(color) {
                                *total += i32::from(channel);
                            }
                            count += 1;
                        }
                    }
                }
                if count == 0 {
                    return Some(src);
                }
                let average = [
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                    (sum[3] / 9) as u8,
                ];
                match depth {
                    Depth::Rgba => rgba_normal(src, average, opacity),
                    Depth::Grayscale => gray_normal(src, [average[0], average[3], 0, 0], opacity),
                    Depth::Indexed => {
                        let result = rgba_normal(target.entry(src[0]), average, opacity);
                        [target.map_color(result), 0, 0, 0]
                    }
                }
            }
            Ink::Jumble { speed, .. } => {
                let u = x + random.next() % 3 - 1 - speed.0 / 4;
                let v = y + random.next() % 3 - 1 - speed.1 / 4;
                let picked = target.source(u, v);
                match depth {
                    Depth::Rgba => rgba_merge(src, picked, opacity),
                    Depth::Grayscale => gray_merge(src, picked, opacity),
                    // LibreSprite treats index 0 as transparent here.
                    Depth::Indexed => {
                        let color = |index: u8| {
                            if index == 0 {
                                [0; 4]
                            } else {
                                target.entry(index)
                            }
                        };
                        let result = rgba_merge(color(src[0]), color(picked[0]), opacity);
                        if result[3] >= 128 {
                            [target.map_color(result), 0, 0, 0]
                        } else {
                            [0; 4]
                        }
                    }
                }
            }
            Ink::Shading { ramp, forward } => {
                let size = target.palette.len();
                let index = match depth {
                    Depth::Indexed => usize::from(src[0]),
                    _ => {
                        // Colors outside the palette are written back as they are.
                        let color = if depth == Depth::Rgba { src } else { gray(src) };
                        match find_exact_match(target.palette, color, None) {
                            Some(index) => usize::from(index),
                            None => return Some(src),
                        }
                    }
                };
                let next = if ramp.len() > 1 {
                    // Later pairs win, as each one overwrites LibreSprite's remap.
                    let step = ramp.windows(2).rfind(|pair| {
                        usize::from(if *forward { pair[0] } else { pair[1] }) == index
                    });
                    step.map_or(index, |pair| {
                        usize::from(if *forward { pair[1] } else { pair[0] })
                    })
                } else {
                    // Grayscale wraps at 255, like LibreSprite.
                    let last = if depth == Depth::Grayscale {
                        255
                    } else {
                        size.max(1) - 1
                    };
                    match forward {
                        true if index >= last => 0,
                        true => index + 1,
                        false if index == 0 => last,
                        false => index - 1,
                    }
                };
                let entry = target.entry(next as u8);
                match depth {
                    Depth::Rgba => entry,
                    Depth::Grayscale => [hsv_value(entry), entry[3], 0, 0],
                    Depth::Indexed => [next as u8, 0, 0, 0],
                }
            }
            Ink::Brush { image, origin } => {
                // `BrushInkProcessing` in `ink_processing.h`.
                let u = (x - origin.0).rem_euclid(i32::from(image.width()).max(1));
                let v = (y - origin.1).rem_euclid(i32::from(image.height()).max(1));
                let value = image.pixel(u as u16, v as u16)?;
                let mut color = [0; 4];
                color[..value.len()].copy_from_slice(value);
                match (depth, image.depth()) {
                    (Depth::Rgba, brush) => {
                        let color = match brush {
                            Depth::Rgba => color,
                            Depth::Indexed => target.entry(color[0]),
                            // LibreSprite reads past its palette here.
                            Depth::Grayscale => gray(color),
                        };
                        rgba_normal(src, color, opacity)
                    }
                    (Depth::Grayscale, brush) => {
                        let color = match brush {
                            Depth::Rgba => brush_gray(color),
                            Depth::Indexed => brush_gray(target.entry(color[0])),
                            Depth::Grayscale => color,
                        };
                        gray_normal(src, color, opacity)
                    }
                    (Depth::Indexed, Depth::Indexed) => color,
                    (Depth::Indexed, Depth::Rgba) => {
                        [find_bestfit(target.palette, color, Some(0)), 0, 0, 0]
                    }
                    (Depth::Indexed, Depth::Grayscale) => {
                        [find_bestfit(target.palette, gray(color), Some(0)), 0, 0, 0]
                    }
                }
            }
        })
    }
}

impl Sprite {
    fn ink_target(&self, frame: u16, layer: LayerId, tiled: TiledMode) -> Target<'_> {
        let is_tilemap = self.layer(layer).is_some_and(crate::Layer::is_tilemap);
        let cel = if is_tilemap {
            None
        } else {
            self.cel(frame, layer).zip(self.image(frame, layer))
        };
        let background = self.layer(layer).is_some_and(|layer| layer.background());
        let palette = self.palette(frame);
        let mask = (self.depth == Depth::Indexed && !background).then_some(self.transparent);
        Target {
            depth: self.depth,
            width: self.width,
            height: self.height,
            palette,
            mask,
            background,
            transparent: self.transparent,
            tiled,
            cel: cel.map(|(cel, image)| (image, i32::from(cel.x), i32::from(cel.y))),
            tilemap: is_tilemap.then_some((self, frame, layer)),
            rgbmap: RgbMap::new(palette, mask),
        }
    }

    /// Whether `color` paints fully opaque on `layer`. Indexed sprites use
    /// the alpha of the palette entry the color maps to.
    pub fn paints_opaque(&self, frame: u16, layer: LayerId, color: Rgba) -> bool {
        let target = self.ink_target(frame, layer, TiledMode::default());
        let pixel = target.color(color);
        match self.depth {
            Depth::Rgba => pixel[3] == 255,
            Depth::Grayscale => pixel[1] == 255,
            Depth::Indexed => target.entry(pixel[0])[3] == 255,
        }
    }

    /// The new values of canvas points under `ink`, reading pixels from this
    /// sprite. Points that the ink leaves alone, such as non-matching pixels
    /// under the replace ink, are left out, and so are points outside the
    /// canvas.
    pub fn ink_pixels(
        &self,
        frame: u16,
        layer: LayerId,
        points: &[(u16, u16)],
        ink: &InkPaint,
    ) -> Vec<((u16, u16), Pixel)> {
        let mut target = self.ink_target(frame, layer, ink.tiled);
        let seed = match ink.ink {
            Ink::Jumble { seed, .. } => seed.max(1),
            _ => 1,
        };
        let mut random = Random(seed);
        points
            .iter()
            .filter(|&&(x, y)| x < self.width && y < self.height)
            .filter_map(|&point| {
                let at = (i32::from(point.0), i32::from(point.1));
                Some((point, ink.pixel(&mut target, &mut random, at)?))
            })
            .collect()
    }

    /// Like [`Self::ink_pixels`], but supplies an explicit RGBA color per canvas point.
    pub fn ink_colored_pixels(
        &self,
        frame: u16,
        layer: LayerId,
        pixels: &[((u16, u16), Rgba)],
        ink: &InkPaint,
    ) -> Vec<((u16, u16), Pixel)> {
        let mut target = self.ink_target(frame, layer, ink.tiled);
        let seed = match ink.ink {
            Ink::Jumble { seed, .. } => seed.max(1),
            _ => 1,
        };
        let mut random = Random(seed);
        let mut step = ink.clone();
        pixels
            .iter()
            .filter(|&&(point, _)| point.0 < self.width && point.1 < self.height)
            .filter_map(|&(point, color)| {
                step.primary = color;
                let at = (i32::from(point.0), i32::from(point.1));
                Some((point, step.pixel(&mut target, &mut random, at)?))
            })
            .collect()
    }

    /// The new values of the canvas points where `image` is dropped onto
    /// `layer`, like the end of LibreSprite's pasted moving pixels. `image`
    /// is in the sprite's format and `mask` places it: the image's corner
    /// is at the mask's bounds, and only pixels inside the mask and the
    /// canvas are dropped. RGBA and grayscale pixels blend over the layer;
    /// indexed pixels replace it, except for the transparent index.
    pub fn paste_pixels(
        &self,
        frame: u16,
        layer: LayerId,
        image: &Image,
        mask: &Mask,
    ) -> Vec<((u16, u16), Pixel)> {
        let Some(area) = mask.bounds() else {
            return Vec::new();
        };
        if image.depth() != self.depth {
            return Vec::new();
        }
        let target = self.ink_target(frame, layer, TiledMode::default());
        let channels = self.depth.channels();
        let mut pixels = Vec::new();
        for v in 0..image.height() {
            for u in 0..image.width() {
                let (x, y) = (area.x + i32::from(u), area.y + i32::from(v));
                let inside = (0..i32::from(self.width)).contains(&x)
                    && (0..i32::from(self.height)).contains(&y);
                if !inside || !mask.contains(x, y) {
                    continue;
                }
                let mut src = [0; 4];
                src[..channels].copy_from_slice(image.pixel(u, v).expect("inside the image"));
                let value = match self.depth {
                    Depth::Rgba => rgba_normal(target.source(x, y), src, 255),
                    Depth::Grayscale => gray_normal(target.source(x, y), src, 255),
                    Depth::Indexed if src[0] == self.transparent => continue,
                    Depth::Indexed => src,
                };
                pixels.push(((x as u16, y as u16), value));
            }
        }
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mul_matches_libresprite_for_negative_values() {
        assert_eq!(mul(255, 255), 255);
        assert_eq!(mul(128, 128), 64);
        assert_eq!(mul(-100, 128), -50);
        assert_eq!(mul(-1, 255), -1);
        assert_eq!(mul(-1, 1), 0);
    }
}
