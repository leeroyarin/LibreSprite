// SPDX-License-Identifier: GPL-2.0-only

//! Color mode changes with dithering and palettes made from a sprite, ported
//! from LibreSprite's `src/render/quantization.cpp`,
//! `src/render/ordered_dither.h`, `src/render/color_histogram.h`,
//! `src/render/median_cut.h` and `src/app/cmd/set_pixel_format.cpp`.
//! The ordered and error diffusion algorithms, the matrix choice, the
//! dithering factor, the fit criteria and the gray methods are a clean-room
//! implementation from Aseprite's public documentation.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::RangeInclusive;

use crate::convert::{IndexedPalette, convert};
use crate::ink::RgbMap;
use crate::{CelData, Depth, Error, Image, Layer, PaletteEntry, Result, Rgba, Sprite};

const BLACK: Rgba = [0, 0, 0, 255];

/// LibreSprite's `DitheringMethod`. See [`DitheringOptions`] for the other
/// algorithms, matrices and the dithering factor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dithering {
    #[default]
    None,
    /// An 8x8 Bayer matrix, used for RGB images converted to indexed. This is
    /// [`DitheringAlgorithm::Old`] with [`DitheringMatrix::default`].
    Ordered,
}

/// How RGBA images are dithered when they are converted to indexed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DitheringAlgorithm {
    /// Each pixel takes its closest palette entry.
    #[default]
    None,
    /// Each pixel mixes the two palette entries that best surround its
    /// color, in proportions set by the matrix threshold.
    Ordered,
    /// LibreSprite's ordered dithering, kept as Aseprite's "old" option.
    Old,
    /// Floyd-Steinberg error diffusion.
    ErrorDiffusion,
}

impl DitheringAlgorithm {
    pub const ALL: [Self; 4] = [Self::None, Self::Ordered, Self::Old, Self::ErrorDiffusion];

    /// The name the CLI and the scripting API use.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Ordered => "ordered",
            Self::Old => "old",
            Self::ErrorDiffusion => "error-diffusion",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|algorithm| algorithm.name() == name)
    }
}

/// A threshold matrix for ordered dithering, repeated over the image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DitheringMatrix {
    width: usize,
    height: usize,
    /// Row by row, from the top.
    values: Vec<u16>,
    max: u16,
}

impl DitheringMatrix {
    /// The names of the built-in matrices.
    pub const NAMES: [&str; 3] = ["bayer8x8", "bayer4x4", "bayer2x2"];

    /// A matrix of `width` by `height` thresholds given row by row from the
    /// top, as extension matrices arrive. Thresholds are relative to the
    /// largest one, so any range works.
    pub fn new(width: usize, height: usize, values: Vec<u16>) -> Result<Self> {
        if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
            return Err(Error::Invalid("dithering matrix sides must be 1 to 256"));
        }
        if values.len() != width * height {
            return Err(Error::Invalid(
                "dithering matrix needs width times height values",
            ));
        }
        let max = values.iter().copied().max().unwrap_or(0);
        Ok(Self {
            width,
            height,
            values,
            max,
        })
    }

    /// The Bayer matrix of `size` by `size`, with LibreSprite's order:
    /// the threshold at `(x, y)` is `bayer_matrix()[x][y]`. `size` is a power
    /// of two from 2 to 256.
    pub fn bayer(size: usize) -> Result<Self> {
        if !(2..=256).contains(&size) || !size.is_power_of_two() {
            return Err(Error::Invalid(
                "Bayer matrix size must be a power of two from 2 to 256",
            ));
        }
        let values = (0..size * size)
            .map(|index| bayer(index % size, index / size, size))
            .collect();
        Self::new(size, size, values)
    }

    /// A built-in matrix by its name in [`Self::NAMES`].
    pub fn named(name: &str) -> Option<Self> {
        let size = match name {
            "bayer8x8" => 8,
            "bayer4x4" => 4,
            "bayer2x2" => 2,
            _ => return None,
        };
        Self::bayer(size).ok()
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// The largest threshold.
    pub fn max(&self) -> u16 {
        self.max
    }

    /// The threshold at an image position, with the matrix repeated.
    pub fn value(&self, x: usize, y: usize) -> u16 {
        self.values[(y % self.height) * self.width + x % self.width]
    }
}

impl Default for DitheringMatrix {
    /// The 8x8 Bayer matrix.
    fn default() -> Self {
        Self::bayer(8).expect("8 is a valid Bayer size")
    }
}

/// A dithering algorithm with its matrix and factor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DitheringOptions {
    algorithm: DitheringAlgorithm,
    matrix: DitheringMatrix,
    factor: u8,
}

impl Default for DitheringOptions {
    fn default() -> Self {
        Self::new(DitheringAlgorithm::None)
    }
}

impl DitheringOptions {
    /// `algorithm` with the 8x8 Bayer matrix at full strength.
    pub fn new(algorithm: DitheringAlgorithm) -> Self {
        Self {
            algorithm,
            matrix: DitheringMatrix::default(),
            factor: 100,
        }
    }

    /// The matrix of the ordered algorithms. Error diffusion ignores it.
    pub fn with_matrix(self, matrix: DitheringMatrix) -> Self {
        Self { matrix, ..self }
    }

