// SPDX-License-Identifier: GPL-2.0-only

//! Brush shapes and freehand strokes, ported from LibreSprite's `doc::Brush`
//! (`src/doc/brush.cpp`), the Allegro line and ellipse algorithms
//! (`src/doc/algo.cpp`), the polygon fill (`src/doc/algorithm/polygon.cpp`),
//! and the freehand intertwiners (`src/app/tools/intertwiners.h`).

use crate::Rect;
use std::f64::consts::PI;

pub const MIN_SIZE: u16 = 1;
pub const MAX_SIZE: u16 = 256;

/// The generated brush shapes. Image brushes are custom brushes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BrushType {
    #[default]
    Circle,
    Square,
    Line,
}

/// A run of set pixels on one mask row, in mask coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub x: i32,
    pub y: i32,
    pub w: i32,
}

/// A brush mask generated from a shape, a size, and an angle in degrees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brush {
    kind: BrushType,
    size: u16,
    angle: i32,
    side: i32,
    bits: Vec<bool>,
    spans: Vec<Span>,
}

impl Default for Brush {
    fn default() -> Self {
        Self::new(BrushType::Circle, MIN_SIZE, 0)
    }
}

impl Brush {
    /// Sizes outside 1 to 256 are clamped, like LibreSprite's brush size field.
    pub fn new(kind: BrushType, size: u16, angle: i32) -> Self {
        let size = size.clamp(MIN_SIZE, MAX_SIZE);
        let mut mask = Mask::new(side(kind, size, angle));
        mask.generate(kind, i32::from(size), angle);
        let spans = mask.spans();
        Self {
            kind,
            size,
            angle,
            side: mask.side,
            bits: mask.bits,
            spans,
        }
    }

    pub fn kind(&self) -> BrushType {
        self.kind
    }

    /// The diameter.
    pub fn size(&self) -> u16 {
        self.size
    }

    pub fn angle(&self) -> i32 {
        self.angle
    }

    /// The mask rectangle relative to the brush center.
    pub fn bounds(&self) -> Rect {
        Rect {
            x: -self.side / 2,
            y: -self.side / 2,
            w: self.side as u16,
            h: self.side as u16,
        }
    }

    /// Whether a mask pixel is set. Coordinates start at the mask's top-left corner.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        (0..self.side).contains(&x)
            && (0..self.side).contains(&y)
            && self.bits[(y * self.side + x) as usize]
    }

    /// The set pixels as row runs, top to bottom and left to right.
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// Calls `hline(x1, y, x2)` for each mask run of the brush centered on
    /// `(x, y)`, as LibreSprite's brush point shape does.
    pub fn stamp(&self, x: i32, y: i32, mut hline: impl FnMut(i32, i32, i32)) {
        let x = x - self.side / 2;
        let y = y - self.side / 2;
        for span in &self.spans {
            hline(x + span.x, y + span.y, x + span.x + span.w - 1);
        }
    }
}

fn side(kind: BrushType, size: u16, angle: i32) -> i32 {
    let size = i32::from(size);
    if kind == BrushType::Square && angle != 0 && size > 2 {
        (2.0 * f64::from(size) * f64::from(size)).sqrt() as i32 + 2
    } else {
        size
    }
}

/// The rounded sine and cosine offsets for a radius, truncated like C's int conversion.
fn rotation(radius: i32, angle: i32) -> (i32, i32) {
    let radians = f64::from(angle) * (PI / 180.0);
    let radius = f64::from(radius);
    (
        (radius * radians.sin() + 0.5) as i32,
        (radius * radians.cos() + 0.5) as i32,
    )
}

struct Mask {
    side: i32,
    bits: Vec<bool>,
}

impl Mask {
    fn new(side: i32) -> Self {
        Self {
            side,
            bits: vec![false; (side * side) as usize],
        }
    }

    fn generate(&mut self, kind: BrushType, size: i32, angle: i32) {
        let side = self.side;
        if side == 1 {
            self.bits.fill(true);
            return;
        }
        match kind {
            BrushType::Circle => {
                ellipse_fill(0, 0, side - 1, side - 1, |x1, y, x2| self.hline(x1, y, x2))
            }
            BrushType::Square if angle == 0 || side <= 2 => self.bits.fill(true),
            BrushType::Square => {
                let center = side / 2;
                let (sa, ca) = rotation(size / 2, angle);
                let corners = [
                    (-ca + sa + center, -sa - ca + center),
                    (-ca - sa + center, -sa + ca + center),
                    (ca - sa + center, ca + sa + center),
                    (ca + sa + center, sa - ca + center),
                ];
                polygon(&corners, |x1, y, x2| self.hline(x1, y, x2));
            }
            BrushType::Line => {
                let radius = size / 2;
                let (sa, ca) = rotation(radius, angle);
                line(
                    -ca + radius,
                    -sa + radius,
                    ca + radius,
                    sa + radius,
                    |x, y| self.pixel(x, y),
                );
            }
        }
    }

