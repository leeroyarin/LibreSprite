// SPDX-License-Identifier: GPL-2.0-only

//! Color mode changes with dithering and palettes made from a sprite, ported
//! from LibreSprite's `src/render/quantization.cpp`,
//! `src/render/ordered_dither.h`, `src/render/color_histogram.h`,
//! `src/render/median_cut.h` and `src/app/cmd/set_pixel_format.cpp`.

use std::collections::{BTreeMap, HashSet};
use std::ops::RangeInclusive;

use crate::convert::{IndexedPalette, convert};
use crate::ink::RgbMap;
use crate::{CelData, Depth, Error, Image, Layer, PaletteEntry, Result, Rgba, Sprite};

const BLACK: Rgba = [0, 0, 0, 255];

/// LibreSprite's `DitheringMethod`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dithering {
    #[default]
    None,
    /// An 8x8 Bayer matrix, used for RGB images converted to indexed.
    Ordered,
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
    let mut rgbmap = RgbMap::new(palette.palette, mask);
    if image.depth() == Depth::Rgba && depth == Depth::Indexed && dithering == Dithering::Ordered {
        return dither_to_indexed(image, palette.palette, &mut rgbmap);
    }
    convert(image, palette, depth, Some(&mut rgbmap), new_mask)
}

/// `OrderedDither::ditherRgbImageToIndexed` with an 8x8 Bayer matrix and no
/// transparent index, as `convert_pixel_format` uses it. The matrix follows
/// image coordinates, not canvas coordinates.
fn dither_to_indexed(
    image: &Image,
    palette: &[PaletteEntry],
    rgbmap: &mut RgbMap,
) -> Result<Image> {
    let matrix = bayer_matrix::<8>();
    let mut bytes = Vec::with_capacity(usize::from(image.width()) * usize::from(image.height()));
    for y in 0..image.height() {
        for x in 0..image.width() {
            let pixel = image.pixel(x, y).expect("inside the image");
            let color: Rgba = pixel.try_into().expect("four channels");
            let threshold = i32::from(matrix[usize::from(x) % 8][usize::from(y) % 8]);
            bytes.push(dither_pixel(color, threshold, rgbmap, palette));
        }
    }
    Image::from_bytes(image.width(), image.height(), Depth::Indexed, bytes)
}

/// `OrderedDither::ditherRgbPixelToIndex`.
fn dither_pixel(color: Rgba, threshold: i32, rgbmap: &mut RgbMap, palette: &[PaletteEntry]) -> u8 {
    let entry = |index: u8| {
        palette
            .get(usize::from(index))
            .map_or([0; 4], |entry| entry.color)
            .map(i32::from)
    };
    let original = color.map(i32::from);
    let nearest1 = rgbmap.map_color(color);
    let rgb1 = entry(nearest1);
    // The color with the same error on the other side.
    let mirrored: [i32; 4] = std::array::from_fn(|c| 2 * original[c] - rgb1[c]);
    let nearest2 = rgbmap.map_color(mirrored.map(|channel| channel.clamp(0, 255) as u8));
    if nearest1 == nearest2 {
        return nearest1;
    }
    let rgb2 = entry(nearest2);
    let d = color_distance(rgb1, original);
    let max = color_distance(rgb1, rgb2);
    if max == 0 {
        return nearest1;
    }
    if 64 * d / max > threshold {
        nearest2
    } else {
        nearest1
    }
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
                let image =
                    convert_pixel_format(image, source, depth, dithering, mask, self.transparent)?;
                images.push((index, layer, image));
            }
        }
        for (index, layer, image) in images {
            if let Some(cel) = self.frames[index].cels.get_mut(&layer) {
                cel.data = CelData::Pixels(image);
            }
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
