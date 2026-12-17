// SPDX-License-Identifier: GPL-2.0-only

//! Depth tools: brush, pencil and fill strokes on one face of an object's Depth sheet, clipped to
//! the face and to Base, and Generate Depth from Base.

use pixelee_codecs::{Error, Result};
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Sprite};
use pixelee_model3d::{Axis, Face, FaceAxis, FaceSizes, UvCoord};

use super::lookup::{BASE, DEPTH, object_layers};
use super::objects::DRAWN_ALPHA;
use super::sheets::{object_rects, object_sizes};
use crate::{Button, Position};

/// Undo label of [`crate::Session::generate_depth_from_base`].
pub const GENERATE_DEPTH_LABEL: &str = "Generate Depth from Base";
/// Tip after Generate Depth from Base succeeds.
pub const GENERATED_DEPTH_TIP: &str =
    "Generated depth map from Base (128 surface, clipped by Base)";
/// Timeline colour of a generated Depth layer.
pub const DEPTH_LAYER_COLOR: Rgba = [148, 163, 184, 255];
/// Largest brush size the depth tools use.
pub const DEPTH_SIZE_MAX: u16 = 64;
/// Depth of the face's own surface.
pub const FLAT_DEPTH: u8 = 128;

/// The three depth tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthTool {
    Brush,
    Pencil,
    Fill,
}

impl DepthTool {
    pub const ALL: [DepthTool; 3] = [DepthTool::Brush, DepthTool::Pencil, DepthTool::Fill];

    pub fn id(self) -> &'static str {
        match self {
            DepthTool::Brush => "depth_brush",
            DepthTool::Pencil => "depth_pencil",
            DepthTool::Fill => "depth_fill",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tool| tool.id() == id)
    }

    /// The toolbar text.
    pub fn label(self) -> &'static str {
        match self {
            DepthTool::Brush => "Depth Brush (Easymetric)",
            DepthTool::Pencil => "Depth Pencil (Easymetric)",
            DepthTool::Fill => "Depth Fill (Easymetric)",
        }
    }

    /// The undo label of a stroke.
    pub fn undo_label(self) -> &'static str {
        match self {
            DepthTool::Brush => "Depth Brush",
            DepthTool::Pencil => "Depth Pencil",
            DepthTool::Fill => "Depth Fill",
        }
    }

    /// The toolbar tooltip.
    pub fn tooltip(self) -> &'static str {
        match self {
            DepthTool::Brush => {
                "* Left Button: raise the surface (bump)\n* Right Button: lower the surface (carve)\n* Brush size: the normal brush size\nEdits the Depth layer of the face you click."
            }
            DepthTool::Pencil => {
                "Paints the foreground color's brightness as depth\n(gray 128 = flat, white = out, black = in).\n* Left Button: foreground color\n* Right Button: background color\nA transparent color cuts a hole."
            }
            DepthTool::Fill => {
                "Fills the connected area of equal depth with the foreground color's brightness.\n* Left Button: foreground color\n* Right Button: background color"
            }
        }
    }

    /// The status tip shown for 3 seconds when the tool is picked.
    pub fn tip(self) -> &'static str {
        match self {
            DepthTool::Brush => {
                "Depth Brush: left click raises, right click lowers the surface. Brush size = the normal brush size."
            }
            DepthTool::Pencil => {
                "Depth Pencil: paints the foreground (left) / background (right) color's brightness as depth. Transparent = hole."
            }
            DepthTool::Fill => {
                "Depth Fill: fills the connected area of equal depth with the foreground (left) / background (right) color's brightness."
            }
        }
    }

    /// The brush size a new tool starts with; the fill has no brush.
    pub fn default_size(self) -> Option<u16> {
        match self {
            DepthTool::Brush => Some(5),
            DepthTool::Pencil => Some(1),
            DepthTool::Fill => None,
        }
    }
}

/// One depth stroke in a panel: `face` of the object on `frame`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepthStroke {
    pub tool: DepthTool,
    pub face: Face,
    pub frame: u16,
    /// Primary raises and uses the foreground; Secondary lowers and uses the background.
    pub button: Button,
    /// The brush size, clamped to 1..=[`DEPTH_SIZE_MAX`]. The fill ignores it.
    pub size: u16,
    /// A square brush instead of a disc.
    pub square: bool,
    pub foreground: Rgba,
    pub background: Rgba,
}

/// What the pencil and the fill write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthValue {
    /// Clears Depth and Base.
    Hole,
    Gray(u8),
}

