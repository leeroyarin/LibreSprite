// SPDX-License-Identifier: GPL-2.0-only

//! Paste Text, ported from LibreSprite's `src/app/commands/cmd_paste_text.cpp`,
//! `render_text` in `src/app/util/freetype_utils.cpp` and the FreeType
//! wrapper in `src/ft/face.h`. `skrifa` reads the glyph outlines, and this
//! module rasterizes them in place of FreeType.

use std::collections::HashMap;

use pixelee_codecs::{Error, Result};
use pixelee_core::{Depth, Image, Rgba};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::kern::{Kern, Subtable, Subtable0, SubtableKind};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::commands::clipboard::{
    Clipboard, ClipboardContent, ClipboardImage, MemoryClipboard, PasteTarget,
};
use crate::{Document, Edit};

/// The largest font size, as LibreSprite clamps it.
pub const MAX_TEXT_SIZE: u16 = 999;

/// The options of LibreSprite's Insert Text dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextOptions {
    /// One line of text. Characters the font lacks draw its missing glyph.
    pub text: String,
    /// The font size in pixels per em, clamped to `1..=MAX_TEXT_SIZE`.
    pub size: u16,
    /// Smooth edges with partial alpha. Without it, pixels are either the
    /// color or transparent, like FreeType's monochrome mode.
    pub antialias: bool,
    pub color: Rgba,
}

impl Default for TextOptions {
    /// LibreSprite's text tool preferences and foreground color defaults.
    fn default() -> Self {
        Self {
            text: String::new(),
            size: 12,
            antialias: false,
            color: [0, 0, 0, 255],
        }
    }
}

/// Renders `options.text` with the TrueType or OpenType font in `font` as
/// an RGBA image, like LibreSprite's `render_text`. The image spans the
/// glyphs that have pixels, from the left of the first to the advance of
/// the last, and from the highest glyph top to the lowest glyph bottom.
/// Fails when the font cannot be read or no glyph has pixels.
pub fn render_text(font: &[u8], options: &TextOptions) -> Result<Image> {
    let face = Face::new(font, options.size.clamp(1, MAX_TEXT_SIZE))?;
    let mut cache: HashMap<GlyphId, Option<Glyph>> = HashMap::new();
    let mut placed = Vec::new();
    let mut bounds: Option<(i32, i32, i32, i32)> = None;
    let mut x = 0;
    let mut previous = GlyphId::new(0);
    for ch in options.text.chars() {
        let glyph_id = face.glyph_id(ch);
        if previous.to_u32() != 0 && glyph_id.to_u32() != 0 {
            x += face.kerning(previous, glyph_id);
        }
        previous = glyph_id;
        let glyph = cache
            .entry(glyph_id)
            .or_insert_with(|| face.glyph(glyph_id, options.antialias));
        let Some(glyph) = glyph.as_ref() else {
            continue;
        };
        let left = x + glyph.bearing_x;
        let top = face.baseline - glyph.bearing_y;
        // Like `calcTextBounds`, the advance gives the width, and glyphs
        // without pixels add nothing.
        if glyph.advance > 0 && glyph.rows > 0 {
            let rect = (left, top, left + glyph.advance, top + glyph.rows);
            bounds = Some(match bounds {
                None => rect,
                Some(b) => (
                    b.0.min(rect.0),
                    b.1.min(rect.1),
                    b.2.max(rect.2),
                    b.3.max(rect.3),
                ),
            });
        }
        placed.push((left, top, glyph_id));
        x += glyph.advance;
    }
    let Some((x0, y0, x1, y1)) = bounds else {
        return Err(Error::Invalid("there is no text"));
    };
    let size =
        |extent: i32| u16::try_from(extent).map_err(|_| Error::Invalid("the text is too large"));
    let (width, height) = (size(x1 - x0)?, size(y1 - y0)?);
    let mut image = Image::blank(width, height, Depth::Rgba, 0)?;
    let [r, g, b, a] = options.color;
    for (left, top, glyph_id) in placed {
        let glyph = cache[&glyph_id].as_ref().expect("placed glyphs loaded");
        for v in 0..glyph.rows {
            for u in 0..glyph.width {
                let alpha = glyph.alpha[(v * glyph.width + u) as usize];
                let alpha = mul_un8(a, alpha);
                let (px, py) = (left + u - x0, top + v - y0);
                if alpha == 0 || px < 0 || py < 0 || px >= x1 - x0 || py >= y1 - y0 {
                    continue;
                }
                let (px, py) = (px as u16, py as u16);
                let backdrop = image.pixel(px, py).expect("inside the image");
                let backdrop = [backdrop[0], backdrop[1], backdrop[2], backdrop[3]];
                image.set_pixel(px, py, &blend_normal(backdrop, [r, g, b, alpha]));
            }
        }
    }
    Ok(image)
}