    /// The dithering strength from 0 to 100 percent. 0 is no dithering.
    pub fn with_factor(self, factor: u8) -> Result<Self> {
        if factor > 100 {
            return Err(Error::Invalid("dithering factor must be 0 to 100"));
        }
        Ok(Self { factor, ..self })
    }

    pub fn algorithm(&self) -> DitheringAlgorithm {
        self.algorithm
    }

    pub fn matrix(&self) -> &DitheringMatrix {
        &self.matrix
    }

    pub fn factor(&self) -> u8 {
        self.factor
    }

    fn active(&self) -> bool {
        self.algorithm != DitheringAlgorithm::None && self.factor > 0
    }
}

impl From<Dithering> for DitheringOptions {
    fn from(dithering: Dithering) -> Self {
        match dithering {
            Dithering::None => Self::new(DitheringAlgorithm::None),
            Dithering::Ordered => Self::new(DitheringAlgorithm::Old),
        }
    }
}

/// How colors are matched with palette entries when converting to indexed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FitCriteria {
    /// LibreSprite's `RgbMap`: colors reduced to 5 bits per color channel
    /// and 3 bits of alpha, matched with weighted RGBA distances.
    #[default]
    Default,
    /// Euclidean distance of the exact sRGB values.
    Rgb,
    /// Euclidean distance of linear-light RGB.
    LinearizedRgb,
    /// Euclidean distance in CIE XYZ (D65).
    CieXyz,
    /// Euclidean distance in CIE L*a*b* (CIE76, D65).
    CieLab,
}

impl FitCriteria {
    pub const ALL: [Self; 5] = [
        Self::Default,
        Self::Rgb,
        Self::LinearizedRgb,
        Self::CieXyz,
        Self::CieLab,
    ];

    /// The name the scripting API uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Rgb => "rgb",
            Self::LinearizedRgb => "linearizedRGB",
            Self::CieXyz => "ciexyz",
            Self::CieLab => "cielab",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|criteria| criteria.name() == name)
    }

    /// A color as a point for distances. Alpha is scaled to the range of
    /// the space's first coordinate.
    fn point(self, [r, g, b, a]: Rgba) -> [f64; 4] {
        let alpha = f64::from(a) / 255.0;
        match self {
            Self::Default | Self::Rgb => [r, g, b, a].map(f64::from),
            Self::LinearizedRgb => {
                let [r, g, b] = [r, g, b].map(linearize);
                [r, g, b, alpha]
            }
            Self::CieXyz => {
                let [x, y, z] = xyz([r, g, b]);
                [x, y, z, alpha]
            }
            Self::CieLab => {
                let [x, y, z] = xyz([r, g, b]);
                let f = |t: f64| {
                    const DELTA: f64 = 6.0 / 29.0;
                    if t > DELTA * DELTA * DELTA {
                        t.cbrt()
                    } else {
                        t / (3.0 * DELTA * DELTA) + 4.0 / 29.0
                    }
                };
                let (fx, fy, fz) = (f(x / 0.95047), f(y), f(z / 1.08883));
                [
                    116.0 * fy - 16.0,
                    500.0 * (fx - fy),
                    200.0 * (fy - fz),
                    100.0 * alpha,
                ]
            }
        }
    }
}

/// The sRGB transfer function, inverted.
fn linearize(channel: u8) -> f64 {
    let value = f64::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear sRGB to CIE XYZ with the D65 white point.
fn xyz(rgb: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(linearize);
    [
        0.4124564 * r + 0.3575761 * g + 0.1804375 * b,
        0.2126729 * r + 0.7151522 * g + 0.0721750 * b,
        0.0193339 * r + 0.1191920 * g + 0.9503041 * b,
    ]
}

/// How RGBA becomes gray when converting to grayscale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToGray {
    /// LibreSprite's `rgba_luma`.
    #[default]
    Luma,
    /// The HSV value: the largest channel.
    Hsv,
    /// The HSL lightness: the mean of the largest and smallest channels,
    /// rounded half up.
    Hsl,
}

impl ToGray {
    pub const ALL: [Self; 3] = [Self::Luma, Self::Hsv, Self::Hsl];

    /// The name the scripting API uses.
    pub fn name(self) -> &'static str {
        match self {
            Self::Luma => "luma",
            Self::Hsv => "hsv",
            Self::Hsl => "hsl",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|method| method.name() == name)
    }

    fn gray(self, [r, g, b, _]: Rgba) -> u8 {
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        match self {
            Self::Luma => unreachable!("luma conversions use `convert`"),
            Self::Hsv => max,
            Self::Hsl => (u16::from(max) + u16::from(min)).div_ceil(2) as u8,
        }
    }
}

/// Every option of a color mode change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColorModeOptions {
    dithering: DitheringOptions,
    fit: FitCriteria,
    to_gray: ToGray,
}

impl ColorModeOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Dithering for RGBA images converted to indexed.
    pub fn with_dithering(self, dithering: DitheringOptions) -> Self {
        Self { dithering, ..self }
    }

    /// Color matching for any image converted to indexed.
    pub fn with_fit(self, fit: FitCriteria) -> Self {
        Self { fit, ..self }
    }

    /// The gray of any image converted to grayscale.
    pub fn with_to_gray(self, to_gray: ToGray) -> Self {
        Self { to_gray, ..self }
    }

    pub fn dithering(&self) -> &DitheringOptions {
        &self.dithering
    }

    pub fn fit(&self) -> FitCriteria {
        self.fit
    }

    pub fn to_gray(&self) -> ToGray {
        self.to_gray
    }
}

