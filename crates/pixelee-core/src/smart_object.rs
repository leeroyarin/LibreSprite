// SPDX-License-Identifier: GPL-2.0-only

//! Smart Object layers: an external source document placed through a 2D
//! transform. The layer's cels hold the rendered pixels; this module holds
//! the layer data and the transform maths.

use crate::rotate::{Flip, Turn, flip_image, parallelogram, rotsprite_image, turn_image};
use crate::{Depth, Error, Image, Rect, Result};
use std::collections::BTreeMap;

/// Values this close to an integer are stored as that integer.
pub const SNAP_EPSILON: f64 = 1e-9;

/// Angles this close, in degrees, to a multiple of 90 count as that right
/// angle.
pub const RIGHT_ANGLE_TOLERANCE: f64 = 0.001;

/// `value` snapped to zero or to the nearest integer when within
/// [`SNAP_EPSILON`] of it.
pub fn snap_affine(value: f64) -> f64 {
    let nearest = value.round();
    if (value - nearest).abs() < SNAP_EPSILON {
        // Adding zero turns -0.0 into 0.0.
        nearest + 0.0
    } else {
        value
    }
}

/// How host frames map to source frames.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TimelineMapping {
    /// Wraps around the source frames.
    #[default]
    Loop,
    /// Holds the last source frame.
    Hold,
    /// Always shows the first source frame.
    Fixed,
}

/// The per-frame part of a transform: everything but the pivot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameTransform {
    pub position: (f64, f64),
    /// A negative scale also flips its axis.
    pub scale: (f64, f64),
    /// Degrees; positive turns clockwise on the canvas.
    pub angle: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Default for FrameTransform {
    fn default() -> Self {
        Self {
            position: (0.0, 0.0),
            scale: (1.0, 1.0),
            angle: 0.0,
            flip_h: false,
            flip_v: false,
        }
    }
}

/// Where and how a Smart Object's source is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub frame: FrameTransform,
    /// The point the source turns around, from (0, 0) at its top-left
    /// corner to (1, 1) at its bottom-right corner.
    pub pivot: (f64, f64),
}

impl Default for Transform {
    /// The identity at the origin, with a centred pivot.
    fn default() -> Self {
        Self {
            frame: FrameTransform::default(),
            pivot: (0.5, 0.5),
        }
    }
}

impl FrameTransform {
    fn values(&self) -> [f64; 5] {
        [
            self.position.0,
            self.position.1,
            self.scale.0,
            self.scale.1,
            self.angle,
        ]
    }

    /// Every value snapped by [`snap_affine`]; `None` when one is not
    /// finite.
    pub fn snapped(self) -> Option<Self> {
        if !self.values().iter().all(|value| value.is_finite()) {
            return None;
        }
        Some(Self {
            position: (snap_affine(self.position.0), snap_affine(self.position.1)),
            scale: (snap_affine(self.scale.0), snap_affine(self.scale.1)),
            angle: snap_affine(self.angle),
            ..self
        })
    }
}

impl Transform {
    /// Every value snapped by [`snap_affine`]; `None` when one is not
    /// finite.
    pub fn snapped(self) -> Option<Self> {
        let (x, y) = self.pivot;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some(Self {
            frame: self.frame.snapped()?,
            pivot: (snap_affine(x), snap_affine(y)),
        })
    }
}

/// The data of a Smart Object layer. The source is always an external
/// file; there is no embedded source. Every stored value is finite and
/// snapped.
#[derive(Clone, Debug, PartialEq)]
pub struct SmartObject {
    filepath: String,
    transform: Transform,
    overrides: BTreeMap<u16, FrameTransform>,
    mapping: TimelineMapping,
    animation_states: String,
    source_size: (u32, u32),
    last_modified: i64,
    had_cels: bool,
}

// Every stored float is finite, so equality is reflexive.
impl Eq for SmartObject {}

impl SmartObject {
    /// A Smart Object linked to `filepath` with the identity transform, a
    /// centred pivot, the Loop mapping and no frame overrides.
    pub fn new(filepath: impl Into<String>) -> Self {
        Self {
            filepath: filepath.into(),
            transform: Transform::default(),
            overrides: BTreeMap::new(),
            mapping: TimelineMapping::default(),
            animation_states: String::new(),
            source_size: (0, 0),
            last_modified: 0,
            had_cels: false,
        }
    }