/// The model size along `face`'s normal: Front height for Top and Down, Right width for Front
/// and Back, Front width for Right and Left.
pub fn depth_normal_size(face: Face, sizes: &FaceSizes) -> u32 {
    match face.depth_axis() {
        Axis::Y => sizes.get(Face::Front).h,
        Axis::Z => sizes.get(Face::Right).w,
        Axis::X => sizes.get(Face::Front).w,
    }
}

/// One brush step: 128 over half the normal size, at least 1.
pub fn depth_step(normal: u32) -> f32 {
    128.0 / (normal / 2).max(1) as f32
}

/// The depth a pixel stands for: its red channel, or 128 when it is transparent.
pub fn depth_key(pixel: Rgba) -> u8 {
    if pixel[3] > DRAWN_ALPHA {
        pixel[0]
    } else {
        FLAT_DEPTH
    }
}

/// The colour's brightness, or a hole when its alpha is 16 or less.
pub fn depth_value(color: Rgba) -> DepthValue {
    if color[3] <= DRAWN_ALPHA {
        return DepthValue::Hole;
    }
    let [r, g, b, _] = color.map(f64::from);
    DepthValue::Gray((0.299 * r + 0.587 * g + 0.114 * b).round() as u8)
}

/// Offsets a dab covers: a disc of radius (size - 1) / 2, or the square around it. Size 0 acts
/// as 1.
pub fn depth_footprint(size: u16, square: bool) -> Vec<(i32, i32)> {
    let r = (i32::from(size.min(DEPTH_SIZE_MAX)) - 1) / 2;
    let mut offsets = Vec::new();
    for dy in -r..=r {
        for dx in -r..=r {
            if square || dx * dx + dy * dy <= r * r {
                offsets.push((dx, dy));
            }
        }
    }
    offsets
}

/// The points from `from` (excluded) to `to` (included), rounding halves away from zero.
pub fn depth_line(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let (du, dv) = (f64::from(to.0 - from.0), f64::from(to.1 - from.1));
    let n = (to.0 - from.0).abs().max((to.1 - from.1).abs());
    (1..=n)
        .map(|i| {
            let t = f64::from(i);
            let n = f64::from(n);
            (
                from.0 + (du * t / n).round() as i32,
                from.1 + (dv * t / n).round() as i32,
            )
        })
        .collect()
}

// Float to integer casts saturate, so these stop at 255 and 0.

fn raise(old: u8, step: f32) -> u8 {
    (f32::from(old) + step).round() as u8
}

/// The lowered depth, or `None` for a hole when it is already black.
fn lower(old: u8, step: f32) -> Option<u8> {
    (old > 0).then(|| (f32::from(old) - step).round() as u8)
}

fn gray(value: u8) -> Rgba {
    [value, value, value, 255]
}

/// A layer's cel on a frame as an editable RGBA image at its canvas position. A linked cel edits
/// the cel it links to.
struct Sheet {
    layer: LayerId,
    frame: u16,
    cel: Cel,
    image: Image,
    x: i32,
    y: i32,
    changed: bool,
}

impl Sheet {
    fn load(sprite: &Sprite, layer: LayerId, frame: u16) -> Result<Option<Self>> {
        let Some(source) = sprite.cel_source_frame(frame, layer) else {
            return Ok(None);
        };
        let Some(cel) = sprite.cel(source, layer) else {
            return Ok(None);
        };
        let CelData::Pixels(image) = &cel.data else {
            return Ok(None);
        };
        if image.depth() != Depth::Rgba {
            return Err(Error::Invalid("Depth tools need an RGB sprite"));
        }
        Ok(Some(Self {
            layer,
            frame: source,
            image: image.clone(),
            x: i32::from(cel.x),
            y: i32::from(cel.y),
            cel: cel.clone(),
            changed: false,
        }))
    }

    fn get(&self, x: i32, y: i32) -> Rgba {
        match (u16::try_from(x - self.x), u16::try_from(y - self.y)) {
            (Ok(x), Ok(y)) => self
                .image
                .pixel(x, y)
                .map_or([0; 4], |p| [p[0], p[1], p[2], p[3]]),
            _ => [0; 4],
        }
    }

    fn put(&mut self, x: i32, y: i32, pixel: Rgba) {
        if let (Ok(x), Ok(y)) = (u16::try_from(x - self.x), u16::try_from(y - self.y)) {
            self.changed |= self.image.set_pixel(x, y, &pixel);
        }
    }