    fn pixel(&mut self, x: i32, y: i32) {
        if (0..self.side).contains(&x) && (0..self.side).contains(&y) {
            self.bits[(y * self.side + x) as usize] = true;
        }
    }

    fn hline(&mut self, x1: i32, y: i32, x2: i32) {
        let (x1, x2) = (x1.min(x2), x1.max(x2));
        if x2 < 0 || x1 >= self.side || !(0..self.side).contains(&y) {
            return;
        }
        let row = (y * self.side) as usize;
        self.bits[row + x1.max(0) as usize..=row + x2.min(self.side - 1) as usize].fill(true);
    }

    fn spans(&self) -> Vec<Span> {
        let mut spans = Vec::new();
        for (y, row) in self.bits.chunks(self.side as usize).enumerate() {
            let mut x = 0;
            while x < row.len() {
                if row[x] {
                    let start = x;
                    while x < row.len() && row[x] {
                        x += 1;
                    }
                    spans.push(Span {
                        x: start as i32,
                        y: y as i32,
                        w: (x - start) as i32,
                    });
                } else {
                    x += 1;
                }
            }
        }
        spans
    }
}

/// Visits the pixels of a line from the first point to the second, both
/// included. The pixel choice depends on the direction, as in Allegro's `do_line`.
pub fn line(x1: i32, y1: i32, x2: i32, y2: i32, mut pixel: impl FnMut(i32, i32)) {
    let (dx, dy) = (x2 - x1, y2 - y1);
    // Allegro's eight octant cases reduce to these signs.
    let x_major = dx.abs() >= dy.abs();
    let (d_pri, d_sec, finish, mut primary, mut secondary) = if x_major {
        (dx, dy, x2, x1, y1)
    } else {
        (dy, dx, y2, y1, x1)
    };
    if d_pri == 0 {
        pixel(x1, y1);
        return;
    }
    let pri_sign = d_pri.signum();
    let sec_sign = if d_sec >= 0 { 1 } else { -1 };
    let i1 = 2 * d_sec;
    let mut dd = i1 - sec_sign * pri_sign * d_pri;
    let i2 = dd - sec_sign * pri_sign * d_pri;
    while (primary - finish) * pri_sign <= 0 {
        if x_major {
            pixel(primary, secondary);
        } else {
            pixel(secondary, primary);
        }
        if dd * sec_sign >= 0 {
            secondary += sec_sign;
            dd += i2;
        } else {
            dd += i1;
        }
        primary += pri_sign;
    }
}

/// Fills an ellipse inside the rectangle between two corners, calling
/// `hline(x1, y, x2)` per run, as Allegro's `do_ellipsefill` with
/// LibreSprite's even-diameter adjustment does. Runs may repeat.
pub fn ellipse_fill(x1: i32, y1: i32, x2: i32, y2: i32, mut hline: impl FnMut(i32, i32, i32)) {
    let mx = (x1 + x2) / 2;
    let mx2 = (x1 + x2 + 1) / 2;
    let my = (y1 + y2) / 2;
    let my2 = (y1 + y2 + 1) / 2;
    let mut rx = (x1 - x2).abs();
    let mut ry = (y1 - y2).abs();

    if rx == 1 {
        for c in y1..=y2 {
            hline(x2, c, x2);
        }
        rx -= 1;
    }
    if rx == 0 {
        for c in y1..=y2 {
            hline(x1, c, x1);
        }
        return;
    }
    if ry == 1 {
        hline(x1, y2, x2);
        ry -= 1;
    }
    if ry == 0 {
        hline(x1, y1, x2);
        return;
    }

    rx /= 2;
    ry /= 2;

    hline(mx, my2 + ry, mx);
    hline(mx, my - ry, mx);
    hline(mx - rx, my, mx2 + rx);
    if mx != mx2 {
        hline(mx2, my2 + ry, mx2);
        hline(mx2, my - ry, mx2);
    }
    if my != my2 {
        hline(mx - rx, my2, mx2 + rx);
    }

    let xx = rx * rx;
    let yy = ry * ry;

    let mut x = 0;
    let mut y = ry;
    let mut xa = 0;
    let mut ya = xx * 2 * ry;
    let mut err = xx / 4 - xx * ry;
    loop {
        err += xa + yy;
        if err >= 0 {
            ya -= xx * 2;
            err -= ya;
            y -= 1;
        }
        xa += yy * 2;
        x += 1;
        if xa >= ya {
            break;
        }
        hline(mx - x, my - y, mx2 + x);
        hline(mx - x, my2 + y, mx2 + x);
    }

    let mut x = rx;
    let mut y = 0;
    let mut xa = yy * 2 * rx;
    let mut ya = 0;
    let mut err = yy / 4 - yy * rx;
    loop {
        err += ya + xx;
        if err >= 0 {
            xa -= yy * 2;
            err -= xa;
            x -= 1;
        }
        ya += xx * 2;
        y += 1;
        if ya > xa {
            break;
        }
        hline(mx - x, my - y, mx2 + x);
        hline(mx - x, my2 + y, mx2 + x);
    }
}