    pub fn filepath(&self) -> &str {
        &self.filepath
    }

    pub fn set_filepath(&mut self, filepath: impl Into<String>) {
        self.filepath = filepath.into();
    }

    /// The layer-wide transform.
    pub fn transform(&self) -> Transform {
        self.transform
    }

    /// Stores `transform` snapped. A non-finite value is refused.
    pub fn set_transform(&mut self, transform: Transform) -> Result<()> {
        self.transform = transform.snapped().ok_or(Error::Invalid(
            "Smart Object transform values must be finite",
        ))?;
        Ok(())
    }

    /// The override of host frame `frame`, if it has one.
    pub fn frame_override(&self, frame: u16) -> Option<FrameTransform> {
        self.overrides.get(&frame).copied()
    }

    /// Every frame override by host frame.
    pub fn frame_overrides(&self) -> &BTreeMap<u16, FrameTransform> {
        &self.overrides
    }

    /// Sets or removes the override of host frame `frame`, snapped. A
    /// non-finite value is refused.
    pub fn set_frame_override(
        &mut self,
        frame: u16,
        transform: Option<FrameTransform>,
    ) -> Result<()> {
        match transform {
            Some(transform) => {
                let transform = transform.snapped().ok_or(Error::Invalid(
                    "Smart Object transform values must be finite",
                ))?;
                self.overrides.insert(frame, transform);
            }
            None => {
                self.overrides.remove(&frame);
            }
        }
        Ok(())
    }

    /// The transform host frame `frame` is drawn with: its override with
    /// the layer pivot, or else the layer transform.
    pub fn frame_transform(&self, frame: u16) -> Transform {
        match self.overrides.get(&frame) {
            Some(&frame) => Transform {
                frame,
                pivot: self.transform.pivot,
            },
            None => self.transform,
        }
    }

    pub fn mapping(&self) -> TimelineMapping {
        self.mapping
    }

    pub fn set_mapping(&mut self, mapping: TimelineMapping) {
        self.mapping = mapping;
    }

    /// The tag-state cues, such as `1=Idle;25=Attack`.
    pub fn animation_states(&self) -> &str {
        &self.animation_states
    }

    pub fn set_animation_states(&mut self, states: impl Into<String>) {
        self.animation_states = states.into();
    }

    /// The source canvas size when it was last loaded.
    pub fn source_size(&self) -> (u32, u32) {
        self.source_size
    }

    pub fn set_source_size(&mut self, size: (u32, u32)) {
        self.source_size = size;
    }

    /// The source file's modification time, in Unix seconds, when it was
    /// last loaded.
    pub fn last_modified(&self) -> i64 {
        self.last_modified
    }

    pub fn set_last_modified(&mut self, seconds: i64) {
        self.last_modified = seconds;
    }

    /// Whether the layer ever had cels, so cleared cels are not recreated.
    pub fn had_cels(&self) -> bool {
        self.had_cels
    }

    pub fn set_had_cels(&mut self, had_cels: bool) {
        self.had_cels = had_cels;
    }
}

/// How arbitrary angles are drawn.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Quality {
    /// The nearest-neighbour parallelogram, for live previews.
    Fast,
    /// RotSprite, or the parallelogram when RotSprite cannot run.
    #[default]
    RotSprite,
}

/// A rendered source and the canvas position of its top-left corner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rendered {
    pub image: Image,
    pub x: i32,
    pub y: i32,
}

/// Which way the transform is drawn, after its flips are folded in.
enum Plan {
    /// No turn: a copy, or a nearest-neighbour scale when `size` differs
    /// from the source, at the floored position.
    Flat { size: (u16, u16) },
    /// A nearest-neighbour scale to `size`, then an exact turn.
    Right {
        size: (u16, u16),
        turn: Turn,
        bounds: Rect,
    },
    /// A turn by any other angle into `bounds`, with source corners
    /// `corners` relative to it.
    Arbitrary {
        bounds: Rect,
        corners: [(i32, i32); 4],
    },
}

struct Analysis {
    flip_h: bool,
    flip_v: bool,
    plan: Plan,
}

/// The right angle `angle` counts as, 0 to 270, or `None`. An angle within
/// the tolerance of a multiple of 360 counts as zero.
fn right_angle(angle: f64) -> Option<u16> {
    let quarters = (angle / 90.0).round();
    if (angle - quarters * 90.0).abs() >= RIGHT_ANGLE_TOLERANCE {
        return None;
    }
    Some((quarters.rem_euclid(4.0) as u16) * 90)
}