    /// Grows the image to the canvas when it does not cover `rect`.
    fn cover(&mut self, sprite: &Sprite, rect: Rect) -> Result<()> {
        let covers = rect.x >= self.x
            && rect.y >= self.y
            && rect.x + i32::from(rect.w) <= self.x + i32::from(self.image.width())
            && rect.y + i32::from(rect.h) <= self.y + i32::from(self.image.height());
        if !covers {
            let mut grown = Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?;
            grown.blit(&self.image, self.x, self.y)?;
            self.image = grown;
            (self.x, self.y) = (0, 0);
        }
        Ok(())
    }

    fn store(self, sprite: &mut Sprite) -> Result<()> {
        if self.changed {
            let cel = Cel {
                x: self.x as i16,
                y: self.y as i16,
                data: CelData::Pixels(self.image),
                ..self.cel
            };
            sprite.set_cel(self.frame, self.layer, cel)?;
        }
        Ok(())
    }
}

fn solid(base: &Sheet, x: i32, y: i32) -> bool {
    base.get(x, y)[3] > DRAWN_ALPHA
}

/// The object's Base layer. A root Base found only as the lone image layer would stop being found
/// once `Surface_DEPTH` exists next to it, so it is refused. Object sheets are always named.
fn base_layer(sprite: &Sprite, key: &str) -> Result<LayerId> {
    let layers = object_layers(sprite, key);
    let base = layers
        .base
        .ok_or(Error::Invalid("The object has no Surface_Base layer"))?;
    let named = sprite
        .layer(base)
        .is_some_and(|layer| matches!(layer.name(), BASE | "Base" | "base"));
    if !named {
        return Err(Error::Invalid("Run Six Surface setup first"));
    }
    Ok(base)
}

/// The group holding the layer, if any.
fn parent_of(sprite: &Sprite, id: LayerId) -> Option<LayerId> {
    let layers = sprite.layers();
    let index = layers.iter().position(|layer| layer.id() == id)?;
    let level = layers[index].level();
    layers[..index]
        .iter()
        .rev()
        .find(|layer| layer.level() < level)
        .map(Layer::id)
}

/// Puts Depth directly below Base, in Base's parent.
fn restack_below(sprite: &mut Sprite, depth: LayerId, base: LayerId) -> Result<()> {
    let parent = parent_of(sprite, base);
    sprite.restack_layer(depth, parent, Some(base))?;
    Ok(())
}

/// Whether the object's Depth on `frame` is missing or has no pixel above alpha 16 in any face.
fn depth_blank(sprite: &Sprite, key: &str, frame: u16) -> Result<bool> {
    let Some(layer) = object_layers(sprite, key).depth else {
        return Ok(true);
    };
    let Some(sheet) = Sheet::load(sprite, layer, frame)? else {
        return Ok(true);
    };
    Ok(!object_rects(sprite, key).iter().any(|rect| {
        (0..i32::from(rect.h)).any(|v| {
            (0..i32::from(rect.w)).any(|u| sheet.get(rect.x + u, rect.y + v)[3] > DRAWN_ALPHA)
        })
    }))
}

/// The upper view showing two model axes: Top for X and Z, Front for X and Y, Right for Z and Y.
fn view_of(a: Axis, b: Axis) -> Face {
    match (a, b) {
        (Axis::X, Axis::Z) | (Axis::Z, Axis::X) => Face::Top,
        (Axis::X, Axis::Y) | (Axis::Y, Axis::X) => Face::Front,
        _ => Face::Right,
    }
}

fn extent(rect: Rect, along: UvCoord) -> i64 {
    match along {
        UvCoord::U => i64::from(rect.w),
        UvCoord::V => i64::from(rect.h),
    }
}

/// Base pixels per column and per row of a face.
struct Counts {
    cols: Vec<u32>,
    rows: Vec<u32>,
}

fn counts(base: &Sheet, rect: Rect) -> Counts {
    let mut counts = Counts {
        cols: vec![0; usize::from(rect.w)],
        rows: vec![0; usize::from(rect.h)],
    };
    for v in 0..usize::from(rect.h) {
        for u in 0..usize::from(rect.w) {
            if solid(base, rect.x + u as i32, rect.y + v as i32) {
                counts.cols[u] += 1;
                counts.rows[v] += 1;
            }
        }
    }
    counts
}