/// Fills a polygon with the GD scanline rule LibreSprite uses, calling
/// `hline(x1, y, x2)` for each run.
pub fn polygon(points: &[(i32, i32)], mut hline: impl FnMut(i32, i32, i32)) {
    let n = points.len();
    if n == 0 {
        return;
    }
    let miny = points.iter().map(|point| point.1).min().unwrap_or_default();
    let maxy = points.iter().map(|point| point.1).max().unwrap_or_default();
    // Kept between rows like the C++ buffer, which an odd count would read past.
    let mut crossings = vec![0; n];
    for y in miny..=maxy {
        let mut count = 0;
        for i in 0..n {
            let (a, b) = if i == 0 { (n - 1, 0) } else { (i - 1, i) };
            let ((x1, y1), (x2, y2)) = match points[a].1.cmp(&points[b].1) {
                std::cmp::Ordering::Less => (points[a], points[b]),
                std::cmp::Ordering::Greater => (points[b], points[a]),
                std::cmp::Ordering::Equal => continue,
            };
            if (y >= y1 && y < y2) || (y == maxy && y > y1 && y <= y2) {
                let offset = ((y - y1) * (x2 - x1)) as f32 / (y2 - y1) as f32;
                crossings[count] = (f64::from(offset) + 0.5 + f64::from(x1)) as i32;
                count += 1;
            }
        }
        crossings[..count].sort_unstable();
        for i in (0..count).step_by(2) {
            if let Some(&end) = crossings.get(i + 1) {
                hline(crossings[i], y, end);
            }
        }
    }
}

/// Visits the outline pixels of an ellipse inside the rectangle between two
/// corners, as Allegro's `do_ellipse` with LibreSprite's even-diameter
/// adjustment does. Pixels may repeat.
pub fn ellipse(x1: i32, y1: i32, x2: i32, y2: i32, mut pixel: impl FnMut(i32, i32)) {
    let mx = (x1 + x2) / 2;
    let mx2 = (x1 + x2 + 1) / 2;
    let my = (y1 + y2) / 2;
    let my2 = (y1 + y2 + 1) / 2;
    let mut rx = (x1 - x2).abs();
    let mut ry = (y1 - y2).abs();

    if rx == 1 {
        line(x2, y1, x2, y2, &mut pixel);
        rx -= 1;
    }
    if rx == 0 {
        line(x1, y1, x1, y2, &mut pixel);
        return;
    }
    if ry == 1 {
        line(x1, y2, x2, y2, &mut pixel);
        ry -= 1;
    }
    if ry == 0 {
        line(x1, y1, x2, y1, &mut pixel);
        return;
    }

    rx /= 2;
    ry /= 2;

    pixel(mx, my2 + ry);
    pixel(mx, my - ry);
    pixel(mx2 + rx, my);
    pixel(mx - rx, my);
    if mx != mx2 {
        pixel(mx2, my2 + ry);
        pixel(mx2, my - ry);
    }
    if my != my2 {
        pixel(mx2 + rx, my2);
        pixel(mx - rx, my2);
    }

    let xx = rx * rx;
    let yy = ry * ry;

    let mut x = 0;
    let mut y = ry;
    let mut xa = 0;
    let mut ya = xx * 2 * ry;
    let mut err = xx / 4 - xx * ry;
    loop {
        err += xa + yy;
        if err >= 0 {
            ya -= xx * 2;
            err -= ya;
            y -= 1;
        }
        xa += yy * 2;
        x += 1;
        if xa >= ya {
            break;
        }
        pixel(mx2 + x, my - y);
        pixel(mx - x, my - y);
        pixel(mx2 + x, my2 + y);
        pixel(mx - x, my2 + y);
    }
    // Thin ellipses can skip pixels because the steps above are one pixel each.
    if y == 0 {
        while x < rx {
            pixel(mx2 + x, my - 1);
            pixel(mx2 + x, my2 + 1);
            pixel(mx - x, my - 1);
            pixel(mx - x, my2 + 1);
            x += 1;
        }
    }

    let mut x = rx;
    let mut y = 0;
    let mut xa = yy * 2 * rx;
    let mut ya = 0;
    let mut err = yy / 4 - yy * rx;
    loop {
        err += ya + xx;
        if err >= 0 {
            xa -= yy * 2;
            err -= xa;
            x -= 1;
        }
        ya += xx * 2;
        y += 1;
        if ya > xa {
            break;
        }
        pixel(mx2 + x, my - y);
        pixel(mx - x, my - y);
        pixel(mx2 + x, my2 + y);
        pixel(mx - x, my2 + y);
    }
    if x == 0 {
        while y < ry {
            pixel(mx - 1, my - y);
            pixel(mx2 + 1, my - y);
            pixel(mx - 1, my2 + y);
            pixel(mx2 + 1, my2 + y);
            y += 1;
        }
    }
}

