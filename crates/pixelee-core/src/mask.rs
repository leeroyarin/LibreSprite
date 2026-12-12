// SPDX-License-Identifier: GPL-2.0-only

//! Selections, ported from LibreSprite's `doc::Mask` and the selection
//! commands that build masks.

use crate::brush::ellipse_fill;
use crate::{BrushType, Depth, Image, Rect};
use std::sync::Arc;

/// Selected canvas pixels, like LibreSprite's `doc::Mask`. The bitmap always
/// fits its selected pixels tightly, so equal selections compare equal.
/// Clones share the bitmap, so undo steps that keep the selection cost no
/// memory for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mask {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    /// Rows of `stride` words. Bit `u % 64` of word `u / 64` is pixel `x + u`.
    bits: Arc<Vec<u64>>,
}

/// How a new shape changes the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionMode {
    /// The shape becomes the selection.
    #[default]
    Replace,
    Add,
    Subtract,
    /// Keeps only the pixels in both the selection and the shape.
    Intersect,
}

/// How [`Mask::modify`] changes the selection edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modification {
    /// Keeps only the inner edge, `radius` pixels wide.
    Border,
    Expand,
    Contract,
}

/// The selection of a document: the mask, and whether it is shown. A
/// deselected mask stays here, hidden, so it can be selected again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub mask: Mask,
    pub visible: bool,
}

impl Selection {
    /// The mask while it is shown and not empty, like LibreSprite's
    /// `Document::isMaskVisible`.
    pub fn active(&self) -> Option<&Mask> {
        (self.visible && !self.mask.is_empty()).then_some(&self.mask)
    }
}

/// Sets (`on`) or clears bits `first..=last` of a bit row.
fn fill_bits(words: &mut [u64], first: usize, last: usize, on: bool) {
    let (first_word, last_word) = (first / 64, last / 64);
    for (index, word) in words
        .iter_mut()
        .enumerate()
        .take(last_word + 1)
        .skip(first_word)
    {
        let low = if index == first_word { first % 64 } else { 0 };
        let high = if index == last_word { last % 64 } else { 63 };
        let bits = (u64::MAX >> (63 - high)) & (u64::MAX << low);
        if on {
            *word |= bits;
        } else {
            *word &= !bits;
        }
    }
}

/// Calls `run(first, last)` for each run of set bits in the first `width`
/// bits of a row. Bits past `width` must be clear.
fn row_runs(words: &[u64], width: usize, mut run: impl FnMut(usize, usize)) {
    let mut u = 0;
    while u < width {
        let shifted = words[u / 64] >> (u % 64);
        if shifted == 0 {
            u = (u / 64 + 1) * 64;
            continue;
        }
        let first = u + shifted.trailing_zeros() as usize;
        let mut end = first;
        while end < width {
            let ones = (words[end / 64] >> (end % 64)).trailing_ones() as usize;
            end += ones;
            if ones == 0 || !end.is_multiple_of(64) {
                break;
            }
        }
        run(first, end.min(width) - 1);
        u = end;
    }
}

/// A bitmap that is being built; `finish` shrinks it into a mask.
struct Grid {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    stride: usize,
    bits: Vec<u64>,
}