impl From<Dithering> for ColorModeOptions {
    fn from(dithering: Dithering) -> Self {
        Self::new().with_dithering(dithering.into())
    }
}

/// LibreSprite's `BayerMatrix<N>`: `matrix[i][j]` is its `operator()(i, j)`.
pub fn bayer_matrix<const N: usize>() -> [[u16; N]; N] {
    const { assert!(N >= 2 && N <= 256 && N.is_power_of_two()) };
    let mut matrix = [[0; N]; N];
    for (i, row) in matrix.iter_mut().enumerate() {
        for (j, value) in row.iter_mut().enumerate() {
            *value = bayer(i, j, N);
        }
    }
    matrix
}

fn bayer(i: usize, j: usize, n: usize) -> u16 {
    const D2: [u16; 4] = [0, 2, 3, 1];
    if n == 2 {
        D2[i * 2 + j]
    } else {
        let half = n / 2;
        4 * bayer(i % half, j % half, half) + bayer(i / half, j / half, 2)
    }
}

/// LibreSprite's `render::convert_pixel_format`. `palette.palette` is both
/// the palette of indexed sources and the palette that indexed results use.
/// `mask` is the transparent index of the `RgbMap`, which is `None` when the
/// sprite has a background layer, and transparent pixels in indexed results
/// become `new_mask`. Dithering only applies from RGBA to indexed.
pub fn convert_pixel_format(
    image: &Image,
    palette: IndexedPalette,
    depth: Depth,
    dithering: Dithering,
    mask: Option<u8>,
    new_mask: u8,
) -> Result<Image> {
    convert_pixel_format_with(image, palette, depth, &dithering.into(), mask, new_mask)
}

/// [`convert_pixel_format`] with every option. Dithering applies from RGBA
/// to indexed, color matching to any conversion to indexed, and the gray
/// method to any conversion to grayscale.
pub fn convert_pixel_format_with(
    image: &Image,
    palette: IndexedPalette,
    depth: Depth,
    options: &ColorModeOptions,
    mask: Option<u8>,
    new_mask: u8,
) -> Result<Image> {
    let entries = palette.palette;
    let from = image.depth();
    match depth {
        Depth::Indexed if from == Depth::Rgba && options.dithering.active() => {
            let mut matcher = Matcher::new(entries, mask, options.fit);
            let dithering = &options.dithering;
            match dithering.algorithm {
                DitheringAlgorithm::Old => dither_old(image, entries, &mut matcher, dithering),
                DitheringAlgorithm::Ordered => {
                    dither_ordered(image, entries, mask, &mut matcher, dithering, new_mask)
                }
                DitheringAlgorithm::ErrorDiffusion => {
                    diffuse_error(image, entries, &mut matcher, dithering.factor, new_mask)
                }
                DitheringAlgorithm::None => unreachable!("inactive dithering"),
            }
        }
        Depth::Indexed if options.fit != FitCriteria::Default && from != Depth::Indexed => {
            let mut matcher = Matcher::new(entries, mask, options.fit);
            let rgba = convert(image, palette, Depth::Rgba, None, 0)?;
            map_pixels(&rgba, Depth::Indexed, |color| {
                [if color[3] == 0 {
                    new_mask
                } else {
                    matcher.map_color(color)
                }]
            })
        }
        Depth::Grayscale if options.to_gray != ToGray::Luma && from != Depth::Grayscale => {
            let rgba = convert(image, palette, Depth::Rgba, None, 0)?;
            map_pixels(&rgba, Depth::Grayscale, |color| {
                [options.to_gray.gray(color), color[3]]
            })
        }
        _ => {
            let mut rgbmap = RgbMap::new(entries, mask);
            convert(image, palette, depth, Some(&mut rgbmap), new_mask)
        }
    }
}

/// An RGBA image with each pixel mapped to `depth`, in row order.
fn map_pixels<const N: usize>(
    image: &Image,
    depth: Depth,
    mut map: impl FnMut(Rgba) -> [u8; N],
) -> Result<Image> {
    let mut bytes =
        Vec::with_capacity(usize::from(image.width()) * usize::from(image.height()) * N);
    for y in 0..image.height() {
        for x in 0..image.width() {
            let pixel = image.pixel(x, y).expect("inside the image");
            bytes.extend(map(pixel.try_into().expect("four channels")));
        }
    }
    Image::from_bytes(image.width(), image.height(), depth, bytes)
}

/// Finds palette entries for colors with a [`FitCriteria`].
enum Matcher<'a> {
    RgbMap(RgbMap<'a>),
    Fit {
        criteria: FitCriteria,
        mask: Option<u8>,
        /// Candidate entries with their points.
        points: Vec<(u8, [f64; 4])>,
        cache: HashMap<Rgba, u8>,
    },
}

impl<'a> Matcher<'a> {
    fn new(palette: &'a [PaletteEntry], mask: Option<u8>, criteria: FitCriteria) -> Self {
        if criteria == FitCriteria::Default {
            return Self::RgbMap(RgbMap::new(palette, mask));
        }
        let points = palette
            .iter()
            .take(256)
            .enumerate()
            .map(|(index, entry)| (index as u8, entry.color))
            .filter(|&(index, _)| Some(index) != mask)
            .map(|(index, color)| (index, criteria.point(color)))
            .collect();
        Self::Fit {
            criteria,
            mask,
            points,
            cache: HashMap::new(),
        }
    }