/// Approximates a cubic Bezier curve with line segments, calling
/// `segment(x1, y1, x2, y2)` for each, as Allegro's `calc_spline` does.
pub fn spline(points: [(i32, i32); 4], mut segment: impl FnMut(i32, i32, i32, i32)) {
    let [p0, p1, p2, p3] = points.map(|(x, y)| (f64::from(x), f64::from(y)));
    let distance = |a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (a.0 - b.0, a.1 - b.1);
        (dx * dx + dy * dy).sqrt()
    };
    let count = ((distance(p1, p0) + distance(p2, p1) + distance(p3, p2)).sqrt() * 1.2) as i32;
    let count = count.clamp(4, 64);

    let dt = 1.0 / f64::from(count - 1);
    let dt2 = dt * dt;
    let dt3 = dt2 * dt;
    let xdt2 = dt2 * (3.0 * (p2.0 - 2.0 * p1.0 + p0.0));
    let ydt2 = dt2 * (3.0 * (p2.1 - 2.0 * p1.1 + p0.1));
    let xdt3 = dt3 * (p3.0 + 3.0 * (-p2.0 + p1.0) - p0.0);
    let ydt3 = dt3 * (p3.1 + 3.0 * (-p2.1 + p1.1) - p0.1);

    let dddx = 6.0 * xdt3;
    let dddy = 6.0 * ydt3;
    let mut ddx = -6.0 * xdt3 + 2.0 * xdt2;
    let mut ddy = -6.0 * ydt3 + 2.0 * ydt2;
    let mut dx = xdt3 - xdt2 + 3.0 * dt * (p1.0 - p0.0);
    let mut dy = ydt3 - ydt2 + dt * 3.0 * (p1.1 - p0.1);
    let (mut out_x, mut out_y) = (p0.0 as i32, p0.1 as i32);
    let mut x = p0.0 + 0.5;
    let mut y = p0.1 + 0.5;
    for _ in 1..count {
        ddx += dddx;
        ddy += dddy;
        dx += ddx;
        dy += ddy;
        x += dx;
        y += dy;
        let (next_x, next_y) = (x as i32, y as i32);
        segment(out_x, out_y, next_x, next_y);
        (out_x, out_y) = (next_x, next_y);
    }
}

/// Visits the brush centers of a rectangle between two corners, as
/// LibreSprite's rectangle tools do. Pixels may repeat.
pub fn rectangle(
    (x1, y1): (i32, i32),
    (x2, y2): (i32, i32),
    filled: bool,
    mut pixel: impl FnMut(i32, i32),
) {
    let (x1, x2) = (x1.min(x2), x1.max(x2));
    let (y1, y2) = (y1.min(y2), y1.max(y2));
    if filled {
        for y in y1..=y2 {
            line(x1, y, x2, y, &mut pixel);
        }
        return;
    }
    line(x1, y1, x2, y1, &mut pixel);
    line(x1, y2, x2, y2, &mut pixel);
    for y in y1..=y2 {
        pixel(x1, y);
        pixel(x2, y);
    }
}

/// Visits the brush centers of LibreSprite's curve tool for its control
/// points: a point, a line, or one Bezier curve for each group of four.
pub fn curve(points: &[(i32, i32)], mut pixel: impl FnMut(i32, i32)) {
    for group in points.chunks(4) {
        let controls = match *group {
            [(x, y)] => {
                pixel(x, y);
                continue;
            }
            [a, b] => {
                line(a.0, a.1, b.0, b.1, &mut pixel);
                continue;
            }
            [a, b, c] => [a, b, b, c],
            [a, b, c, d] => [a, b, c, d],
            _ => continue,
        };
        spline(controls, |x1, y1, x2, y2| line(x1, y1, x2, y2, &mut pixel));
    }
}