impl Grid {
    fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        let stride = (width as usize).div_ceil(64);
        Self {
            x,
            y,
            width,
            height,
            stride,
            bits: vec![0; stride * height as usize],
        }
    }

    fn covering(area: Area) -> Self {
        Self::new(area.x1, area.y1, area.width(), area.height())
    }

    /// Sets or clears pixels `x1..=x2` of row `y`, clipped to the grid.
    fn fill(&mut self, x1: i32, y: i32, x2: i32, on: bool) {
        let v = i64::from(y) - i64::from(self.y);
        if !(0..i64::from(self.height)).contains(&v) {
            return;
        }
        let first = (i64::from(x1) - i64::from(self.x)).max(0);
        let last = (i64::from(x2) - i64::from(self.x)).min(i64::from(self.width) - 1);
        if first > last {
            return;
        }
        let row = v as usize * self.stride;
        fill_bits(
            &mut self.bits[row..row + self.stride],
            first as usize,
            last as usize,
            on,
        );
    }

    fn span(&mut self, x1: i32, y: i32, x2: i32) {
        self.fill(x1, y, x2, true);
    }

    fn set(&mut self, x: i32, y: i32) {
        self.fill(x, y, x, true);
    }

    fn row(&self, v: usize) -> &[u64] {
        &self.bits[v * self.stride..][..self.stride]
    }

    /// Combines the bits of a grid with the same geometry word by word.
    fn merge(mut self, other: &Grid, op: impl Fn(u64, u64) -> u64) -> Self {
        for (word, other) in self.bits.iter_mut().zip(&other.bits) {
            *word = op(*word, *other);
        }
        self
    }

    /// Shrinks the bitmap to its selected pixels, like `Mask::shrink`.
    fn finish(self) -> Mask {
        let height = self.height as usize;
        let filled = |v: usize| self.row(v).iter().any(|&word| word != 0);
        let Some(top) = (0..height).find(|&v| filled(v)) else {
            return Mask::default();
        };
        let bottom = (0..height).rev().find(|&v| filled(v)).unwrap_or(top);
        let (mut left, mut right) = (usize::MAX, 0);
        for v in top..=bottom {
            let row = self.row(v);
            if let Some(index) = row.iter().position(|&word| word != 0) {
                left = left.min(index * 64 + row[index].trailing_zeros() as usize);
            }
            if let Some(index) = row.iter().rposition(|&word| word != 0) {
                right = right.max(index * 64 + 63 - row[index].leading_zeros() as usize);
            }
        }
        let mut grid = Grid::new(
            self.x + left as i32,
            self.y + top as i32,
            (right - left + 1) as u32,
            (bottom - top + 1) as u32,
        );
        for v in top..=bottom {
            let row = &mut grid.bits[(v - top) * grid.stride..][..grid.stride];
            row_runs(self.row(v), self.width as usize, |first, last| {
                fill_bits(row, first - left, last - left, true)
            });
        }
        Mask {
            x: grid.x,
            y: grid.y,
            width: grid.width,
            height: grid.height,
            bits: Arc::new(grid.bits),
        }
    }
}

/// An inclusive pixel area that may be empty.
#[derive(Clone, Copy)]
struct Area {
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
}

impl Area {
    fn of(rect: Rect) -> Self {
        Self {
            x1: rect.x,
            y1: rect.y,
            x2: rect.x + i32::from(rect.w) - 1,
            y2: rect.y + i32::from(rect.h) - 1,
        }
    }

    fn empty(self) -> bool {
        self.x1 > self.x2 || self.y1 > self.y2
    }

    fn width(self) -> u32 {
        (i64::from(self.x2) - i64::from(self.x1) + 1).max(0) as u32
    }

    fn height(self) -> u32 {
        (i64::from(self.y2) - i64::from(self.y1) + 1).max(0) as u32
    }

    fn union(self, other: Self) -> Self {
        match (self.empty(), other.empty()) {
            (true, _) => other,
            (_, true) => self,
            _ => Self {
                x1: self.x1.min(other.x1),
                y1: self.y1.min(other.y1),
                x2: self.x2.max(other.x2),
                y2: self.y2.max(other.y2),
            },
        }
    }

    fn intersection(self, other: Self) -> Self {
        Self {
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
            x2: self.x2.min(other.x2),
            y2: self.y2.min(other.y2),
        }
    }

    fn grow(self, by: i32) -> Self {
        Self {
            x1: self.x1 - by,
            y1: self.y1 - by,
            x2: self.x2 + by,
            y2: self.y2 + by,
        }
    }
}