    /// The closest entry that is not the mask. Like `find_bestfit`, colors
    /// without alpha give the mask when there is one, and an empty palette
    /// gives 0.
    fn map_color(&mut self, color: Rgba) -> u8 {
        match self {
            Self::RgbMap(rgbmap) => rgbmap.map_color(color),
            Self::Fit {
                criteria,
                mask,
                points,
                cache,
            } => {
                if let (0, Some(mask)) = (color[3], *mask) {
                    return mask;
                }
                *cache.entry(color).or_insert_with(|| {
                    let target = criteria.point(color);
                    let distance = |point: &[f64; 4]| -> f64 {
                        (0..4).map(|c| (point[c] - target[c]).powi(2)).sum()
                    };
                    let mut best = (0, f64::INFINITY);
                    for (index, point) in points.iter() {
                        let distance = distance(point);
                        if distance < best.1 {
                            best = (*index, distance);
                        }
                    }
                    best.0
                })
            }
        }
    }
}

fn entry_color(palette: &[PaletteEntry], index: u8) -> [i32; 4] {
    palette
        .get(usize::from(index))
        .map_or([0; 4], |entry| entry.color)
        .map(i32::from)
}

/// `OrderedDither::ditherRgbImageToIndexed` with no transparent index, as
/// `convert_pixel_format` uses it, for any matrix and factor. The matrix
/// follows image coordinates, not canvas coordinates.
fn dither_old(
    image: &Image,
    palette: &[PaletteEntry],
    matcher: &mut Matcher,
    options: &DitheringOptions,
) -> Result<Image> {
    let mut bytes = Vec::with_capacity(usize::from(image.width()) * usize::from(image.height()));
    for y in 0..image.height() {
        for x in 0..image.width() {
            let pixel = image.pixel(x, y).expect("inside the image");
            let color: Rgba = pixel.try_into().expect("four channels");
            let value = options.matrix.value(usize::from(x), usize::from(y));
            bytes.push(dither_pixel(color, value, options, matcher, palette));
        }
    }
    Image::from_bytes(image.width(), image.height(), Depth::Indexed, bytes)
}

/// `OrderedDither::ditherRgbPixelToIndex`. LibreSprite compares
/// `64 * d / max` with an 8x8 Bayer threshold; other matrices scale their
/// threshold to the same 0 to 64 range, and the factor scales the ratio.
fn dither_pixel(
    color: Rgba,
    value: u16,
    options: &DitheringOptions,
    matcher: &mut Matcher,
    palette: &[PaletteEntry],
) -> u8 {
    let original = color.map(i32::from);
    let nearest1 = matcher.map_color(color);
    let rgb1 = entry_color(palette, nearest1);
    // The color with the same error on the other side.
    let mirrored: [i32; 4] = std::array::from_fn(|c| 2 * original[c] - rgb1[c]);
    let nearest2 = matcher.map_color(mirrored.map(|channel| channel.clamp(0, 255) as u8));
    if nearest1 == nearest2 {
        return nearest1;
    }
    let rgb2 = entry_color(palette, nearest2);
    let d = color_distance(rgb1, original);
    let max = color_distance(rgb1, rgb2);
    if max == 0 {
        return nearest1;
    }
    let ratio = i64::from(64 * d / max);
    let levels = i64::from(options.matrix.max) + 1;
    if ratio * i64::from(options.factor) * levels > i64::from(value) * 64 * 100 {
        nearest2
    } else {
        nearest1
    }
}

/// Ordered dithering by two-color mixing. Each color is projected on the
/// segment from its closest entry to the entry that leaves the smallest
/// weighted error, which gives the share `t` of that second entry. A pixel
/// takes the second entry when `t * factor` passes the matrix threshold
/// `(value + 0.5) / (max + 1)`. Transparent pixels become `new_mask`.
fn dither_ordered(
    image: &Image,
    palette: &[PaletteEntry],
    mask: Option<u8>,
    matcher: &mut Matcher,
    options: &DitheringOptions,
    new_mask: u8,
) -> Result<Image> {
    let mut mixes = HashMap::new();
    let levels = 2 * (i128::from(options.matrix.max) + 1);
    let factor = i128::from(options.factor);
    let mut bytes = Vec::with_capacity(usize::from(image.width()) * usize::from(image.height()));
    for y in 0..image.height() {
        for x in 0..image.width() {
            let pixel = image.pixel(x, y).expect("inside the image");
            let color: Rgba = pixel.try_into().expect("four channels");
            if color[3] == 0 {
                bytes.push(new_mask);
                continue;
            }
            let first = matcher.map_color(color);
            let mix = *mixes
                .entry(color)
                .or_insert_with(|| best_mix(color, first, palette, mask));
            let index = match mix {
                Some(Mix {
                    second,
                    share,
                    whole,
                }) => {
                    let value = i128::from(options.matrix.value(usize::from(x), usize::from(y)));
                    if share * factor * levels > whole * 100 * (2 * value + 1) {
                        second
                    } else {
                        first
                    }
                }
                None => first,
            };
            bytes.push(index);
        }
    }
    Image::from_bytes(image.width(), image.height(), Depth::Indexed, bytes)
}

/// The weights of `color_distance`.
const WEIGHTS: [i128; 4] = [21, 71, 7, 1];