impl Document {
    /// Renders text like LibreSprite's Insert Text and pastes it onto the
    /// current layer as one undo step. Like any image from outside the
    /// editor, the text takes the sprite's format, goes in the middle of
    /// the view and becomes the selection. When the font cannot be read or
    /// the text has no pixels, returns an error and changes nothing.
    pub fn paste_text(&mut self, font: &[u8], options: &TextOptions) -> Result<Option<Edit>> {
        let image = render_text(font, options)?;
        let mut clipboard = MemoryClipboard::default();
        clipboard.set(ClipboardContent::Image(ClipboardImage::from_rgba(image)?));
        self.paste_from(&mut clipboard, PasteTarget::InPlace)
    }
}

/// A font at one size, with the metrics of LibreSprite's `ft::Face`.
struct Face<'a> {
    font: FontRef<'a>,
    ppem: u16,
    units_per_em: u16,
    /// The baseline, from the top of the line: the wrapper's `height()`
    /// plus `descender()`.
    baseline: i32,
    kerning: Vec<(Subtable0<'a>, bool)>,
}

impl<'a> Face<'a> {
    fn new(data: &'a [u8], ppem: u16) -> Result<Self> {
        let invalid = |_| Error::Invalid("error loading font face");
        let font = FontRef::from_index(data, 0).map_err(invalid)?;
        let units_per_em = font.head().map_err(invalid)?.units_per_em();
        if units_per_em == 0 {
            return Err(Error::Invalid("error loading font face"));
        }
        let (descender, line_height) = face_metrics(&font).map_err(invalid)?;
        let scale =
            |units: i32| (f64::from(units) * f64::from(ppem) / f64::from(units_per_em)) as i32;
        let baseline = scale(line_height) - 1 + scale(descender);
        Ok(Self {
            kerning: kerning_subtables(&font),
            font,
            ppem,
            units_per_em,
            baseline,
        })
    }

    /// The glyph of a character in the Unicode character map, or the
    /// missing glyph, like `FT_Get_Char_Index`.
    fn glyph_id(&self, ch: char) -> GlyphId {
        self.font.charmap().map(ch).unwrap_or(GlyphId::new(0))
    }

    /// The legacy `kern` adjustment in whole pixels, like `FT_Get_Kerning`
    /// with `FT_KERNING_DEFAULT`. FreeType ignores `GPOS` kerning here.
    fn kerning(&self, left: GlyphId, right: GlyphId) -> i32 {
        let mut value = None;
        for (table, replace) in &self.kerning {
            if let Some(pair) = table.kerning(left, right) {
                value = Some(if *replace {
                    pair
                } else {
                    value.unwrap_or(0) + pair
                });
            }
        }
        value.map_or(0, |value| {
            kerning_pixels(value, self.ppem, self.units_per_em)
        })
    }