impl Mask {
    /// Selects every pixel of `rect`, like `Mask::replace`.
    pub fn from_rect(rect: Rect) -> Self {
        let area = Area::of(rect);
        if area.empty() {
            return Self::default();
        }
        let mut grid = Grid::covering(area);
        for y in area.y1..=area.y2 {
            grid.span(area.x1, y, area.x2);
        }
        grid.finish()
    }

    /// Selects runs of pixels given as `(x1, y, x2)`, both ends included.
    pub fn from_spans(spans: &[(i32, i32, i32)]) -> Self {
        let mut area = Area {
            x1: 0,
            y1: 0,
            x2: -1,
            y2: -1,
        };
        for &(x1, y, x2) in spans {
            let run = Area {
                x1: x1.min(x2),
                y1: y,
                x2: x1.max(x2),
                y2: y,
            };
            area = area.union(run);
        }
        if area.empty() {
            return Self::default();
        }
        let mut grid = Grid::covering(area);
        for &(x1, y, x2) in spans {
            grid.span(x1.min(x2), y, x1.max(x2));
        }
        grid.finish()
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0
    }

    /// The smallest rectangle around the selected pixels.
    pub fn bounds(&self) -> Option<Rect> {
        (!self.is_empty()).then(|| Rect {
            x: self.x,
            y: self.y,
            w: u16::try_from(self.width).unwrap_or(u16::MAX),
            h: u16::try_from(self.height).unwrap_or(u16::MAX),
        })
    }

