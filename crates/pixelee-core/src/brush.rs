// SPDX-License-Identifier: GPL-2.0-only

//! Brush shapes and freehand strokes, ported from LibreSprite's `doc::Brush`
//! (`src/doc/brush.cpp`), the Allegro line and ellipse algorithms
//! (`src/doc/algo.cpp`), the polygon fill (`src/doc/algorithm/polygon.cpp`),
//! and the freehand intertwiners (`src/app/tools/intertwiners.h`). Image
//! brushes follow `Brush::setImage` and `Brush::setImageColor`, and their
//! shape follows `doc::CompressedImage`. Rounded rectangles and brush flips
//! and quarter turns follow Aseprite's public documentation.

use crate::ink::{Ink, Pixel};
use crate::rotate::{Flip, Turn, flip_image, turn_image};
use crate::{Depth, Image, Rect, Result};
use std::f64::consts::PI;
use std::sync::Arc;

pub const MIN_SIZE: u16 = 1;
pub const MAX_SIZE: u16 = 256;

/// A flip or a quarter turn of a brush.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrushTransform {
    /// Mirrors left and right.
    FlipX,
    /// Mirrors top and bottom.
    FlipY,
    /// Mirrors across the diagonal from the top-left corner, swapping width
    /// and height.
    FlipDiagonal,
    /// Turns a quarter clockwise.
    Rotate,
}

/// The brush shapes. `Image` is a custom brush made from pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BrushType {
    #[default]
    Circle,
    Square,
    Line,
    Image,
}

/// How an image brush repeats its pixels, like LibreSprite's `BrushPattern`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BrushPattern {
    /// The pattern stays where the brush was taken from.
    #[default]
    AlignedToSource,
    /// The pattern starts at the first stamp of each stroke.
    AlignedToDestination,
    /// The pattern starts at every stamp, so each stamp shows the whole image.
    PaintBrush,
}

/// Which brush color [`Brush::set_image_color`] replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImageColor {
    /// The foreground color.
    Main,
    /// The background color.
    Background,
}

/// A run of set pixels on one mask row, in mask coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub x: i32,
    pub y: i32,
    pub w: i32,
}

/// A brush mask generated from a shape, a size, and an angle in degrees, or
/// taken from an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brush {
    kind: BrushType,
    size: u16,
    angle: i32,
    width: i32,
    height: i32,
    bits: Vec<bool>,
    spans: Vec<Span>,
    image: Option<BrushImage>,
    pattern: BrushPattern,
    pattern_origin: (i32, i32),
}

/// The pixels of an image brush.
#[derive(Clone, Debug, PartialEq, Eq)]
struct BrushImage {
    /// The pixels as painted, after any color replacement.
    image: Arc<Image>,
    /// The pixels before the first color replacement.
    original: Option<Arc<Image>>,
    /// The mask color of indexed images.
    transparent: u8,
    main: Option<Pixel>,
    background: Option<Pixel>,
}

impl Default for Brush {
    fn default() -> Self {
        Self::new(BrushType::Circle, MIN_SIZE, 0)
    }
}

impl Brush {
    /// Sizes outside 1 to 256 are clamped, like LibreSprite's brush size
    /// field. The image type has no pixels to draw, so it gives an empty
    /// mask, or one pixel at size 1, as `Brush::regenerate` does.
    pub fn new(kind: BrushType, size: u16, angle: i32) -> Self {
        let size = size.clamp(MIN_SIZE, MAX_SIZE);
        let mut mask = Mask::new(side(kind, size, angle));
        mask.generate(kind, i32::from(size), angle);
        let spans = spans(&mask.bits, mask.side);
        Self {
            kind,
            size,
            angle,
            width: mask.side,
            height: mask.side,
            bits: mask.bits,
            spans,
            image: None,
            pattern: BrushPattern::default(),
            pattern_origin: (0, 0),
        }
    }