    /// The rasterized glyph, or `None` when it cannot be loaded, which
    /// skips it like a failed `FT_Load_Glyph`.
    fn glyph(&self, glyph_id: GlyphId, antialias: bool) -> Option<Glyph> {
        let outline = self.font.outline_glyphs().get(glyph_id)?;
        let size = Size::new(f32::from(self.ppem));
        let mut pen = Outline::default();
        outline
            .draw(
                DrawSettings::unhinted(size, LocationRef::default()),
                &mut pen,
            )
            .ok()?;
        pen.close();
        let advance = self
            .font
            .glyph_metrics(size, LocationRef::default())
            .advance_width(glyph_id)
            .unwrap_or(0.0);
        // FreeType's hinted metrics: the advance is rounded and the bitmap
        // box is the control box grown to whole pixels.
        let advance = (advance + 0.5).floor() as i32;
        let Some((x_min, y_min, x_max, y_max)) = pen.bounds else {
            return Some(Glyph {
                bearing_x: 0,
                bearing_y: 0,
                advance,
                width: 0,
                rows: 0,
                alpha: Vec::new(),
            });
        };
        let (left, bottom) = (x_min.floor(), y_min.floor());
        let (right, top) = (x_max.ceil(), y_max.ceil());
        let (width, rows) = ((right - left) as i32, (top - bottom) as i32);
        // Bitmap space: x to the right and y down from the top left corner.
        let lines: Vec<Line> = pen
            .lines
            .iter()
            .map(|&[ax, ay, bx, by]| {
                let clamp_x = |x: f32| (x - left).clamp(0.0, width as f32);
                let clamp_y = |y: f32| (top - y).clamp(0.0, rows as f32);
                [clamp_x(ax), clamp_y(ay), clamp_x(bx), clamp_y(by)]
            })
            .collect();
        let (w, h) = (width as usize, rows as usize);
        let alpha = if antialias {
            coverage(&lines, w, h)
        } else {
            monochrome(&lines, w, h)
        };
        Some(Glyph {
            bearing_x: left as i32,
            bearing_y: top as i32,
            advance,
            width,
            rows,
            alpha,
        })
    }
}

/// The font's descender and line height in font units, like FreeType's
/// `FT_Face` fields for SFNT fonts: from `hhea`, or from `OS/2` when `hhea`
/// has neither an ascender nor a descender.
fn face_metrics(font: &FontRef) -> std::result::Result<(i32, i32), skrifa::raw::ReadError> {
    let hhea = font.hhea()?;
    let (ascender, descender) = (
        i32::from(hhea.ascender().to_i16()),
        i32::from(hhea.descender().to_i16()),
    );
    if ascender != 0 || descender != 0 {
        let gap = i32::from(hhea.line_gap().to_i16());
        return Ok((descender, ascender - descender + gap));
    }
    let Ok(os2) = font.os2() else {
        return Ok((0, 0));
    };
    let (ascender, descender) = (
        i32::from(os2.s_typo_ascender()),
        i32::from(os2.s_typo_descender()),
    );
    if ascender != 0 || descender != 0 {
        let gap = i32::from(os2.s_typo_line_gap());
        return Ok((descender, ascender - descender + gap));
    }
    let ascender = i32::from(os2.us_win_ascent() as i16);
    let descender = -i32::from(os2.us_win_descent() as i16);
    Ok((descender, ascender - descender))
}

/// The `kern` subtables FreeType reads: horizontal format 0 subtables of
/// the OpenType version, each with whether it replaces earlier values.
fn kerning_subtables<'a>(font: &FontRef<'a>) -> Vec<(Subtable0<'a>, bool)> {
    let Ok(kern @ Kern::Ot(_)) = font.kern() else {
        return Vec::new();
    };
    kern.subtables()
        .filter_map(|subtable| {
            let Subtable::Ot(header) = subtable.as_ref().ok()? else {
                return None;
            };
            let coverage = header.coverage();
            if coverage & !8 != 0x0001 {
                return None;
            }
            match subtable.ok()?.kind().ok()? {
                SubtableKind::Format0(table) => Some((table, coverage & 8 != 0)),
                _ => None,
            }
        })
        .collect()
}

/// A kerning value in font units as whole pixels, like `FT_Get_Kerning`
/// with `FT_KERNING_DEFAULT`: scaled in 26.6 fixed point, scaled down
/// below 25 pixels per em, then rounded.
fn kerning_pixels(value: i32, ppem: u16, units_per_em: u16) -> i32 {
    let x_scale = round_div(i64::from(ppem) << 22, i64::from(units_per_em));
    let mut x = round_div(i64::from(value) * x_scale, 1 << 16);
    if ppem < 25 {
        x = round_div(x * i64::from(ppem), 25);
    }
    (x + 32).div_euclid(64) as i32
}