/// The share of the model that is solid along `face`'s normal at the face pixel's position on
/// `axis`, read from the upper view showing that axis and the normal.
fn thickness(
    rects: &[Rect; 6],
    views: &[Counts; 6],
    face: Face,
    axis: FaceAxis,
    (u, v): (i64, i64),
) -> f32 {
    let rect = rects[face.index()];
    let len = extent(rect, axis.along);
    let c = match axis.along {
        UvCoord::U => u,
        UvCoord::V => v,
    };
    let along = if axis.flipped { len - 1 - c } else { c };
    let view = view_of(axis.axis, face.depth_axis());
    let view_rect = rects[view.index()];
    let [first, second] = view.axes();
    let (side, normal) = if first.axis == axis.axis {
        (first, second)
    } else {
        (second, first)
    };
    let side_len = extent(view_rect, side.along);
    let i = along * side_len / len;
    let i = if side.flipped { side_len - 1 - i } else { i };
    let lines = match side.along {
        UvCoord::U => &views[view.index()].cols,
        UvCoord::V => &views[view.index()].rows,
    };
    let count = usize::try_from(i)
        .ok()
        .and_then(|i| lines.get(i))
        .copied()
        .unwrap_or(0);
    count as f32 / extent(view_rect, normal.along).max(1) as f32
}

/// Writes the object's Depth on `frame` from its Base: 128 plus how much thicker the model is at
/// each pixel than on average over the face, from the other views; transparent outside Base and
/// outside the faces. Creates `Surface_DEPTH` when missing, shows it, colours it and puts it
/// directly below Base. Does nothing without a Base cel on `frame`.
pub(crate) fn generate(sprite: &mut Sprite, key: &str, frame: u16) -> Result<()> {
    let base = base_layer(sprite, key)?;
    let Some(base_sheet) = Sheet::load(sprite, base, frame)? else {
        return Ok(());
    };
    let depth = match object_layers(sprite, key).depth {
        Some(depth) => depth,
        None => sprite.insert_layer_after(Layer::image(DEPTH), Some(base))?,
    };
    sprite.set_layer_visible(depth, true)?;
    sprite.edit_layer(depth, |layer| {
        let mut data = layer.user_data().clone();
        data.color = Some(DEPTH_LAYER_COLOR);
        layer.set_user_data(data);
    })?;
    restack_below(sprite, depth, base)?;

    let rects = object_rects(sprite, key);
    let views = rects.map(|rect| counts(&base_sheet, rect));
    let mut image = Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?;
    for face in Face::ALL {
        let rect = rects[face.index()];
        let [a, b] = face.axes();
        let mut pixels = Vec::new();
        for v in 0..i32::from(rect.h) {
            for u in 0..i32::from(rect.w) {
                if solid(&base_sheet, rect.x + u, rect.y + v) {
                    let at = (i64::from(u), i64::from(v));
                    let t = 0.5
                        * (thickness(&rects, &views, face, a, at)
                            + thickness(&rects, &views, face, b, at));
                    pixels.push((u, v, t));
                }
            }
        }
        let average = pixels.iter().map(|&(_, _, t)| t).sum::<f32>() / pixels.len() as f32;
        for (u, v, t) in pixels {
            let value = (128.0 + (t - average) * 128.0).round() as u8;
            if let (Ok(x), Ok(y)) = (u16::try_from(rect.x + u), u16::try_from(rect.y + v)) {
                image.set_pixel(x, y, &gray(value));
            }
        }
    }
    let source = sprite.cel_source_frame(frame, depth).unwrap_or(frame);
    let cel = match sprite.cel(source, depth) {
        Some(cel) => Cel {
            x: 0,
            y: 0,
            data: CelData::Pixels(image),
            ..cel.clone()
        },
        None => Cel::image(image),
    };
    sprite.set_cel(source, depth, cel)?;
    Ok(())
}