    /// An image brush, like a new LibreSprite brush after `setImage`: its
    /// size and angle stay 1 and 0. Pixels other than the mask color form
    /// its shape. The mask color is `transparent` for indexed images and the
    /// zero pixel for others, as `new_image_from_mask` sets it.
    pub fn from_image(image: Image, transparent: u8) -> Self {
        let mut brush = Self::new(BrushType::Circle, MIN_SIZE, 0);
        brush.kind = BrushType::Image;
        brush.image = Some(BrushImage {
            image: Arc::new(image),
            original: None,
            transparent,
            main: None,
            background: None,
        });
        brush.reshape();
        brush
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
            x: -self.width / 2,
            y: -self.height / 2,
            w: self.width as u16,
            h: self.height as u16,
        }
    }

    /// Whether a mask pixel is set. Coordinates start at the mask's top-left corner.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        (0..self.width).contains(&x)
            && (0..self.height).contains(&y)
            && self.bits[(y * self.width + x) as usize]
    }

    /// The set pixels as row runs, top to bottom and left to right.
    pub fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// Calls `hline(x1, y, x2)` for each mask run of the brush centered on
    /// `(x, y)`, as LibreSprite's brush point shape does.
    pub fn stamp(&self, x: i32, y: i32, mut hline: impl FnMut(i32, i32, i32)) {
        let x = x - self.width / 2;
        let y = y - self.height / 2;
        for span in &self.spans {
            hline(x + span.x, y + span.y, x + span.x + span.w - 1);
        }
    }

    /// The pixels of an image brush, after any color replacement.
    pub fn image(&self) -> Option<&Image> {
        self.image.as_ref().map(|data| data.image.as_ref())
    }

    pub fn pattern(&self) -> BrushPattern {
        self.pattern
    }

    pub fn set_pattern(&mut self, pattern: BrushPattern) {
        self.pattern = pattern;
    }

    /// The canvas point where the image pattern starts.
    pub fn pattern_origin(&self) -> (i32, i32) {
        self.pattern_origin
    }

    pub fn set_pattern_origin(&mut self, origin: (i32, i32)) {
        self.pattern_origin = origin;
    }

    /// The ink that paints an image brush's colors from the pattern origin,
    /// like LibreSprite's brush ink. `None` for generated brushes.
    pub fn ink(&self) -> Option<Ink> {
        self.image.as_ref().map(|data| Ink::Brush {
            image: Arc::clone(&data.image),
            origin: self.pattern_origin,
        })
    }

    /// Flips or turns the brush. Image brushes move their pixels, keeping
    /// the original pixels and colors in step. Generated brushes change
    /// their angle, which runs clockwise on screen, so line and square
    /// brushes turn within the rounding of their mask.
    pub fn transform(&mut self, transform: BrushTransform) -> Result<()> {
        let Some(data) = self.image.as_mut() else {
            let angle = match transform {
                BrushTransform::FlipX => 180 - self.angle,
                BrushTransform::FlipY => -self.angle,
                BrushTransform::FlipDiagonal => 90 - self.angle,
                BrushTransform::Rotate => self.angle + 90,
            };
            let (pattern, origin) = (self.pattern, self.pattern_origin);
            *self = Self::new(self.kind, self.size, angle.rem_euclid(360));
            self.pattern = pattern;
            self.pattern_origin = origin;
            return Ok(());
        };
        data.image = Arc::new(transformed(&data.image, transform)?);
        if let Some(original) = &data.original {
            data.original = Some(Arc::new(transformed(original, transform)?));
        }
        self.reshape();
        Ok(())
    }

    /// Recolors an image brush, like `Brush::setImageColor`, which
    /// LibreSprite calls when the foreground or background color changes.
    /// `color` is in the image's format. Each call starts again from the
    /// original pixels and applies both colors set so far. Generated
    /// brushes do not change.
    pub fn set_image_color(&mut self, which: ImageColor, color: Pixel) {
        let Some(data) = self.image.as_mut() else {
            return;
        };
        let original = Arc::clone(data.original.get_or_insert_with(|| Arc::clone(&data.image)));
        match which {
            ImageColor::Main => data.main = Some(color),
            ImageColor::Background => data.background = Some(color),
        }
        let mut image = (*original).clone();
        replace_image_colors(&mut image, data.transparent, data.main, data.background);
        data.image = Arc::new(image);
        self.reshape();
    }

    /// Rebuilds the shape of an image brush from its pixels.
    fn reshape(&mut self) {
        let Some(data) = &self.image else {
            return;
        };
        let image = &data.image;
        let (width, height) = (i32::from(image.width()), i32::from(image.height()));
        let mut bits = Vec::with_capacity((width * height) as usize);
        for y in 0..image.height() {
            for x in 0..image.width() {
                let pixel = image.pixel(x, y).unwrap_or(&[]);
                bits.push(!is_mask(image.depth(), pixel, data.transparent));
            }
        }
        self.spans = spans(&bits, width);
        self.width = width;
        self.height = height;
        self.bits = bits;
    }
}

/// An image flipped or turned a quarter clockwise. The diagonal flip is a
/// quarter turn followed by a left-right flip.
fn transformed(image: &Image, transform: BrushTransform) -> Result<Image> {
    let mut image = match transform {
        BrushTransform::FlipDiagonal | BrushTransform::Rotate => {
            turn_image(image, Turn::Clockwise)?
        }
        BrushTransform::FlipX | BrushTransform::FlipY => image.clone(),
    };
    let bounds = Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    };
    match transform {
        BrushTransform::FlipX | BrushTransform::FlipDiagonal => {
            flip_image(&mut image, bounds, Flip::Horizontal)
        }
        BrushTransform::FlipY => flip_image(&mut image, bounds, Flip::Vertical),
        BrushTransform::Rotate => {}
    }
    Ok(image)
}

/// Whether a pixel is the mask color of an image brush.
fn is_mask(depth: Depth, pixel: &[u8], transparent: u8) -> bool {
    match depth {
        Depth::Indexed => pixel.first() == Some(&transparent),
        _ => pixel.iter().all(|&channel| channel == 0),
    }
}