/// Division rounded to the nearest, halves away from zero, like FreeType's
/// `FT_MulFix` and `FT_MulDiv`.
fn round_div(a: i64, b: i64) -> i64 {
    let value = (a.abs() + b.abs() / 2) / b.abs();
    if (a < 0) != (b < 0) { -value } else { value }
}

/// `MUL_UN8` from LibreSprite: a rounded `a * b / 255`.
fn mul_un8(a: u8, b: u8) -> u8 {
    let t = u32::from(a) * u32::from(b) + 0x80;
    (((t >> 8) + t) >> 8) as u8
}

/// LibreSprite's `rgba_blender_normal` at full opacity.
fn blend_normal(backdrop: Rgba, src: Rgba) -> Rgba {
    if backdrop[3] == 0 {
        return src;
    }
    if src[3] == 0 {
        return backdrop;
    }
    let (ba, sa) = (i32::from(backdrop[3]), i32::from(src[3]));
    let t = ba * sa + 0x80;
    let ra = ba + sa - (((t >> 8) + t) >> 8);
    let channel = |i: usize| {
        let (b, s) = (i32::from(backdrop[i]), i32::from(src[i]));
        (b + (s - b) * sa / ra) as u8
    };
    [channel(0), channel(1), channel(2), ra as u8]
}

/// A rasterized glyph with FreeType's hinted metrics, in whole pixels.
struct Glyph {
    /// From the pen position to the left of the bitmap.
    bearing_x: i32,
    /// From the baseline up to the top of the bitmap.
    bearing_y: i32,
    advance: i32,
    width: i32,
    rows: i32,
    /// One alpha value for each bitmap pixel, row by row.
    alpha: Vec<u8>,
}

/// A line segment from `[x0, y0]` to `[x1, y1]`.
type Line = [f32; 4];

/// The outline as line segments in pixels with y up, and the bounds of its
/// points and curve controls.
#[derive(Default)]
struct Outline {
    lines: Vec<Line>,
    start: (f32, f32),
    last: (f32, f32),
    bounds: Option<(f32, f32, f32, f32)>,
}

impl Outline {
    /// Rounds to FreeType's 26.6 fixed point and grows the bounds.
    fn point(&mut self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = ((x * 64.0).round() / 64.0, (y * 64.0).round() / 64.0);
        self.bounds = Some(match self.bounds {
            None => (x, y, x, y),
            Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
        });
        (x, y)
    }

    fn line(&mut self, to: (f32, f32)) {
        if to != self.last {
            self.lines.push([self.last.0, self.last.1, to.0, to.1]);
        }
        self.last = to;
    }

    /// Flattens a curve with `steps` segments, given its point at `t`.
    fn flatten(&mut self, steps: f32, at: impl Fn(f32) -> (f32, f32)) {
        let steps = steps.sqrt().ceil().clamp(1.0, 256.0) as u32;
        for step in 1..=steps {
            self.line(at(step as f32 / steps as f32));
        }
    }
}

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        let point = self.point(x, y);
        (self.start, self.last) = (point, point);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let point = self.point(x, y);
        self.line(point);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (p0, c, p1) = (self.last, self.point(cx0, cy0), self.point(x, y));
        // The chord is within 0.025 pixels of the curve.
        let deviation = (p0.0 - 2.0 * c.0 + p1.0).hypot(p0.1 - 2.0 * c.1 + p1.1);
        self.flatten(deviation * 5.0, |t| {
            let u = 1.0 - t;
            let point = |a: f32, b: f32, c: f32| u * u * a + 2.0 * u * t * b + t * t * c;
            (point(p0.0, c.0, p1.0), point(p0.1, c.1, p1.1))
        });
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let p0 = self.last;
        let (c0, c1, p1) = (self.point(cx0, cy0), self.point(cx1, cy1), self.point(x, y));
        let deviation = (p0.0 - 2.0 * c0.0 + c1.0)
            .hypot(p0.1 - 2.0 * c0.1 + c1.1)
            .max((c0.0 - 2.0 * c1.0 + p1.0).hypot(c0.1 - 2.0 * c1.1 + p1.1));
        self.flatten(deviation * 30.0, |t| {
            let u = 1.0 - t;
            let point = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            (point(p0.0, c0.0, c1.0, p1.0), point(p0.1, c0.1, c1.1, p1.1))
        });
    }

    fn close(&mut self) {
        self.line(self.start);
    }
}