/// Runs one stroke through canvas `points`, the press first, in `stroke.face` of the object
/// `key`. The stroke starts at its first point inside the face (the fill only at the press);
/// leaving the face breaks the line. The first stroke on a frame whose Depth is missing or blank
/// generates it from Base; every stroke puts Depth directly below Base.
pub(crate) fn stroke(
    sprite: &mut Sprite,
    key: &str,
    stroke: &DepthStroke,
    points: &[Position],
) -> Result<()> {
    let rect = object_rects(sprite, key)[stroke.face.index()];
    let (w, h) = (i32::from(rect.w), i32::from(rect.h));
    let local = |&(x, y): &Position| (x - rect.x, y - rect.y);
    let in_face = |(u, v): (i32, i32)| (0..w).contains(&u) && (0..h).contains(&v);
    let start = match stroke.tool {
        DepthTool::Fill => points.first().filter(|p| in_face(local(p))).map(|_| 0),
        _ => points.iter().position(|p| in_face(local(p))),
    };
    let Some(start) = start else {
        return Ok(());
    };
    let base = base_layer(sprite, key)?;
    if Sheet::load(sprite, base, stroke.frame)?.is_none() {
        return Ok(());
    }
    if depth_blank(sprite, key, stroke.frame)? {
        generate(sprite, key, stroke.frame)?;
    }
    let depth = object_layers(sprite, key)
        .depth
        .ok_or(Error::Invalid("The object has no Surface_DEPTH layer"))?;
    restack_below(sprite, depth, base)?;
    let base_sheet = Sheet::load(sprite, base, stroke.frame)?
        .ok_or(Error::Invalid("Surface_Base has no cel"))?;
    let mut depth_sheet = Sheet::load(sprite, depth, stroke.frame)?
        .ok_or(Error::Invalid("Surface_DEPTH has no cel"))?;
    depth_sheet.cover(sprite, rect)?;

    let mut sheets = Sheets {
        rect,
        base: base_sheet,
        depth: depth_sheet,
    };
    let lowers = stroke.button == Button::Secondary;
    let color = if lowers {
        stroke.background
    } else {
        stroke.foreground
    };
    let value = depth_value(color);
    let step = depth_step(depth_normal_size(stroke.face, &object_sizes(sprite, key)));
    let footprint = depth_footprint(stroke.size, stroke.square);
    let mut touched = vec![false; (w * h) as usize];
    let mut last: Option<(i32, i32)> = None;
    for point in &points[start..] {
        let at = local(point);
        if !in_face(at) {
            last = None;
            continue;
        }
        if stroke.tool == DepthTool::Fill {
            sheets.fill(at, value);
            break;
        }
        let centres = match last {
            Some(from) => depth_line(from, at),
            None => vec![at],
        };
        for (cu, cv) in centres {
            for &(dx, dy) in &footprint {
                let (u, v) = (cu + dx, cv + dy);
                if !in_face((u, v)) {
                    continue;
                }
                if stroke.tool == DepthTool::Pencil {
                    if sheets.solid(u, v) {
                        sheets.paint(u, v, value);
                    }
                    continue;
                }
                let index = (v * w + u) as usize;
                if touched[index] {
                    continue;
                }
                touched[index] = true;
                if !sheets.solid(u, v) {
                    continue;
                }
                let old = depth_key(sheets.depth.get(rect.x + u, rect.y + v));
                let next = if lowers {
                    lower(old, step).map_or(DepthValue::Hole, DepthValue::Gray)
                } else {
                    DepthValue::Gray(raise(old, step))
                };
                sheets.paint(u, v, next);
            }
        }
        last = Some(at);
    }
    sheets.base.store(sprite)?;
    sheets.depth.store(sprite)?;
    Ok(())
}

/// The Base and Depth sheets of one face, addressed in face pixels.
struct Sheets {
    rect: Rect,
    base: Sheet,
    depth: Sheet,
}

impl Sheets {
    fn solid(&self, u: i32, v: i32) -> bool {
        solid(&self.base, self.rect.x + u, self.rect.y + v)
    }

    fn paint(&mut self, u: i32, v: i32, value: DepthValue) {
        let (x, y) = (self.rect.x + u, self.rect.y + v);
        match value {
            DepthValue::Hole => {
                self.depth.put(x, y, [0; 4]);
                self.base.put(x, y, [0; 4]);
            }
            DepthValue::Gray(g) => self.depth.put(x, y, gray(g)),
        }
    }

    /// Paints the 4-connected Base area of equal depth around (`u`, `v`).
    fn fill(&mut self, (u, v): (i32, i32), value: DepthValue) {
        if !self.solid(u, v) {
            return;
        }
        let (w, h) = (i32::from(self.rect.w), i32::from(self.rect.h));
        let key_at = |sheets: &Self, u: i32, v: i32| {
            depth_key(sheets.depth.get(sheets.rect.x + u, sheets.rect.y + v))
        };
        let target = key_at(self, u, v);
        let mut seen = vec![false; (w * h) as usize];
        seen[(v * w + u) as usize] = true;
        let mut stack = vec![(u, v)];
        let mut region = Vec::new();
        while let Some((u, v)) = stack.pop() {
            region.push((u, v));
            for (nu, nv) in [(u + 1, v), (u - 1, v), (u, v + 1), (u, v - 1)] {
                if !(0..w).contains(&nu) || !(0..h).contains(&nv) {
                    continue;
                }
                let index = (nv * w + nu) as usize;
                if seen[index] || !self.solid(nu, nv) || key_at(self, nu, nv) != target {
                    continue;
                }
                seen[index] = true;
                stack.push((nu, nv));
            }
        }
        for (u, v) in region {
            self.paint(u, v, value);
        }
    }
}