fn dimension(value: f64) -> Result<u16> {
    let value = value.round().max(1.0);
    if value > f64::from(u16::MAX) {
        return Err(Error::ImageTooLarge);
    }
    Ok(value as u16)
}

/// The source corners, top left, top right, bottom right and bottom left,
/// scaled and turned around the pivot and placed on the canvas.
fn corners(
    (width, height): (f64, f64),
    transform: &Transform,
    (sin, cos): (f64, f64),
) -> [(f64, f64); 4] {
    let frame = &transform.frame;
    let (px, py) = (transform.pivot.0 * width, transform.pivot.1 * height);
    let (sx, sy) = (frame.scale.0.abs(), frame.scale.1.abs());
    [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)].map(|(x, y)| {
        let (dx, dy) = ((x - px) * sx, (y - py) * sy);
        (
            snap_affine(frame.position.0 + px + dx * cos - dy * sin),
            snap_affine(frame.position.1 + py + dx * sin + dy * cos),
        )
    })
}

fn analyze(width: u16, height: u16, transform: &Transform) -> Result<Option<Analysis>> {
    if width == 0 || height == 0 {
        return Ok(None);
    }
    let frame = &transform.frame;
    let flip_h = frame.flip_h ^ (frame.scale.0 < 0.0);
    let flip_v = frame.flip_v ^ (frame.scale.1 < 0.0);
    let (w, h) = (f64::from(width), f64::from(height));
    let (sx, sy) = (frame.scale.0.abs(), frame.scale.1.abs());
    let scaled = || Ok::<_, Error>((dimension(w * sx)?, dimension(h * sy)?));
    let plan = match right_angle(frame.angle) {
        Some(0) => Plan::Flat { size: scaled()? },
        Some(degrees) => {
            let (turn, sin_cos) = match degrees {
                90 => (Turn::Clockwise, (1.0, 0.0)),
                180 => (Turn::Half, (0.0, -1.0)),
                _ => (Turn::Counterclockwise, (-1.0, 0.0)),
            };
            let size = scaled()?;
            let corners = corners((w, h), transform, sin_cos);
            let left = corners.iter().map(|c| c.0).fold(f64::MAX, f64::min);
            let top = corners.iter().map(|c| c.1).fold(f64::MAX, f64::min);
            let (bw, bh) = if turn == Turn::Half {
                size
            } else {
                (size.1, size.0)
            };
            let bounds = Rect {
                x: left.floor() as i32,
                y: top.floor() as i32,
                w: bw,
                h: bh,
            };
            Plan::Right { size, turn, bounds }
        }
        None => {
            let corners = corners((w, h), transform, frame.angle.to_radians().sin_cos());
            let left = corners.iter().map(|c| c.0).fold(f64::MAX, f64::min).floor();
            let top = corners.iter().map(|c| c.1).fold(f64::MAX, f64::min).floor();
            let right = corners.iter().map(|c| c.0).fold(f64::MIN, f64::max).ceil();
            let bottom = corners.iter().map(|c| c.1).fold(f64::MIN, f64::max).ceil();
            let bounds = Rect {
                x: left as i32,
                y: top as i32,
                w: dimension(right - left)?,
                h: dimension(bottom - top)?,
            };
            let corners =
                corners.map(|(x, y)| ((x - left).round() as i32, (y - top).round() as i32));
            Plan::Arbitrary { bounds, corners }
        }
    };
    Ok(Some(Analysis {
        flip_h,
        flip_v,
        plan,
    }))
}

impl Analysis {
    fn bounds(&self, transform: &Transform) -> Rect {
        match self.plan {
            Plan::Flat { size } => Rect {
                x: transform.frame.position.0.floor() as i32,
                y: transform.frame.position.1.floor() as i32,
                w: size.0,
                h: size.1,
            },
            Plan::Right { bounds, .. } | Plan::Arbitrary { bounds, .. } => bounds,
        }
    }
}

/// The canvas area a `width` by `height` source covers once transformed,
/// the same as the image [`render_transformed`] draws; `None` for an empty
/// source.
pub fn transformed_bounds(width: u16, height: u16, transform: &Transform) -> Result<Option<Rect>> {
    Ok(analyze(width, height, transform)?.map(|analysis| analysis.bounds(transform)))
}