/// A pixel as LibreSprite's packed `color_t`.
fn pack(depth: Depth, pixel: &[u8]) -> u32 {
    match depth {
        Depth::Rgba => u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]),
        Depth::Grayscale => u32::from(pixel[0]) | u32::from(pixel[1]) << 8,
        Depth::Indexed => u32::from(pixel[0]),
    }
}

/// Ports `replace_image_colors` and `replace_image_colors_indexed` from
/// `src/doc/brush.cpp`.
fn replace_image_colors(
    image: &mut Image,
    transparent: u8,
    main: Option<Pixel>,
    background: Option<Pixel>,
) {
    let depth = image.depth();
    let channels = depth.channels();
    let (width, height) = (image.width(), image.height());
    let mut pixels: Vec<u32> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| pack(depth, image.pixel(x, y).expect("inside the image")))
        .collect();
    // The alpha bits and the color bits, or for indexed images the mask color.
    let (alpha, value, unset) = match depth {
        Depth::Rgba => (0xff00_0000, 0x00ff_ffff, 0),
        Depth::Grayscale => (0xff00, 0xff, 0),
        Depth::Indexed => (0, u32::MAX, u32::from(transparent)),
    };
    let transparent_pixel = |pixel: u32| match depth {
        Depth::Indexed => pixel == unset,
        _ => pixel & alpha != alpha,
    };
    let mut has_alpha = false;
    let (mut src_main, mut src_bg) = (unset, unset);
    for &pixel in &pixels {
        if transparent_pixel(pixel) {
            has_alpha = true;
        } else if src_bg == unset {
            src_main = pixel;
            src_bg = pixel;
        } else if pixel != src_bg && src_main == src_bg {
            src_main = pixel;
        }
    }
    let main = main.map(|color| pack(depth, &color) & value);
    let background = background.map(|color| pack(depth, &color) & value);
    let recolor = |pixel: u32, color: u32| (pixel & alpha) | color;
    for pixel in &mut pixels {
        let replaced = if has_alpha {
            // Indexed images keep their mask color; others keep each alpha.
            if depth == Depth::Indexed && *pixel == unset {
                None
            } else {
                main.or(background)
            }
        } else if let Some(main) = main.filter(|_| *pixel != src_bg || src_main == src_bg) {
            Some(main)
        } else {
            background.filter(|_| *pixel == src_bg)
        };
        if let Some(color) = replaced {
            *pixel = recolor(*pixel, color);
        }
    }
    for (index, pixel) in pixels.into_iter().enumerate() {
        let (x, y) = (
            (index % usize::from(width)) as u16,
            (index / usize::from(width)) as u16,
        );
        image.set_pixel(x, y, &pixel.to_le_bytes()[..channels]);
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

/// The runs of set bits in rows of `width` bits.
fn spans(bits: &[bool], width: i32) -> Vec<Span> {
    let mut spans = Vec::new();
    if width <= 0 {
        return spans;
    }
    for (y, row) in bits.chunks(width as usize).enumerate() {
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
            BrushType::Image => {}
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

/// Visits the brush centers of a rectangle between two corners with
/// corners rounded by quarter circles of `radius`. The radius is clamped so
/// the corners fit, so a radius past half the shorter side gives round ends.
/// A radius of 0 is [`rectangle`]. Pixels may repeat.
pub fn rounded_rectangle(
    (x1, y1): (i32, i32),
    (x2, y2): (i32, i32),
    radius: u16,
    filled: bool,
    mut pixel: impl FnMut(i32, i32),
) {
    let (left, right) = (x1.min(x2), x1.max(x2));
    let (top, bottom) = (y1.min(y2), y1.max(y2));
    let radius = i32::from(radius)
        .min((right - left) / 2)
        .min((bottom - top) / 2);
    if radius == 0 {
        return rectangle((x1, y1), (x2, y2), filled, pixel);
    }
    // A point of the circle around (radius, radius) goes to each corner on
    // its side; points on the middle row or column go to both.
    let place = |offset: i32, low: i32, high: i32| {
        let mut places = Vec::with_capacity(2);
        if offset <= 0 {
            places.push(low + radius + offset);
        }
        if offset >= 0 {
            places.push(high - radius + offset);
        }
        places
    };
    if filled {
        ellipse_fill(0, 0, 2 * radius, 2 * radius, |x1, y, x2| {
            for y in place(y - radius, top, bottom) {
                line(left + x1, y, right - 2 * radius + x2, y, &mut pixel);
            }
        });
        for y in top + radius + 1..bottom - radius {
            line(left, y, right, y, &mut pixel);
        }
        return;
    }
    ellipse(0, 0, 2 * radius, 2 * radius, |x, y| {
        for y in place(y - radius, top, bottom) {
            for x in place(x - radius, left, right) {
                pixel(x, y);
            }
        }
    });
    line(left + radius, top, right - radius, top, &mut pixel);
    line(left + radius, bottom, right - radius, bottom, &mut pixel);
    for y in top + radius..=bottom - radius {
        pixel(left, y);
        pixel(right, y);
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