/// Antialiased alpha: the share of each pixel the outline covers, with
/// nonzero winding, from signed areas accumulated along each row.
fn coverage(lines: &[Line], width: usize, rows: usize) -> Vec<u8> {
    let stride = width + 2;
    let mut cells = vec![0.0f32; stride * rows];
    for &[ax, ay, bx, by] in lines {
        if ay == by {
            continue;
        }
        let (sign, (x0, y0), (x1, y1)) = if ay < by {
            (1.0, (ax, ay), (bx, by))
        } else {
            (-1.0, (bx, by), (ax, ay))
        };
        let dxdy = (x1 - x0) / (y1 - y0);
        let mut x = x0;
        for y in (y0 as usize)..(y1.ceil() as usize).min(rows) {
            let row = &mut cells[y * stride..(y + 1) * stride];
            let dy = (y as f32 + 1.0).min(y1) - (y as f32).max(y0);
            let next = (x + dxdy * dy).clamp(0.0, width as f32);
            let d = dy * sign;
            let (left, right) = if x < next { (x, next) } else { (next, x) };
            let left_floor = left.floor();
            let (l, r) = (left_floor as usize, right.ceil() as usize);
            if r <= l + 1 {
                let middle = 0.5 * (x + next) - left_floor;
                row[l] += d - d * middle;
                row[l + 1] += d * middle;
            } else {
                let s = (right - left).recip();
                let left_fraction = left - left_floor;
                let first = 0.5 * s * (1.0 - left_fraction) * (1.0 - left_fraction);
                let right_fraction = right - right.ceil() + 1.0;
                let last = 0.5 * s * right_fraction * right_fraction;
                row[l] += d * first;
                if r == l + 2 {
                    row[l + 1] += d * (1.0 - first - last);
                } else {
                    let second = s * (1.5 - left_fraction);
                    row[l + 1] += d * (second - first);
                    for cell in &mut row[l + 2..r - 1] {
                        *cell += d * s;
                    }
                    let before_last = second + (r - l - 3) as f32 * s;
                    row[r - 1] += d * (1.0 - before_last - last);
                }
                row[r] += d * last;
            }
            x = next;
        }
    }
    let mut alpha = Vec::with_capacity(width * rows);
    for row in cells.chunks(stride) {
        let mut sum = 0.0;
        for cell in &row[..width] {
            sum += cell;
            alpha.push((sum.abs().min(1.0) * 255.0 + 0.5) as u8);
        }
    }
    alpha
}

/// Monochrome alpha, like FreeType's monochrome rasterizer: a pixel is on
/// when its center is inside the outline. Where a part of the outline
/// thinner than a pixel passes between pixel centers, the pixel nearest the
/// middle of that part is turned on, like smart dropout control.
fn monochrome(lines: &[Line], width: usize, rows: usize) -> Vec<u8> {
    let mut alpha = vec![0u8; width * rows];
    for y in 0..rows {
        for (left, right) in spans(lines, y as f32 + 0.5, false) {
            let (first, last) = ((left - 0.5).ceil(), (right - 0.5).floor());
            let (first, last) = if first <= last {
                (first, last)
            } else {
                let middle = ((left + right) / 2.0).floor();
                (middle, middle)
            };
            let first = first.clamp(0.0, width as f32 - 1.0) as usize;
            let last = last.clamp(0.0, width as f32 - 1.0) as usize;
            alpha[y * width + first..=y * width + last].fill(255);
        }
    }
    for x in 0..width {
        for (top, bottom) in spans(lines, x as f32 + 0.5, true) {
            if (top - 0.5).ceil() <= (bottom - 0.5).floor() {
                continue;
            }
            let y = ((top + bottom) / 2.0).floor().clamp(0.0, rows as f32 - 1.0) as usize;
            alpha[y * width + x] = 255;
        }
    }
    alpha
}