/// How a freehand tool joins pointer samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FreehandAlgorithm {
    /// Lines between consecutive samples.
    #[default]
    Regular,
    /// Lines without the middle pixel of L-shaped corners, for one-pixel brushes.
    PixelPerfect,
    /// Only the samples.
    Dots,
}

/// Turns the pointer samples of one freehand gesture into brush centers.
///
/// Pixel-perfect mode redraws the whole stroke in LibreSprite each time, which
/// can remove the previous end pixel. Here a pixel is returned once the next
/// sample decides it, and `release` returns the end pixel, so the finished
/// stroke is the same without undrawing.
#[derive(Clone, Debug)]
pub struct Freehand {
    algorithm: FreehandAlgorithm,
    last: Option<(i32, i32)>,
    points: Vec<(i32, i32)>,
    next: usize,
}

impl Freehand {
    /// Pixel-perfect mode applies only to one-pixel brushes, as in LibreSprite;
    /// other sizes draw regular lines.
    pub fn new(algorithm: FreehandAlgorithm, brush_size: u16) -> Self {
        let algorithm = match algorithm {
            FreehandAlgorithm::PixelPerfect if brush_size != 1 => FreehandAlgorithm::Regular,
            algorithm => algorithm,
        };
        Self {
            algorithm,
            last: None,
            points: Vec::new(),
            next: 0,
        }
    }

    /// The algorithm in effect after the brush size check.
    pub fn algorithm(&self) -> FreehandAlgorithm {
        self.algorithm
    }

    /// Starts the stroke and returns the brush centers to draw.
    pub fn press(&mut self, x: i32, y: i32) -> Vec<(i32, i32)> {
        self.last = None;
        self.points.clear();
        self.next = 0;
        self.movement(x, y)
    }

    /// Adds a pointer sample and returns the brush centers to draw.
    pub fn movement(&mut self, x: i32, y: i32) -> Vec<(i32, i32)> {
        let previous = self.last.replace((x, y));
        let mut centers = Vec::new();
        match (self.algorithm, previous) {
            (FreehandAlgorithm::Dots, _) | (FreehandAlgorithm::Regular, None) => {
                centers.push((x, y));
            }
            (FreehandAlgorithm::Regular, Some((x1, y1))) => {
                line(x1, y1, x, y, |x, y| centers.push((x, y)));
            }
            (FreehandAlgorithm::PixelPerfect, None) => {
                self.points.push((x, y));
                self.decide(&mut centers);
            }
            (FreehandAlgorithm::PixelPerfect, Some((x1, y1))) => {
                let points = &mut self.points;
                line(x1, y1, x, y, |x, y| {
                    if points.last() != Some(&(x, y)) {
                        points.push((x, y));
                    }
                });
                self.decide(&mut centers);
            }
        }
        centers
    }

    /// Ends the stroke and returns the brush centers still to draw.
    pub fn release(&mut self) -> Vec<(i32, i32)> {
        let mut centers = Vec::new();
        if self.next < self.points.len() {
            centers.push(self.points[self.next]);
            self.next = self.points.len();
        }
        self.last = None;
        centers
    }

    /// Returns the pixels whose corner test no longer depends on later samples.
    fn decide(&mut self, centers: &mut Vec<(i32, i32)>) {
        let points = &self.points;
        if self.next == 0 && !points.is_empty() {
            // The first pixel is never a corner.
            centers.push(points[0]);
            self.next = 1;
        }
        while self.next + 1 < points.len() {
            let c = self.next;
            if is_corner(points[c - 1], points[c], points[c + 1]) {
                centers.push(points[c + 1]);
                self.next = c + 2;
            } else {
                centers.push(points[c]);
                self.next = c + 1;
            }
        }
        // Keep the previous pixel for the next corner test.
        if self.next >= 2 {
            self.points.drain(..self.next - 1);
            self.next = 1;
        }
    }
}

/// Whether `current` is the middle pixel of an L-shaped corner.
fn is_corner(previous: (i32, i32), current: (i32, i32), next: (i32, i32)) -> bool {
    (previous.0 == current.0 || previous.1 == current.1)
        && (next.0 == current.0 || next.1 == current.1)
        && previous.0 != next.0
        && previous.1 != next.1
}