    fn area(&self) -> Area {
        Area {
            x1: self.x,
            y1: self.y,
            x2: self.x + self.width as i32 - 1,
            y2: self.y + self.height as i32 - 1,
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        let u = i64::from(x) - i64::from(self.x);
        let v = i64::from(y) - i64::from(self.y);
        if !(0..i64::from(self.width)).contains(&u) || !(0..i64::from(self.height)).contains(&v) {
            return false;
        }
        let stride = (self.width as usize).div_ceil(64);
        let (u, v) = (u as usize, v as usize);
        self.bits[v * stride + u / 64] >> (u % 64) & 1 != 0
    }

    /// Calls `span(x1, y, x2)` for each run of selected pixels, row by row.
    fn for_each_span(&self, mut span: impl FnMut(i32, i32, i32)) {
        let stride = (self.width as usize).div_ceil(64);
        for v in 0..self.height as usize {
            let y = self.y + v as i32;
            row_runs(
                &self.bits[v * stride..][..stride],
                self.width as usize,
                |first, last| span(self.x + first as i32, y, self.x + last as i32),
            );
        }
    }

    /// Runs of selected pixels as `(x1, y, x2)`, row by row.
    pub fn spans(&self) -> Vec<(i32, i32, i32)> {
        let mut spans = Vec::new();
        self.for_each_span(|x1, y, x2| spans.push((x1, y, x2)));
        spans
    }

    /// The selected pixels inside `area` as a grid covering `area`.
    fn raster(&self, area: Area) -> Grid {
        let mut grid = Grid::covering(area);
        self.for_each_span(|x1, y, x2| grid.span(x1, y, x2));
        grid
    }

    /// Selects the pixels of `area` for which `selected` is true.
    fn build(area: Area, selected: impl Fn(i32, i32) -> bool) -> Self {
        if area.empty() {
            return Self::default();
        }
        let mut grid = Grid::covering(area);
        for y in area.y1..=area.y2 {
            for x in area.x1..=area.x2 {
                if selected(x, y) {
                    grid.set(x, y);
                }
            }
        }
        grid.finish()
    }

    /// Combines this mask and `other` over `area` word by word.
    fn merge(&self, other: &Mask, area: Area, op: impl Fn(u64, u64) -> u64) -> Self {
        if area.empty() {
            return Self::default();
        }
        self.raster(area).merge(&other.raster(area), op).finish()
    }

    /// Changes this selection with `shape` as a selection tool does.
    pub fn combine(&self, shape: &Mask, mode: SelectionMode) -> Self {
        match mode {
            SelectionMode::Replace => shape.clone(),
            SelectionMode::Add => self.union(shape),
            SelectionMode::Subtract => self.subtract(shape),
            SelectionMode::Intersect => self.intersect(shape),
        }
    }

    pub fn union(&self, other: &Mask) -> Self {
        let area = self.area().union(other.area());
        self.merge(other, area, |a, b| a | b)
    }

    pub fn subtract(&self, other: &Mask) -> Self {
        self.merge(other, self.area(), |a, b| a & !b)
    }

    pub fn intersect(&self, other: &Mask) -> Self {
        let area = self.area().intersection(other.area());
        self.merge(other, area, |a, b| a & b)
    }

    /// Keeps the pixels inside `rect`, like `Mask::intersect`.
    pub fn intersect_rect(&self, rect: Rect) -> Self {
        let area = self.area().intersection(Area::of(rect));
        if area.empty() {
            return Self::default();
        }
        self.raster(area).finish()
    }

    /// Selects the pixels of `within` that this mask leaves out, like
    /// LibreSprite's invert selection command.
    pub fn invert(&self, within: Rect) -> Self {
        Mask::from_rect(within).subtract(self)
    }

    /// Moves the selection by `(dx, dy)`.
    pub fn offset(&mut self, dx: i32, dy: i32) {
        if !self.is_empty() {
            self.x += dx;
            self.y += dy;
        }
    }

    /// Selects the pixels of `image` within `tolerance` of the native
    /// `color`, like `Mask::byColor`. Every channel counts, alpha included.
    /// Indexed images compare palette indices. The mask starts at (0, 0).
    pub fn by_color(image: &Image, color: &[u8], tolerance: u8) -> Self {
        let tolerance = i32::from(tolerance);
        let near = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs() <= tolerance;
        let matches = |pixel: &[u8]| match image.depth() {
            Depth::Indexed => {
                let (index, color) = (i32::from(pixel[0]), i32::from(color[0]));
                (color - tolerance).max(0) <= index && index <= color + tolerance
            }
            _ => pixel.iter().zip(color).all(|(&a, &b)| near(a, b)),
        };
        let area = Area::of(Rect {
            x: 0,
            y: 0,
            w: image.width(),
            h: image.height(),
        });
        Self::build(area, |x, y| {
            image.pixel(x as u16, y as u16).is_some_and(&matches)
        })
    }

    /// Grows, shrinks or outlines the selection with a circle or square of
    /// `radius` pixels, like LibreSprite's modify selection commands. The
    /// result is clipped to `clip`.
    pub fn modify(
        &self,
        modification: Modification,
        radius: u16,
        brush: BrushType,
        clip: Rect,
    ) -> Self {
        if self.is_empty() {
            return Self::default();
        }
        let radius = i32::from(radius.clamp(1, 100));
        let size = 2 * radius + 1;
        let mut kernel = vec![false; (size * size) as usize];
        if brush == BrushType::Circle {
            ellipse_fill(0, 0, size - 1, size - 1, |x1, y, x2| {
                for x in x1.max(0)..=x2.min(size - 1) {
                    if (0..size).contains(&y) {
                        kernel[(y * size + x) as usize] = true;
                    }
                }
            });
        } else {
            kernel.fill(true);
        }
        kernel[(radius * size + radius) as usize] = false;
        let offsets: Vec<(i32, i32)> = (0..size)
            .flat_map(|v| (0..size).map(move |u| (u, v)))
            .filter(|&(u, v)| kernel[(v * size + u) as usize])
            .map(|(u, v)| (u - radius, v - radius))
            .collect();
        let total = offsets.len();
        let area = self.area().grow(radius).intersection(Area::of(clip));
        Self::build(area, |x, y| {
            let selected = self.contains(x, y);
            let count = || {
                offsets
                    .iter()
                    .filter(|&&(dx, dy)| self.contains(x + dx, y + dy))
                    .count()
            };
            match modification {
                Modification::Border => selected && count() < total,
                Modification::Expand => selected || count() > 0,
                Modification::Contract => selected && count() == total,
            }
        })
    }
}