/// `source` drawn with `transform`; `None` for an empty source.
/// `mask_color` is the transparent index of an indexed source.
pub fn render_transformed(
    source: &Image,
    transform: &Transform,
    quality: Quality,
    mask_color: u32,
) -> Result<Option<Rendered>> {
    render_with(
        source,
        transform,
        quality,
        mask_color,
        |dst, src, corners| rotsprite_image(dst, src, None, corners, mask_color, mask_color),
    )
}

/// [`render_transformed`] with the RotSprite step given, so its failure can
/// be tested.
fn render_with(
    source: &Image,
    transform: &Transform,
    quality: Quality,
    mask_color: u32,
    rotsprite: impl FnOnce(&mut Image, &Image, [(i32, i32); 4]) -> Result<()>,
) -> Result<Option<Rendered>> {
    let Some(analysis) = analyze(source.width(), source.height(), transform)? else {
        return Ok(None);
    };
    let bounds = analysis.bounds(transform);
    let fill = if source.depth() == Depth::Indexed {
        mask_color as u8
    } else {
        0
    };
    let mut flipped = source.clone();
    let whole = Rect {
        x: 0,
        y: 0,
        w: source.width(),
        h: source.height(),
    };
    if analysis.flip_h {
        flip_image(&mut flipped, whole, Flip::Horizontal);
    }
    if analysis.flip_v {
        flip_image(&mut flipped, whole, Flip::Vertical);
    }
    let image = match analysis.plan {
        Plan::Flat { size } => nearest(&flipped, size)?,
        Plan::Right { size, turn, .. } => turn_image(&nearest(&flipped, size)?, turn)?,
        Plan::Arbitrary { bounds, corners } => {
            let blank = || Image::blank(bounds.w, bounds.h, source.depth(), fill);
            let mut image = blank()?;
            if quality == Quality::Fast || rotsprite(&mut image, &flipped, corners).is_err() {
                image = blank()?;
                parallelogram(&mut image, &flipped, None, corners, mask_color);
            }
            image
        }
    };
    Ok(Some(Rendered {
        image,
        x: bounds.x,
        y: bounds.y,
    }))
}

/// `source` scaled to `size` by nearest neighbour, copying native pixels.
fn nearest(source: &Image, (width, height): (u16, u16)) -> Result<Image> {
    if (width, height) == (source.width(), source.height()) {
        return Ok(source.clone());
    }
    let mut image = Image::blank(width, height, source.depth(), 0)?;
    let (sw, sh) = (u32::from(source.width()), u32::from(source.height()));
    for y in 0..height {
        let v = (u32::from(y) * sh / u32::from(height)) as u16;
        for x in 0..width {
            let u = (u32::from(x) * sw / u32::from(width)) as u16;
            if let Some(pixel) = source.pixel(u, v) {
                let pixel = pixel.to_vec();
                image.set_pixel(x, y, &pixel);
            }
        }
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Image {
        let mut image = Image::blank(6, 4, Depth::Rgba, 0).unwrap();
        for y in 0..4u16 {
            for x in 0..6u16 {
                image.set_pixel(x, y, &[40 * x as u8, 60 * y as u8, 9, 255]);
            }
        }
        image
    }

    #[test]
    fn quality_fallback_keeps_valid_pixels() {
        let transform = Transform {
            frame: FrameTransform {
                position: (3.0, 2.0),
                angle: 30.0,
                ..FrameTransform::default()
            },
            ..Transform::default()
        };
        let source = square();
        let fast = render_transformed(&source, &transform, Quality::Fast, 0)
            .unwrap()
            .unwrap();
        let failed = render_with(&source, &transform, Quality::RotSprite, 0, |dst, _, _| {
            // Leaves a partial result behind before running out of memory.
            dst.set_pixel(0, 0, &[1, 2, 3, 255]);
            Err(Error::ImageTooLarge)
        })
        .unwrap()
        .unwrap();
        assert_eq!(failed, fast);
        let quality = render_transformed(&source, &transform, Quality::RotSprite, 0)
            .unwrap()
            .unwrap();
        assert_eq!((quality.x, quality.y), (fast.x, fast.y));
        assert_eq!(
            (quality.image.width(), quality.image.height()),
            (fast.image.width(), fast.image.height())
        );
    }
}