/// The second entry of a two-color mix and its share `share / whole`.
#[derive(Clone, Copy, Debug)]
struct Mix {
    second: u8,
    share: i128,
    whole: i128,
}

/// The entry that, mixed with `first`, comes closest to `color`. Ties keep
/// the closer entry, then the lower index. `None` when no mix improves on
/// `first` alone.
fn best_mix(color: Rgba, first: u8, palette: &[PaletteEntry], mask: Option<u8>) -> Option<Mix> {
    let base = entry_color(palette, first).map(i128::from);
    let offset: [i128; 4] = std::array::from_fn(|c| i128::from(color[c]) - base[c]);
    // The weighted error of `first + share / whole * step`, times `whole` squared.
    let mut best: Option<(Mix, i128)> = None;
    for (index, entry) in palette.iter().take(256).enumerate() {
        let index = index as u8;
        if index == first || Some(index) == mask {
            continue;
        }
        let step: [i128; 4] = std::array::from_fn(|c| i128::from(entry.color[c]) - base[c]);
        let whole: i128 = (0..4).map(|c| WEIGHTS[c] * step[c] * step[c]).sum();
        let share: i128 = (0..4).map(|c| WEIGHTS[c] * offset[c] * step[c]).sum();
        if whole == 0 || share <= 0 {
            continue;
        }
        let share = share.min(whole);
        let error: i128 = (0..4)
            .map(|c| {
                let residual = offset[c] * whole - share * step[c];
                WEIGHTS[c] * residual * residual
            })
            .sum();
        let better = best.is_none_or(|(mix, lowest)| {
            // error / whole squared against lowest / mix.whole squared, then the length.
            let (this, that) = (error * mix.whole * mix.whole, lowest * whole * whole);
            this < that || (this == that && whole < mix.whole)
        });
        if better {
            best = Some((
                Mix {
                    second: index,
                    share,
                    whole,
                },
                error,
            ));
        }
    }
    best.map(|(mix, _)| mix)
}

/// Floyd-Steinberg error diffusion from left to right and top to bottom.
/// The color error of each pixel, scaled by `factor` percent, goes 7/16 to
/// the right, 3/16 down left, 5/16 down and 1/16 down right. Alpha is kept,
/// and transparent pixels become `new_mask` without taking or giving error.
fn diffuse_error(
    image: &Image,
    palette: &[PaletteEntry],
    matcher: &mut Matcher,
    factor: u8,
    new_mask: u8,
) -> Result<Image> {
    // Errors in 1/1600 steps, with a column of padding on each side.
    const UNIT: i32 = 1600;
    let width = usize::from(image.width());
    let mut current = vec![[0i32; 3]; width + 2];
    let mut next = vec![[0i32; 3]; width + 2];
    let mut bytes = Vec::with_capacity(width * usize::from(image.height()));
    for y in 0..image.height() {
        for x in 0..image.width() {
            let pixel = image.pixel(x, y).expect("inside the image");
            let color: Rgba = pixel.try_into().expect("four channels");
            let column = usize::from(x) + 1;
            if color[3] == 0 {
                bytes.push(new_mask);
                continue;
            }
            let carried = current[column];
            let adjusted: [i32; 3] = std::array::from_fn(|c| {
                let error = (carried[c] + UNIT / 2).div_euclid(UNIT);
                (i32::from(color[c]) + error).clamp(0, 255)
            });
            let index = matcher.map_color([
                adjusted[0] as u8,
                adjusted[1] as u8,
                adjusted[2] as u8,
                color[3],
            ]);
            let chosen = entry_color(palette, index);
            bytes.push(index);
            for c in 0..3 {
                let error = (adjusted[c] - chosen[c]) * i32::from(factor);
                current[column + 1][c] += error * 7;
                next[column - 1][c] += error * 3;
                next[column][c] += error * 5;
                next[column + 1][c] += error;
            }
        }
        std::mem::swap(&mut current, &mut next);
        next.fill([0; 3]);
    }
    Image::from_bytes(image.width(), image.height(), Depth::Indexed, bytes)
}

/// `OrderedDither::colorDistance`, weighted like `rgba_luma`.
fn color_distance(a: [i32; 4], b: [i32; 4]) -> i32 {
    let square = |c: usize| (a[c] - b[c]) * (a[c] - b[c]);
    square(0) * 21 + square(1) * 71 + square(2) * 7 + square(3)
}

/// `Palette::createGrayscale`.
pub fn grayscale_palette() -> Vec<PaletteEntry> {
    (0..=255)
        .map(|value| PaletteEntry {
            color: [value, value, value, 255],
            name: None,
        })
        .collect()
}

impl Sprite {
    /// Converts every cel to `depth`, like LibreSprite's `cmd::SetPixelFormat`.
    /// Each cel uses the palette of its frame. Indexed results set every cel
    /// to full opacity, and grayscale results replace all palettes with one
    /// grayscale palette at frame 0. Returns `false` when the sprite already
    /// has `depth`.
    pub fn set_color_mode(&mut self, depth: Depth, dithering: Dithering) -> Result<bool> {
        self.set_color_mode_with(depth, &dithering.into())
    }