/// The parts of the line at `at` inside the outline with nonzero winding,
/// along a row, or along a column when `vertical`.
fn spans(lines: &[Line], at: f32, vertical: bool) -> Vec<(f32, f32)> {
    let mut crossings: Vec<(f32, i32)> = lines
        .iter()
        .filter_map(|&[ax, ay, bx, by]| {
            let (ax, ay, bx, by) = if vertical {
                (ay, ax, by, bx)
            } else {
                (ax, ay, bx, by)
            };
            let crosses = (ay <= at && at < by) || (by <= at && at < ay);
            crosses.then(|| {
                let x = ax + (at - ay) * (bx - ax) / (by - ay);
                (x, if ay < by { 1 } else { -1 })
            })
        })
        .collect();
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut spans = Vec::new();
    let (mut winding, mut start) = (0, 0.0);
    for (x, direction) in crossings {
        if winding == 0 {
            start = x;
        }
        winding += direction;
        if winding == 0 {
            spans.push((start, x));
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kerning_scales_like_freetype() {
        // -100 units at 12 ppem in a 1000 unit em: the 16.16 scale is
        // round(12 * 64 * 65536 / 1000) = 50332, giving round(-76.8) = -77
        // in 26.6, scaled below 25 ppem to round(-77 * 12 / 25) = -37,
        // which rounds to -1 pixel.
        assert_eq!(kerning_pixels(-100, 12, 1000), -1);
        // At 50 ppem: round(-100 * 209715 / 65536) = -320, exactly -5.
        assert_eq!(kerning_pixels(-100, 50, 1000), -5);
        // 50 units at 10 ppem: 32 in 26.6, scaled to round(12.8) = 13,
        // which rounds to 0 pixels.
        assert_eq!(kerning_pixels(50, 10, 1000), 0);
        assert_eq!(kerning_pixels(0, 40, 2048), 0);
    }

    #[test]
    fn blending_matches_libresprite() {
        assert_eq!(mul_un8(255, 255), 255);
        assert_eq!(mul_un8(128, 255), 128);
        assert_eq!(mul_un8(128, 128), 64);
        assert_eq!(blend_normal([0; 4], [10, 20, 30, 40]), [10, 20, 30, 40]);
        assert_eq!(blend_normal([1, 2, 3, 4], [9, 9, 9, 0]), [1, 2, 3, 4]);
        // Ra = 128 + 128 - 64 = 192; R = 0 + 255 * 128 / 192 = 170.
        assert_eq!(
            blend_normal([0, 0, 0, 128], [255, 255, 255, 128]),
            [170, 170, 170, 192]
        );
    }

    /// A unit square from (1, 1) to (3, 3) in a 4 by 4 bitmap.
    fn square() -> Vec<Line> {
        vec![
            [1.0, 1.0, 3.0, 1.0],
            [3.0, 1.0, 3.0, 3.0],
            [3.0, 3.0, 1.0, 3.0],
            [1.0, 3.0, 1.0, 1.0],
        ]
    }

    #[test]
    fn coverage_fills_pixel_aligned_shapes_exactly() {
        #[rustfmt::skip]
        let expected = [
            0, 0, 0, 0,
            0, 255, 255, 0,
            0, 255, 255, 0,
            0, 0, 0, 0,
        ];
        assert_eq!(coverage(&square(), 4, 4), expected);
        // Half a pixel: a triangle over the diagonal of one pixel.
        let half = coverage(
            &[
                [0.0, 0.0, 1.0, 1.0],
                [1.0, 1.0, 0.0, 1.0],
                [0.0, 1.0, 0.0, 0.0],
            ],
            1,
            1,
        );
        assert_eq!(half, [128]);
    }

    #[test]
    fn monochrome_samples_pixel_centers_with_dropout_control() {
        assert_eq!(monochrome(&square(), 4, 4), coverage(&square(), 4, 4));
        // A bar from x = 1.6 to 1.9 misses every pixel center in its rows,
        // so dropout control turns on column 1.
        let bar = [
            [1.6, 0.0, 1.9, 0.0],
            [1.9, 0.0, 1.9, 2.0],
            [1.9, 2.0, 1.6, 2.0],
            [1.6, 2.0, 1.6, 0.0],
        ];
        assert_eq!(monochrome(&bar, 3, 2), [0, 255, 0, 0, 255, 0]);
    }
}