    /// [`Sprite::set_color_mode`] with every option of
    /// [`convert_pixel_format_with`].
    pub fn set_color_mode_with(
        &mut self,
        depth: Depth,
        options: &ColorModeOptions,
    ) -> Result<bool> {
        if depth == self.depth {
            return Ok(false);
        }
        // Like `Sprite::rgbMap`, which has no mask once there is a
        // background layer.
        let has_background = self.layers.iter().any(Layer::background);
        let mask = (!has_background).then_some(self.transparent);
        let mut images = Vec::new();
        for (index, frame) in self.frames.iter().enumerate() {
            let number = u16::try_from(index).map_err(|_| Error::Invalid("too many frames"))?;
            let palette = self.palette(number);
            for (&layer, cel) in &frame.cels {
                let CelData::Pixels(image) = &cel.data else {
                    continue;
                };
                if depth == Depth::Indexed && palette.is_empty() {
                    return Err(Error::Invalid("indexed color needs a palette"));
                }
                let source = IndexedPalette {
                    palette,
                    transparent: self.transparent,
                    background: self.layer(layer).is_some_and(Layer::background),
                };
                let image = convert_pixel_format_with(
                    image,
                    source,
                    depth,
                    options,
                    mask,
                    self.transparent,
                )?;
                images.push((index, layer, image));
            }
        }
        let tile_palette = self.palette(0);
        let tile_source = IndexedPalette {
            palette: tile_palette,
            transparent: self.transparent,
            background: false,
        };
        let mut converted_tilesets = Vec::with_capacity(self.tilesets.len());
        for tileset in &self.tilesets {
            let mut converted_tiles = Vec::with_capacity(tileset.tiles().len());
            for tile in tileset.tiles() {
                let image = match tile.image() {
                    Some(image) => {
                        if depth == Depth::Indexed && tile_palette.is_empty() {
                            return Err(Error::Invalid("indexed color needs a palette"));
                        }
                        Some(convert_pixel_format_with(
                            image,
                            tile_source,
                            depth,
                            options,
                            Some(self.transparent),
                            self.transparent,
                        )?)
                    }
                    None => None,
                };
                converted_tiles.push(image);
            }
            converted_tilesets.push(converted_tiles);
        }
        for (index, layer, image) in images {
            if let Some(cel) = self.frames[index].cels.get_mut(&layer) {
                cel.data = CelData::Pixels(image);
            }
        }
        for (tileset, tile_images) in self.tilesets.iter_mut().zip(converted_tilesets) {
            tileset.replace_converted_images(depth, tile_images)?;
        }
        match depth {
            Depth::Indexed => {
                for cel in self
                    .frames
                    .iter_mut()
                    .flat_map(|frame| frame.cels.values_mut())
                {
                    cel.opacity = 255;
                }
            }
            Depth::Grayscale => self.palettes = BTreeMap::from([(0, grayscale_palette())]),
            Depth::Rgba => {}
        }
        self.depth = depth;
        Ok(true)
    }

    /// LibreSprite's `create_palette_from_sprite`: a palette of at most
    /// `colors` entries for the rendered `frames`. Unless the only layer is a
    /// background layer, the transparent index is kept as opaque black.
    pub fn create_palette(
        &self,
        frames: RangeInclusive<u16>,
        colors: usize,
        with_alpha: bool,
    ) -> Result<Vec<Rgba>> {
        let mut optimizer = PaletteOptimizer::new();
        for frame in frames {
            optimizer.feed_image(&self.render(frame, None, false)?, with_alpha);
        }
        let only_background = self.layers.first().is_some_and(Layer::background)
            && self
                .layers
                .iter()
                .filter(|layer| layer.level() == 0)
                .count()
                == 1;
        let mask = (!only_background).then_some(self.transparent);
        Ok(optimizer.calculate(colors, mask))
    }
}

const R_BITS: usize = 5;
const G_BITS: usize = 6;
const B_BITS: usize = 5;
const A_BITS: usize = 5;
const BITS: [usize; 4] = [R_BITS, G_BITS, B_BITS, A_BITS];
const SHIFTS: [usize; 4] = [0, R_BITS, R_BITS + G_BITS, R_BITS + G_BITS + B_BITS];

/// LibreSprite's `PaletteOptimizer` with its `ColorHistogram<5, 6, 5, 5>`.
#[derive(Clone, Debug)]
pub struct PaletteOptimizer {
    histogram: Vec<u64>,
    /// The first 256 different colors, in the order they came.
    exact: Vec<Rgba>,
    seen: HashSet<Rgba>,
    use_exact: bool,
}

impl Default for PaletteOptimizer {
    fn default() -> Self {
        Self::new()
    }
}

impl PaletteOptimizer {
    pub fn new() -> Self {
        Self {
            histogram: vec![0; 1 << (R_BITS + G_BITS + B_BITS + A_BITS)],
            exact: Vec::new(),
            seen: HashSet::new(),
            use_exact: true,
        }
    }

    /// Adds the visible pixels of an RGBA or grayscale image. Without
    /// `with_alpha` they count as opaque. LibreSprite never feeds indexed
    /// images, which are ignored.
    pub fn feed_image(&mut self, image: &Image, with_alpha: bool) {
        let opaque = |alpha: u8| if with_alpha { alpha } else { 255 };
        for y in 0..image.height() {
            for x in 0..image.width() {
                let pixel = image.pixel(x, y).expect("inside the image");
                match image.depth() {
                    Depth::Rgba if pixel[3] > 0 => {
                        self.feed_color([pixel[0], pixel[1], pixel[2], opaque(pixel[3])]);
                    }
                    Depth::Grayscale if pixel[1] > 0 => {
                        self.feed_color([pixel[0], pixel[0], pixel[0], opaque(pixel[1])]);
                    }
                    _ => {}
                }
            }
        }
    }

    /// `ColorHistogram::addSamples` with one sample.
    pub fn feed_color(&mut self, color: Rgba) {
        let index = (0..4)
            .map(|c| usize::from(color[c] >> (8 - BITS[c])) << SHIFTS[c])
            .sum::<usize>();
        self.histogram[index] = self.histogram[index].saturating_add(1);
        if self.use_exact && !self.seen.contains(&color) {
            if self.exact.len() < 256 {
                self.exact.push(color);
                self.seen.insert(color);
            } else {
                self.use_exact = false;
            }
        }
    }

    /// `PaletteOptimizer::calculate` on a new palette of `size` entries. With
    /// a `mask` inside the palette, one entry less is optimized and the mask
    /// entry becomes opaque black, remapped like LibreSprite does.
    pub fn calculate(&self, size: usize, mask: Option<u8>) -> Vec<Rgba> {
        let mut palette = vec![BLACK; size];
        let mask = mask
            .map(usize::from)
            .filter(|&mask| size > 1 && mask < size);
        if mask.is_some() {
            palette.truncate(size - 1);
        }
        let used = self.create_optimized_palette(&mut palette);
        let Some(mask) = mask else {
            palette.resize(used.max(1), BLACK);
            return palette;
        };
        palette.resize(used + 1, BLACK);
        // `Remap` starts with every entry at 0, so the last entry lands on 0.
        let mut remap = vec![0; palette.len()];
        for (i, to) in remap.iter_mut().enumerate().take(used) {
            *to = i + usize::from(i >= mask);
        }
        let original = palette.clone();
        for (i, &to) in remap.iter().enumerate() {
            palette[to] = original[i];
        }
        if mask < palette.len() {
            palette[mask] = BLACK;
        }
        palette
    }

    /// `ColorHistogram::createOptimizedPalette`.
    fn create_optimized_palette(&self, palette: &mut [Rgba]) -> usize {
        let colors = if self.use_exact && self.exact.len() <= palette.len() {
            self.exact.clone()
        } else {
            median_cut(&self.histogram, palette.len())
        };
        palette[..colors.len()].copy_from_slice(&colors);
        colors.len()
    }
}

/// Histogram cells from `lo` to `hi`, inclusive, for each channel.
type Bounds = ([usize; 4], [usize; 4]);

fn cells(histogram: &[u64], (lo, hi): Bounds) -> impl Iterator<Item = u64> + '_ {
    (lo[3]..=hi[3]).flat_map(move |a| {
        (lo[2]..=hi[2]).flat_map(move |b| {
            (lo[1]..=hi[1]).flat_map(move |g| {
                let base = (g << SHIFTS[1]) | (b << SHIFTS[2]) | (a << SHIFTS[3]);
                histogram[base + lo[0]..=base + hi[0]].iter().copied()
            })
        })
    })
}

fn plane(bounds: Bounds, axis: usize, at: usize) -> Bounds {
    let (mut lo, mut hi) = bounds;
    lo[axis] = at;
    hi[axis] = at;
    (lo, hi)
}

/// A box of `median_cut`.
#[derive(Clone, Copy, Debug)]
struct CutBox {
    lo: [usize; 4],
    hi: [usize; 4],
    points: u64,
    volume: usize,
}

impl CutBox {
    fn new(lo: [usize; 4], hi: [usize; 4]) -> Self {
        let volume = (0..4).map(|c| hi[c] - lo[c] + 1).product();
        Self {
            lo,
            hi,
            points: 0,
            volume,
        }
    }

    fn bounds(&self) -> Bounds {
        (self.lo, self.hi)
    }

    /// `Box::shrink`: moves each side in to the first plane with points.
    fn shrink(&mut self, histogram: &[u64]) {
        for axis in 0..4 {
            let filled = |this: &Self, at| {
                cells(histogram, plane(this.bounds(), axis, at)).any(|count| count > 0)
            };
            while self.lo[axis] < self.hi[axis] && !filled(self, self.lo[axis]) {
                self.lo[axis] += 1;
            }
            while self.hi[axis] > self.lo[axis] && !filled(self, self.hi[axis]) {
                self.hi[axis] -= 1;
            }
        }
        self.points = cells(histogram, self.bounds()).sum();
        *self = Self {
            points: self.points,
            ..Self::new(self.lo, self.hi)
        };
    }

    /// `Box::split` along the largest side, preferring red, green, blue,
    /// then alpha.
    fn split(&self, histogram: &[u64], boxes: &mut BoxQueue) -> bool {
        let size: [usize; 4] = std::array::from_fn(|c| self.hi[c] - self.lo[c]);
        let axis = (0..3)
            .find(|&axis| size.iter().all(|&other| size[axis] >= other))
            .unwrap_or(3);
        self.split_along(histogram, boxes, axis)
    }

    /// `Box::splitAlongAxis`: splits where the points on both sides are
    /// closest to equal.
    fn split_along(&self, histogram: &[u64], boxes: &mut BoxQueue, axis: usize) -> bool {
        let mut points1: u64 = 0;
        let mut points2 = self.points;
        for at in self.lo[axis]..=self.hi[axis] {
            let plane_points: u64 = cells(histogram, plane(self.bounds(), axis, at)).sum();
            points1 += plane_points;
            points2 -= plane_points;
            if points1 > points2 {
                let (end, first, second) = if points2 > 0 {
                    (at, points1, points2)
                } else if points1 - plane_points > 0 {
                    (at - 1, points1 - plane_points, points2 + plane_points)
                } else {
                    return false;
                };
                let mut hi = self.hi;
                hi[axis] = end;
                let mut lo = self.lo;
                lo[axis] = end + 1;
                boxes.push(CutBox {
                    points: first,
                    ..CutBox::new(self.lo, hi)
                });
                boxes.push(CutBox {
                    points: second,
                    ..CutBox::new(lo, self.hi)
                });
                return true;
            }
        }
        false
    }

    /// `Box::meanColor`.
    fn mean_color(&self, histogram: &[u64]) -> Rgba {
        let mut sums = [0u64; 4];
        let mut count = 0u64;
        for a in self.lo[3]..=self.hi[3] {
            for b in self.lo[2]..=self.hi[2] {
                for g in self.lo[1]..=self.hi[1] {
                    for r in self.lo[0]..=self.hi[0] {
                        let index = r | (g << SHIFTS[1]) | (b << SHIFTS[2]) | (a << SHIFTS[3]);
                        let samples = histogram[index];
                        for (sum, value) in sums.iter_mut().zip([r, g, b, a]) {
                            *sum += samples * value as u64;
                        }
                        count += samples;
                    }
                }
            }
        }
        if count == 0 {
            return BLACK;
        }
        std::array::from_fn(|c| (255 * (sums[c] / count) / ((1 << BITS[c]) - 1)) as u8)
    }
}

/// `std::priority_queue<Box>` ordered by volume, with libstdc++'s heap steps
/// so that boxes of equal volume come out in the same order.
#[derive(Default)]
struct BoxQueue(Vec<CutBox>);

impl BoxQueue {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn push(&mut self, item: CutBox) {
        self.0.push(item);
        let hole = self.0.len() - 1;
        self.sift_up(hole, 0, item);
    }

    /// `std::__push_heap`.
    fn sift_up(&mut self, mut hole: usize, top: usize, item: CutBox) {
        while hole > top {
            let parent = (hole - 1) / 2;
            if self.0[parent].volume >= item.volume {
                break;
            }
            self.0[hole] = self.0[parent];
            hole = parent;
        }
        self.0[hole] = item;
    }

    /// `std::pop_heap` and `pop_back`, returning the old top.
    fn pop(&mut self) -> Option<CutBox> {
        let len = self.0.len();
        if len <= 1 {
            return self.0.pop();
        }
        let last = self.0[len - 1];
        let top = std::mem::replace(&mut self.0[0], last);
        self.0[len - 1] = top;
        // `std::__adjust_heap` over the first `len - 1` entries.
        let len = len - 1;
        let mut hole = 0;
        let mut child = 0;
        while child < (len - 1) / 2 {
            child = 2 * (child + 1);
            if self.0[child].volume < self.0[child - 1].volume {
                child -= 1;
            }
            self.0[hole] = self.0[child];
            hole = child;
        }
        if len.is_multiple_of(2) && child == (len - 2) / 2 {
            child = 2 * (child + 1);
            self.0[hole] = self.0[child - 1];
            hole = child - 1;
        }
        self.sift_up(hole, 0, last);
        self.0.pop()
    }
}

/// `median_cut` from Heckbert's "Color image quantization for frame buffer
/// display" (1982), as LibreSprite implements it.
fn median_cut(histogram: &[u64], max_boxes: usize) -> Vec<Rgba> {
    let mut boxes = BoxQueue::default();
    boxes.push(CutBox::new([0; 4], BITS.map(|bits| (1 << bits) - 1)));
    let mut result = Vec::new();
    while boxes.len() > 0 && boxes.len() < max_boxes {
        let mut cut = boxes.pop().expect("a box in the queue");
        cut.shrink(histogram);
        if !cut.split(histogram, &mut boxes) {
            if result.len() < max_boxes {
                result.push(cut.mean_color(histogram));
            } else {
                return result;
            }
        }
    }
    while result.len() < max_boxes {
        let Some(cut) = boxes.pop() else {
            break;
        };
        result.push(cut.mean_color(histogram));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// libstdc++ pops boxes of equal volume in this order, worked by hand
    /// from `std::__adjust_heap` and `std::__push_heap`.
    #[test]
    fn equal_boxes_leave_the_queue_in_libstdcxx_order() {
        let mut queue = BoxQueue::default();
        for points in 1..=5 {
            queue.push(CutBox {
                points,
                ..CutBox::new([0; 4], [0; 4])
            });
        }
        let order: Vec<u64> = std::iter::from_fn(|| queue.pop().map(|cut| cut.points)).collect();
        assert_eq!(order, [1, 3, 5, 2, 4]);
    }

    #[test]
    fn larger_boxes_leave_the_queue_first() {
        let mut queue = BoxQueue::default();
        for size in [1, 4, 2, 3] {
            queue.push(CutBox::new([0; 4], [size, 0, 0, 0]));
        }
        let order: Vec<usize> = std::iter::from_fn(|| queue.pop().map(|cut| cut.volume)).collect();
        assert_eq!(order, [5, 4, 3, 2]);
    }
}
