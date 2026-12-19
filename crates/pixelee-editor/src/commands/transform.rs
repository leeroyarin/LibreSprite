// SPDX-License-Identifier: GPL-2.0-only

//! Moving and transforming pixels and cels, ported from LibreSprite's
//! `src/app/transformation.cpp`, `src/app/ui/editor/pixels_movement.cpp`,
//! `moving_pixels_state.cpp`, `moving_cel_state.cpp`, and the commands in
//! `src/app/commands/cmd_flip.cpp`, `cmd_rotate.cpp` and `cmd_move_mask.cpp`.
//! Skew follows Aseprite's public documentation.

use std::f64::consts::PI;

use pixelee_codecs::{Error, Result};
use pixelee_core::fixmath::{RADTOFIX_R, fixadd, fixcos, fixmul, fixsin, fixsub, fixtof, ftofix};
use pixelee_core::rotate::{
    Bitmap, flip_bitmap, flip_image, flip_image_with_mask, parallelogram, parallelogram_bitmap,
    rotsprite_bitmap, rotsprite_image, shift_image_with_mask, turn_bitmap, turn_image,
};
use pixelee_core::{
    Cel, CelData, CelRange, CelTarget, Depth, Image, Layer, LayerFlag, LayerId, Mask, Rect, Rgba,
    Selection, Sprite,
};

pub use pixelee_core::rotate::{Flip, Turn};

use crate::commands::clipboard::{ClipboardImage, clear_mask, clear_value, trim_cel};
use crate::commands::range::snap_to_grid;
use crate::session::{cel_bounds, cel_move_bounds, clip, union};
use crate::{Edit, Modifiers, Position, Region, Session};

/// A rectangle with fractional coordinates. A negative width or height
/// mirrors the pixels drawn into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl From<Rect> for RectF {
    fn from(rect: Rect) -> Self {
        Self {
            x: f64::from(rect.x),
            y: f64::from(rect.y),
            w: f64::from(rect.w),
            h: f64::from(rect.h),
        }
    }
}

/// Where moving pixels are drawn: their unrotated bounds, skewed and then
/// turned by `angle` around `pivot`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transformation {
    pub bounds: RectF,
    pub pivot: (f64, f64),
    /// In radians. Positive angles turn counterclockwise on the canvas.
    pub angle: f64,
    /// How far each pixel moves sideways per pixel above or below the
    /// pivot, and down per pixel right of it, before the turn.
    pub skew: (f64, f64),
}

impl Transformation {
    /// The bounds with the pivot in their middle.
    pub fn new(bounds: Rect) -> Self {
        let bounds = RectF::from(bounds);
        Self {
            bounds,
            pivot: (bounds.x + bounds.w / 2.0, bounds.y + bounds.h / 2.0),
            angle: 0.0,
            skew: (0.0, 0.0),
        }
    }

    fn skewed(&self) -> bool {
        self.skew != (0.0, 0.0)
    }

    /// `point` skewed around the pivot.
    fn skew_point(&self, (x, y): (f64, f64)) -> (f64, f64) {
        if !self.skewed() {
            return (x, y);
        }
        let (kx, ky) = self.skew;
        (x + kx * (y - self.pivot.1), y + ky * (x - self.pivot.0))
    }

    /// The offset that skews to `(dx, dy)`.
    fn unskew_offset(&self, (dx, dy): (f64, f64)) -> (f64, f64) {
        if !self.skewed() {
            return (dx, dy);
        }
        let (kx, ky) = self.skew;
        let det = 1.0 - kx * ky;
        ((dx - kx * dy) / det, (dy - ky * dx) / det)
    }

    /// The skewed and turned corners: top left, top right, bottom right and
    /// bottom left of the bounds.
    pub fn corners(&self) -> [(f64, f64); 4] {
        let RectF { x, y, w, h } = self.bounds;
        [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            .map(|corner| rotate_point(self.skew_point(corner), self.pivot, self.angle))
    }

    /// Moves the pivot and the bounds so the corners stay where they are.
    pub fn displace_pivot_to(&mut self, pivot: (f64, f64)) {
        let mut origin = rotate_point(self.corners()[0], pivot, -self.angle);
        if self.skewed() {
            let (dx, dy) = self.unskew_offset((origin.0 - pivot.0, origin.1 - pivot.1));
            origin = (pivot.0 + dx, pivot.1 + dy);
        }
        self.pivot = pivot;
        self.bounds.x = origin.0;
        self.bounds.y = origin.1;
    }

    /// The canvas pixels that the turned bounds touch. Like LibreSprite it
    /// is one pixel wider and taller than the pixels drawn.
    pub fn transformed_bounds(&self) -> Rect {
        corners_bounds(&self.corners())
    }
}

/// Turns `point` around `pivot` with LibreSprite's fixed-point math.
pub fn rotate_point(point: (f64, f64), pivot: (f64, f64), angle: f64) -> (f64, f64) {
    let angle = fixmul(ftofix(-angle), RADTOFIX_R);
    let (cos, sin) = (fixcos(angle), fixsin(angle));
    let dx = fixsub(ftofix(point.0), ftofix(pivot.0));
    let dy = fixsub(ftofix(point.1), ftofix(pivot.1));
    (
        fixtof(fixadd(
            ftofix(pivot.0),
            fixsub(fixmul(dx, cos), fixmul(dy, sin)),
        )),
        fixtof(fixadd(
            ftofix(pivot.1),
            fixadd(fixmul(dy, cos), fixmul(dx, sin)),
        )),
    )
}

/// The skew that moves an edge `distance` pixels from the pivot by
/// `movement`, or `None` for an edge through the pivot.
fn edge_skew(distance: f64, movement: f64) -> Option<f64> {
    (distance.abs() >= 0.5).then(|| movement / distance)
}

/// The union of one-pixel rectangles at each corner, truncated like
/// `gfx::Rect(gfx::RectF)`.
fn corners_bounds(corners: &[(f64, f64); 4]) -> Rect {
    let (mut left, mut top) = (f64::MAX, f64::MAX);
    let (mut right, mut bottom) = (f64::MIN, f64::MIN);
    for &(x, y) in corners {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1.0);
        bottom = bottom.max(y + 1.0);
    }
    Rect {
        x: left as i32,
        y: top as i32,
        w: (right - left) as u16,
        h: (bottom - top) as u16,
    }
}

/// The position of a scale or rotate handle on the bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    fn factors(self) -> (f64, f64) {
        match self {
            Self::TopLeft => (0.0, 0.0),
            Self::Top => (0.5, 0.0),
            Self::TopRight => (1.0, 0.0),
            Self::Left => (0.0, 0.5),
            Self::Right => (1.0, 0.5),
            Self::BottomLeft => (0.0, 1.0),
            Self::Bottom => (0.5, 1.0),
            Self::BottomRight => (1.0, 1.0),
        }
    }
}

/// What a press on moving pixels catches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Move,
    Scale(Anchor),
    Rotate(Anchor),
    /// Slides the edge of a side handle along itself around the pivot.
    /// Corner anchors do nothing.
    Skew(Anchor),
    Pivot,
}

/// The skew below which the bounds would fold flat.
const MIN_SKEW_DETERMINANT: f64 = 0.05;

/// How turned or scaled pixels are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RotationAlgorithm {
    /// Each pixel takes the source pixel under its center.
    #[default]
    Fast,
    /// RotSprite, which keeps pixel art lines smoother.
    RotSprite,
}

/// Angles in degrees that angle snapping picks from, as LibreSprite lists
/// them.
const KEY_ANGLES: [f64; 17] = [
    0.0, 26.565, 45.0, 63.435, 90.0, 116.565, 135.0, 153.435, 180.0, 180.0, -153.435, -135.0,
    -116.0, -90.0, -63.435, -45.0, -26.565,
];

/// Selected pixels that float above their layer while they are moved,
/// scaled, turned and flipped, like LibreSprite's `PixelsMovement`. The
/// document keeps them drawn into the layer, so the open gesture always
/// shows the result of dropping them. Over a Timeline range the selected
/// pixels of every pixel target float together, as in aseprite2.
#[derive(Clone)]
pub(crate) struct MovingPixels {
    /// The primary cel first, then the other range targets.
    lifted: Vec<Lifted>,
    initial_mask: Bitmap,
    initial: Transformation,
    current: Transformation,
    catch: Position,
    handle: Option<Handle>,
    adjust_pivot: bool,
    /// `None` makes the pixels opaque on background layers only.
    opaque: Option<bool>,
    algorithm: RotationAlgorithm,
    /// The document without the moving pixels.
    base: Sprite,
    /// The canvas area drawn last.
    drawn: Option<Rect>,
}

/// One cel whose selected pixels float.
#[derive(Clone)]
struct Lifted {
    frame: u16,
    layer: LayerId,
    original: Image,
    background: bool,
}

impl MovingPixels {
    /// Lifts the selected pixels of a cel, or with `range` of every pixel
    /// target of the range: the primary cel (see `CelRange::primary`) and
    /// the other targets, with linked pixels once and empty slots skipped.
    /// Unless `copy`, they are cleared from their layers like a cut.
    /// `opaque` defaults to whether each layer is a background layer, like
    /// LibreSprite's automatic opacity. Opens a session gesture that
    /// dropping the pixels ends.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start(
        session: &mut Session,
        frame: u16,
        layer: Option<LayerId>,
        range: Option<&CelRange>,
        copy: bool,
        background: Rgba,
        opaque: Option<bool>,
        algorithm: RotationAlgorithm,
    ) -> Result<(Self, Option<Edit>)> {
        let sprite = session.sprite();
        let targets = match range {
            Some(range) => range_targets(sprite, range, layer, frame)?,
            None => {
                let layer = layer.ok_or(Error::Invalid("missing layer"))?;
                let info = sprite.layer(layer).ok_or(Error::Invalid("missing layer"))?;
                if info.is_group() || info.is_tilemap() || info.is_reference() {
                    return Err(Error::Invalid("choose an image layer"));
                }
                if !sprite.layer_effectively_visible(layer) {
                    return Err(Error::Invalid("The layer is hidden"));
                }
                if !sprite.layer_effectively_editable(layer) {
                    return Err(Error::Invalid("The layer is locked"));
                }
                crate::smart_object::refuse_pixels(sprite, layer)?;
                vec![(frame, layer)]
            }
        };
        let mask = sprite
            .selection()
            .active()
            .ok_or(Error::Invalid("there is no selection"))?
            .clone();
        let (initial_mask, bounds) = Bitmap::from_mask(&mask).expect("a shown mask has pixels");
        let mut base = sprite.clone();
        let mut lifted = Vec::with_capacity(targets.len());
        let mut cut: Option<Region> = None;
        for (frame, layer) in targets {
            let original = match ClipboardImage::copy(sprite, frame, Some(layer), false)? {
                Some(copied) => copied.image,
                None => Image::blank(bounds.w, bounds.h, sprite.depth, clear_value(sprite)[0])?,
            };
            if !copy && let Some(region) = clear_mask(&mut base, frame, layer, &mask, background)? {
                cut = Some(cut.map_or(region, |cut| cut.merge(region)));
            }
            lifted.push(Lifted {
                frame,
                layer,
                original,
                background: sprite.layer(layer).is_some_and(Layer::background),
            });
        }
        let transformation = Transformation::new(bounds);
        let mut moving = Self {
            lifted,
            initial_mask,
            initial: transformation,
            current: transformation,
            catch: (0, 0),
            handle: None,
            adjust_pivot: false,
            opaque,
            algorithm,
            base,
            drawn: None,
        };
        let (next, region) = moving.render()?;
        let region = cut.map_or(region, |cut| cut.merge(region));
        session.begin_gesture();
        let edit = session.apply(|sprite| {
            *sprite = next;
            Ok(Some(region))
        })?;
        Ok((moving, edit))
    }

    pub(crate) fn transformation(&self) -> Transformation {
        self.current
    }

    pub(crate) fn dragging(&self) -> bool {
        self.handle.is_some()
    }

    /// Starts dragging `handle` from `at`, keeping the transformation so
    /// far, like `PixelsMovement::catchImageAgain`.
    pub(crate) fn catch(&mut self, at: Position, handle: Handle) {
        self.initial = self.current;
        self.catch = at;
        self.handle = Some(handle);
    }

    /// Leaves a copy of the pixels where they are, like
    /// `PixelsMovement::stampImage`.
    pub(crate) fn stamp(&mut self, session: &Session) {
        self.base = session.sprite().clone();
        self.drawn = None;
    }

    /// Drags the caught handle to `at`, like `PixelsMovement::moveImage`.
    pub(crate) fn drag(&mut self, at: Position, keys: Modifiers, snap: Option<Rect>) {
        let Some(handle) = self.handle else {
            return;
        };
        let (sin, cos) = self.current.angle.sin_cos();
        let (px, py) = (
            f64::from(at.0 - self.catch.0),
            f64::from(at.1 - self.catch.1),
        );
        let turned = (px * cos + py * -sin, px * sin + py * cos);
        let (mut dx, mut dy) = self.current.unskew_offset(turned);
        let mut bounds = self.initial.bounds;
        let mut update_bounds = false;
        match handle {
            Handle::Move => {
                if keys.lock_axis {
                    if dx.abs() < dy.abs() {
                        dx = 0.0;
                    } else {
                        dy = 0.0;
                    }
                }
                bounds.x += dx;
                bounds.y += dy;
                if let Some(grid) = snap {
                    let (x, y) = snap_to_grid(grid, (bounds.x as i32, bounds.y as i32));
                    bounds.x = f64::from(x);
                    bounds.y = f64::from(y);
                }
                update_bounds = true;
            }
            Handle::Scale(anchor) => {
                let factors = anchor.factors();
                let pivot = if keys.scale_from_pivot {
                    self.current.pivot
                } else {
                    (
                        bounds.x + bounds.w * (1.0 - factors.0),
                        bounds.y + bounds.h * (1.0 - factors.1),
                    )
                };
                let a = (bounds.x, bounds.y);
                let b = (bounds.x + bounds.w, bounds.y + bounds.h);
                let (sx, sy) = if keys.maintain_aspect {
                    let u = (
                        f64::from(self.catch.0) - pivot.0,
                        f64::from(self.catch.1) - pivot.1,
                    );
                    let v = (f64::from(at.0) - pivot.0, f64::from(at.1) - pivot.1);
                    let length = u.0.hypot(u.1);
                    let scale = if length == 0.0 {
                        1.0
                    } else {
                        let k = (v.0 * u.0 + v.1 * u.1) / (length * length);
                        let w = (u.0 * k, u.1 * k);
                        let same = (w.1.atan2(w.0) - u.1.atan2(u.0)).abs() < PI / 2.0;
                        (if same { 1.0 } else { -1.0 }) * w.0.hypot(w.1) / length
                    };
                    (scale, scale)
                } else {
                    let corner = (
                        bounds.x + bounds.w * factors.0,
                        bounds.y + bounds.h * factors.1,
                    );
                    let mut w = corner.0 - pivot.0;
                    let mut h = corner.1 - pivot.1;
                    match anchor {
                        Anchor::Top | Anchor::Bottom => {
                            dx = 0.0;
                            w = 1.0;
                        }
                        Anchor::Left | Anchor::Right => {
                            dy = 0.0;
                            h = 1.0;
                        }
                        _ => {}
                    }
                    (1.0 + dx / w, 1.0 + dy / h)
                };
                let a = (
                    ((a.0 - pivot.0) * sx + pivot.0).trunc(),
                    ((a.1 - pivot.1) * sy + pivot.1).trunc(),
                );
                let b = (
                    ((b.0 - pivot.0) * sx + pivot.0).trunc(),
                    ((b.1 - pivot.1) * sy + pivot.1).trunc(),
                );
                bounds = RectF {
                    x: a.0,
                    y: a.1,
                    w: b.0 - a.0,
                    h: b.1 - a.1,
                };
                update_bounds = true;
            }
            Handle::Rotate(_) => {
                let initial = self.initial.pivot;
                let pivot = self.current.pivot;
                let mut angle = self.initial.angle
                    + (pivot.1 - f64::from(at.1)).atan2(f64::from(at.0) - pivot.0)
                    - (initial.1 - f64::from(self.catch.1))
                        .atan2(f64::from(self.catch.0) - initial.0);
                while angle < -PI {
                    angle += 2.0 * PI;
                }
                while angle > PI {
                    angle -= 2.0 * PI;
                }
                if keys.angle_snap {
                    let degrees = angle.to_degrees();
                    let mut closest = 0;
                    for (index, key) in KEY_ANGLES.iter().enumerate() {
                        if (degrees - KEY_ANGLES[closest]).abs() > (degrees - key).abs() {
                            closest = index;
                        }
                    }
                    angle = PI * KEY_ANGLES[closest] / 180.0;
                }
                self.current.angle = angle;
            }
            Handle::Skew(anchor) => {
                let RectF { x, y, w, h } = bounds;
                let (px, py) = self.initial.pivot;
                let (kx, ky) = self.initial.skew;
                // Sideways movement of the edge over its distance from the
                // pivot.
                let skew = match anchor {
                    Anchor::Top => edge_skew(y - py, turned.0).map(|k| (kx + k, ky)),
                    Anchor::Bottom => edge_skew(y + h - py, turned.0).map(|k| (kx + k, ky)),
                    Anchor::Left => edge_skew(x - px, turned.1).map(|k| (kx, ky + k)),
                    Anchor::Right => edge_skew(x + w - px, turned.1).map(|k| (kx, ky + k)),
                    _ => None,
                };
                if let Some(skew) = skew
                    && (1.0 - skew.0 * skew.1).abs() >= MIN_SKEW_DETERMINANT
                {
                    self.current.skew = skew;
                }
            }
            Handle::Pivot => {
                let pivot = (
                    self.initial.pivot.0 + f64::from(at.0 - self.catch.0),
                    self.initial.pivot.1 + f64::from(at.1 - self.catch.1),
                );
                self.current = self.initial;
                self.current.displace_pivot_to(pivot);
            }
        }
        if update_bounds {
            self.current.bounds = bounds;
            self.adjust_pivot = true;
        }
    }

    /// Ends a drag, keeping the pivot at the same place inside the bounds,
    /// like `PixelsMovement::dropImageTemporarily`. The pixels stay where
    /// they were drawn.
    pub(crate) fn release(&mut self) {
        self.handle = None;
        if !self.adjust_pivot {
            return;
        }
        self.adjust_pivot = false;
        let initial = self.initial;
        let factor = (
            (initial.pivot.0 - initial.bounds.x) / initial.bounds.w,
            (initial.pivot.1 - initial.bounds.y) / initial.bounds.h,
        );
        let [left_top, right_top, _, left_bottom] = self.current.corners();
        let pivot = (
            left_top.0
                + factor.0 * (right_top.0 - left_top.0)
                + factor.1 * (left_bottom.0 - left_top.0),
            left_top.1
                + factor.0 * (right_top.1 - left_top.1)
                + factor.1 * (left_bottom.1 - left_top.1),
        );
        self.current.displace_pivot_to(pivot);
    }

    /// Mirrors the lifted pixels and their mask, like
    /// `PixelsMovement::flipImage`.
    pub(crate) fn flip(&mut self, flip: Flip) {
        let full = Rect {
            x: 0,
            y: 0,
            w: self.lifted[0].original.width(),
            h: self.lifted[0].original.height(),
        };
        for lifted in &mut self.lifted {
            flip_image(&mut lifted.original, full, flip);
        }
        flip_bitmap(&mut self.initial_mask, full, flip);
    }

    /// Turns the pixels clockwise by `degrees`, like
    /// `PixelsMovement::rotate`.
    pub(crate) fn rotate(&mut self, degrees: f64) {
        self.current.angle += PI * -degrees / 180.0;
    }

    /// Moves the pixels by a whole offset, like `MovingPixelsState::translate`.
    pub(crate) fn translate(&mut self, dx: i32, dy: i32) {
        if self.dragging() {
            self.release();
        }
        self.catch((0, 0), Handle::Move);
        self.drag((dx, dy), Modifiers::default(), None);
        self.release();
    }

    pub(crate) fn set_opaque(&mut self, opaque: Option<bool>) {
        self.opaque = opaque;
    }

    pub(crate) fn set_algorithm(&mut self, algorithm: RotationAlgorithm) {
        self.algorithm = algorithm;
    }

    /// Draws the pixels at the current transformation into the document.
    pub(crate) fn redraw(&mut self, session: &mut Session) -> Result<Option<Edit>> {
        let (next, region) = self.render()?;
        session.apply(|sprite| {
            *sprite = next;
            Ok(Some(region))
        })
    }

    /// Shows the selection at the current transformation without drawing
    /// the pixels again.
    pub(crate) fn redraw_mask(&self, session: &mut Session) -> Result<Option<Edit>> {
        let selection = Selection {
            mask: self.mask()?,
            visible: true,
        };
        session.apply(|sprite| {
            if *sprite.selection() == selection {
                return Ok(None);
            }
            sprite.set_selection(selection);
            Ok(Some(Region::Metadata))
        })
    }

    /// Takes the pixels out of the document and hides the selection, like
    /// `PixelsMovement::discardImage` after a cut.
    pub(crate) fn discard(&self, session: &mut Session) -> Result<Option<Edit>> {
        let mut next = self.base.clone();
        next.set_selection(Selection {
            mask: self.mask()?,
            visible: false,
        });
        let region = self.region(&next, None);
        session.apply(|sprite| {
            *sprite = next;
            Ok(Some(region))
        })
    }

    /// The transformed pixels and their mask without the layer under them,
    /// like `PixelsMovement::getDraggedImageCopy`. All pixels are copied, as
    /// if opaque.
    pub(crate) fn dragged_copy(&self, sprite: &Sprite) -> Result<Option<ClipboardImage>> {
        let primary = &self.lifted[0];
        let corners = self.current.corners();
        let bounds = corners_bounds(&corners);
        let clear = clear_value(sprite)[0];
        let mut image = Image::blank(bounds.w, bounds.h, sprite.depth, clear)?;
        let opaque = if sprite.depth == Depth::Indexed {
            u32::MAX
        } else {
            0
        };
        self.draw(
            &mut image,
            sprite,
            &primary.original,
            local(&corners, bounds),
            opaque,
        );
        let mask = self.mask()?;
        let Some(shrunk) = mask.bounds() else {
            return Ok(None);
        };
        let image = image.crop(
            Rect {
                x: shrunk.x - bounds.x,
                y: shrunk.y - bounds.y,
                ..shrunk
            },
            clear,
        )?;
        Ok(Some(ClipboardImage {
            image,
            palette: sprite.palette(primary.frame).to_vec(),
            transparent: sprite.transparent,
            background: sprite.layer(primary.layer).is_some_and(Layer::background),
            mask: Some(mask),
        }))
    }

    /// The document with the pixels drawn at the current transformation and
    /// the selection moved with them, and the region that changed since the
    /// last drawing.
    fn render(&mut self) -> Result<(Sprite, Region)> {
        let mut next = self.base.clone();
        let mut area = None;
        for lifted in &self.lifted {
            area = Some(self.stamp_into(&mut next, lifted)?);
        }
        let area = area.expect("at least one cel is lifted");
        next.set_selection(Selection {
            mask: self.mask()?,
            visible: true,
        });
        let region = self.region(&next, Some(area));
        self.drawn = Some(area);
        Ok((next, region))
    }

    /// Draws the pixels over the layer in the transformed bounds and writes
    /// that area back, like `PixelsMovement::drawImage` and `stampImage`.
    fn stamp_into(&self, sprite: &mut Sprite, lifted: &Lifted) -> Result<Rect> {
        let Lifted {
            frame,
            layer,
            ref original,
            background,
        } = *lifted;
        let corners = self.current.corners();
        let bounds = corners_bounds(&corners);
        let clear = clear_value(sprite);
        let mut dst = Image::blank(bounds.w, bounds.h, sprite.depth, clear[0])?;
        if let (Some(cel), Some(image)) = (sprite.cel(frame, layer), sprite.image(frame, layer)) {
            dst.blit(
                image,
                i32::from(cel.x) - bounds.x,
                i32::from(cel.y) - bounds.y,
            )?;
        }
        let mask_color = match (self.opaque.unwrap_or(background), sprite.depth) {
            (true, Depth::Indexed) => u32::MAX,
            (false, Depth::Indexed) => u32::from(sprite.transparent),
            _ => 0,
        };
        self.draw(
            &mut dst,
            sprite,
            original,
            local(&corners, bounds),
            mask_color,
        );
        let Some(area) = clip(bounds, sprite) else {
            return Ok(bounds);
        };
        let mut pixels = Vec::with_capacity(usize::from(area.w) * usize::from(area.h));
        for y in area.y..area.y + i32::from(area.h) {
            for x in area.x..area.x + i32::from(area.w) {
                let pixel = dst
                    .pixel((x - bounds.x) as u16, (y - bounds.y) as u16)
                    .expect("the area is inside the drawing");
                let mut value = [0; 4];
                value[..pixel.len()].copy_from_slice(pixel);
                pixels.push(((x as u16, y as u16), value));
            }
        }
        sprite.paint_native(frame, layer, &pixels)?;
        if !sprite.layer(layer).is_some_and(Layer::background) {
            trim_cel(sprite, frame, layer)?;
        }
        Ok(bounds)
    }

    /// Draws the lifted pixels into `dst` at corners relative to `dst`.
    fn draw(
        &self,
        dst: &mut Image,
        sprite: &Sprite,
        original: &Image,
        corners: [(i32, i32); 4],
        mask_color: u32,
    ) {
        let dst_mask = match sprite.depth {
            Depth::Indexed => u32::from(sprite.transparent),
            _ => 0,
        };
        let mask = Some(&self.initial_mask);
        if self.algorithm() == RotationAlgorithm::RotSprite
            && rotsprite_image(dst, original, mask, corners, mask_color, dst_mask).is_ok()
        {
            return;
        }
        parallelogram(dst, original, mask, corners, mask_color);
    }

    /// The selection at the current transformation, like
    /// `PixelsMovement::drawMask`.
    fn mask(&self) -> Result<Mask> {
        let corners = self.current.corners();
        let bounds = corners_bounds(&corners);
        let mut bitmap = Bitmap::new(bounds.w, bounds.h);
        let corners = local(&corners, bounds);
        if self.algorithm() != RotationAlgorithm::RotSprite
            || rotsprite_bitmap(&mut bitmap, &self.initial_mask, corners).is_err()
        {
            parallelogram_bitmap(&mut bitmap, &self.initial_mask, corners);
        }
        Ok(bitmap.to_mask(bounds.x, bounds.y))
    }

    /// The fast algorithm draws whole turns at the original size, which it
    /// copies exactly.
    fn algorithm(&self) -> RotationAlgorithm {
        let quarters = self.current.angle / (PI / 2.0);
        let whole = (quarters - quarters.round()).abs() < 1e-4;
        let size = (self.current.bounds.w as i32, self.current.bounds.h as i32);
        let original = (
            i32::from(self.lifted[0].original.width()),
            i32::from(self.lifted[0].original.height()),
        );
        if whole && size == original {
            RotationAlgorithm::Fast
        } else {
            self.algorithm
        }
    }

    /// The canvas area drawn last and now, in all frames for linked or
    /// several cels.
    fn region(&self, sprite: &Sprite, area: Option<Rect>) -> Region {
        let area = match (self.drawn, area) {
            (Some(drawn), Some(area)) => Some(union(drawn, area)),
            (drawn, area) => drawn.or(area),
        };
        let Lifted { frame, layer, .. } = self.lifted[0];
        let all = self.lifted.len() > 1
            || linked_frames(&self.base, frame, layer).len() > 1
            || linked_frames(sprite, frame, layer).len() > 1;
        area_region(sprite, frame, area, all)
    }
}

/// The cels a range lift takes: the primary pixel target, then the others
/// that do not share its pixels.
fn range_targets(
    sprite: &Sprite,
    range: &CelRange,
    active: Option<LayerId>,
    frame: u16,
) -> Result<Vec<(u16, LayerId)>> {
    let primary = range
        .primary(sprite, active, frame, CelTarget::Pixels)
        .ok_or(Error::Invalid("All selected layers are locked"))?;
    let shared = sprite.image(primary.frame, primary.layer);
    let mut targets = vec![(primary.frame, primary.layer)];
    for target in range
        .cels_for(sprite, CelTarget::Pixels)
        .into_iter()
        .filter(|cel| !sprite.layer(cel.layer).is_some_and(Layer::is_tilemap))
    {
        let image = sprite.image(target.frame, target.layer);
        let linked = target.layer == primary.layer
            && image.zip(shared).is_some_and(|(a, b)| std::ptr::eq(a, b));
        if target != primary && !linked {
            targets.push((target.frame, target.layer));
        }
    }
    Ok(targets)
}

/// Corners relative to the top left of `bounds`, truncated like LibreSprite.
fn local(corners: &[(f64, f64); 4], bounds: Rect) -> [(i32, i32); 4] {
    corners.map(|(x, y)| {
        (
            (x - f64::from(bounds.x)) as i32,
            (y - f64::from(bounds.y)) as i32,
        )
    })
}

/// The frames whose cel on `layer` shows the same pixels or tilemap as `frame`.
pub(crate) fn linked_cel_frames(sprite: &Sprite, frame: u16, layer: LayerId) -> Vec<u16> {
    if let Some(tilemap) = sprite.tilemap(frame, layer) {
        return (0..sprite.frames().len() as u16)
            .filter(|&other| {
                sprite
                    .tilemap(other, layer)
                    .is_some_and(|other| std::ptr::eq(other, tilemap))
            })
            .collect();
    }
    linked_frames(sprite, frame, layer)
}

/// The frames whose cel on `layer` shows the same pixels as `frame`.
pub(crate) fn linked_frames(sprite: &Sprite, frame: u16, layer: LayerId) -> Vec<u16> {
    let Some(image) = sprite.image(frame, layer) else {
        return Vec::new();
    };
    (0..sprite.frames().len() as u16)
        .filter(|&other| {
            sprite
                .image(other, layer)
                .is_some_and(|other| std::ptr::eq(other, image))
        })
        .collect()
}

pub(crate) fn area_region(sprite: &Sprite, frame: u16, area: Option<Rect>, linked: bool) -> Region {
    match area.and_then(|area| clip(area, sprite)) {
        None => Region::Metadata,
        Some(area) if linked => Region::AllFrames { area },
        Some(area) => Region::Frame { frame, area },
    }
}

/// Why the Move tool cannot move the cel, in LibreSprite's words.
pub(crate) fn cel_movement_error(
    sprite: &Sprite,
    frame: u16,
    layer: Option<LayerId>,
) -> Option<&'static str> {
    let Some(info) = layer.and_then(|layer| sprite.layer(layer)) else {
        return Some("missing layer");
    };
    if info.is_group() {
        Some("choose an image layer")
    } else if info.background() {
        Some("The background layer cannot be moved")
    } else if !sprite.layer_effectively_visible(info.id()) {
        Some("The layer is hidden")
    } else if info.flags().contains(LayerFlag::LockMovement)
        || !sprite.layer_effectively_editable(info.id())
    {
        Some("The layer is locked")
    } else if sprite.cel(frame, info.id()).is_none() {
        Some("Cel is empty, nothing to move")
    } else {
        None
    }
}

fn editable_layer(sprite: &Sprite, layer: LayerId) -> Result<&Layer> {
    crate::smart_object::refuse_pixels(sprite, layer)?;
    match sprite.layer(layer) {
        Some(info)
            if !info.is_group()
                && !info.is_reference()
                && sprite.layer_effectively_editable(layer) =>
        {
            Ok(info)
        }
        _ => Err(Error::Invalid("choose an editable image layer")),
    }
}

fn canvas(sprite: &Sprite) -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: sprite.width,
        h: sprite.height,
    }
}

fn contains_rect(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + i32::from(inner.w) <= outer.x + i32::from(outer.w)
        && inner.y + i32::from(inner.h) <= outer.y + i32::from(outer.h)
}

pub(crate) fn intersect(first: Rect, second: Rect) -> Option<Rect> {
    let left = first.x.max(second.x);
    let top = first.y.max(second.y);
    let right = (first.x + i32::from(first.w)).min(second.x + i32::from(second.w));
    let bottom = (first.y + i32::from(first.h)).min(second.y + i32::from(second.h));
    (left < right && top < bottom).then(|| Rect {
        x: left,
        y: top,
        w: (right - left) as u16,
        h: (bottom - top) as u16,
    })
}

fn offset_rect(rect: Rect, dx: i32, dy: i32) -> Rect {
    Rect {
        x: rect.x + dx,
        y: rect.y + dy,
        ..rect
    }
}

pub(crate) fn position(value: i32) -> Result<i16> {
    i16::try_from(value).map_err(|_| Error::Invalid("the cel position is out of range"))
}

/// `mask` mirrored inside its bounds, like `cmd::FlipMask`.
pub(crate) fn flip_mask(mask: &Mask, flip: Flip) -> Mask {
    let Some((mut bitmap, bounds)) = Bitmap::from_mask(mask) else {
        return mask.clone();
    };
    let full = Rect {
        x: 0,
        y: 0,
        ..bounds
    };
    flip_bitmap(&mut bitmap, full, flip);
    bitmap.to_mask(bounds.x, bounds.y)
}

/// A pixel of the sprite's format that cleared or exposed pixels of
/// `layer` take, like `Document::bgColor(layer)`.
pub(crate) fn background_value(
    sprite: &Sprite,
    frame: u16,
    layer: LayerId,
    color: Rgba,
) -> Result<Vec<u8>> {
    if !sprite.layer(layer).is_some_and(Layer::background) {
        return Ok(clear_value(sprite)[..sprite.depth.channels()].to_vec());
    }
    let [r, g, b, _] = color;
    Ok(sprite.native_color(frame, [r, g, b, 255])?)
}

/// Mirrors the pixels of a cel under `mask`, or the whole cel on the canvas
/// without a mask, like LibreSprite's flip command for each cel. Exposed
/// pixels under a mask take `fill`. Returns the canvas area that changed;
/// the selection is left alone.
pub(crate) fn flip_pixels(
    sprite: &mut Sprite,
    frame: u16,
    layer: LayerId,
    flip: Flip,
    mask: Option<&Mask>,
    fill: &[u8],
) -> Result<Option<Rect>> {
    let on_background = sprite.layer(layer).is_some_and(Layer::background);
    let clear = clear_value(sprite)[0];
    let linked = linked_frames(sprite, frame, layer);
    let mut area = None;
    let cel = cel_bounds(sprite, frame, layer);
    match (mask, cel) {
        (Some(mask), Some(cel)) => {
            let bounds = mask.bounds().expect("a shown mask has pixels");
            let rectangular = *mask == Mask::from_rect(bounds);
            if contains_rect(cel, bounds) {
                let mut local = mask.clone();
                local.offset(-cel.x, -cel.y);
                let local_bounds = offset_rect(bounds, -cel.x, -cel.y);
                sprite.edit_image::<Error>(frame, layer, |image| {
                    if rectangular {
                        flip_image(image, local_bounds, flip);
                    } else {
                        flip_image_with_mask(image, &local, flip, fill);
                    }
                    Ok(())
                })?;
                if !on_background {
                    trim_cel(sprite, frame, layer)?;
                }
                area = Some(bounds);
            } else if let Some(flip_bounds) = clip(bounds, sprite) {
                // Like ExpandCelCanvas: flip on a canvas that holds
                // the cel and the sprite.
                let expanded = union(cel, canvas(sprite));
                let image = sprite.image(frame, layer).expect("the cel has pixels");
                let mut pixels = image.crop(offset_rect(expanded, -cel.x, -cel.y), clear)?;
                if rectangular {
                    let local = offset_rect(flip_bounds, -expanded.x, -expanded.y);
                    flip_image(&mut pixels, local, flip);
                } else {
                    let mut local = mask.clone();
                    local.offset(-expanded.x, -expanded.y);
                    flip_image_with_mask(&mut pixels, &local, flip, fill);
                }
                let mut new = sprite.cel(frame, layer).expect("the cel exists").clone();
                if on_background {
                    pixels = pixels.crop(offset_rect(cel, -expanded.x, -expanded.y), clear)?;
                } else {
                    new.x = position(expanded.x)?;
                    new.y = position(expanded.y)?;
                }
                new.data = CelData::Pixels(pixels);
                sprite.set_cel(frame, layer, new)?;
                if !on_background {
                    trim_cel(sprite, frame, layer)?;
                }
                area = Some(flip_bounds);
            }
        }
        (None, Some(_)) => {
            let (width, height) = (i32::from(sprite.width), i32::from(sprite.height));
            for &linked in &linked {
                let old = cel_bounds(sprite, linked, layer).expect("linked frames have cels");
                let mut cel = sprite
                    .cel(linked, layer)
                    .expect("linked frames have cels")
                    .clone();
                if flip == Flip::Horizontal {
                    cel.x = position(width - i32::from(old.w) - old.x)?;
                } else {
                    cel.y = position(height - i32::from(old.h) - old.y)?;
                }
                sprite.set_cel(linked, layer, cel)?;
                let new = cel_bounds(sprite, linked, layer).expect("the cel was set");
                let moved = union(old, new);
                area = Some(area.map_or(moved, |area| union(area, moved)));
            }
            sprite.edit_image::<Error>(frame, layer, |image| {
                let full = Rect {
                    x: 0,
                    y: 0,
                    w: image.width(),
                    h: image.height(),
                };
                flip_image(image, full, flip);
                Ok(())
            })?;
        }
        _ => {}
    }
    Ok(area)
}

/// The cel of `layer` in `frame` and in every frame linked to it, turned
/// on the canvas like LibreSprite's `RotateJob`. Empty without a cel.
pub(crate) fn turned_cels(
    sprite: &Sprite,
    frame: u16,
    layer: LayerId,
    turn: Turn,
) -> Result<Vec<(u16, Cel)>> {
    let Some(image) = sprite.image(frame, layer) else {
        return Ok(Vec::new());
    };
    let turned = turn_image(image, turn)?;
    let mut cels = Vec::new();
    for linked in linked_frames(sprite, frame, layer) {
        let old = cel_bounds(sprite, linked, layer).expect("linked frames have cels");
        let mut cel = sprite
            .cel(linked, layer)
            .expect("linked frames have cels")
            .clone();
        let (x, y) = turn_origin(sprite, old, turn);
        cel.x = position(x)?;
        cel.y = position(y)?;
        if let CelData::Pixels(_) = cel.data {
            cel.data = CelData::Pixels(turned.clone());
        }
        cels.push((linked, cel));
    }
    Ok(cels)
}

/// `mask` turned on the canvas like the cels.
pub(crate) fn turned_mask(sprite: &Sprite, mask: &Mask, turn: Turn) -> Mask {
    let Some((bitmap, bounds)) = Bitmap::from_mask(mask) else {
        return mask.clone();
    };
    let (x, y) = turn_origin(sprite, bounds, turn);
    turn_bitmap(&bitmap, turn).to_mask(x, y)
}

/// Where the top left of `rect` goes when the canvas turns.
fn turn_origin(sprite: &Sprite, rect: Rect, turn: Turn) -> (i32, i32) {
    let (width, height) = (i32::from(sprite.width), i32::from(sprite.height));
    match turn {
        Turn::Half => (
            width - rect.x - i32::from(rect.w),
            height - rect.y - i32::from(rect.h),
        ),
        Turn::Clockwise => (height - rect.y - i32::from(rect.h), rect.x),
        Turn::Counterclockwise => (rect.y, width - rect.x - i32::from(rect.w)),
    }
}

impl Session {
    /// Moves the cel of `layer` in `frame`, the cels linked to it, and the
    /// shown selection by (`dx`, `dy`) from where they were when the open
    /// gesture began, like LibreSprite's `MovingCelState`.
    pub fn move_cel(
        &mut self,
        frame: u16,
        layer: LayerId,
        dx: i32,
        dy: i32,
    ) -> Result<Option<Edit>> {
        let start = self.gesture_start();
        if let Some(message) = cel_movement_error(start, frame, Some(layer)) {
            return Err(Error::Invalid(message));
        }
        let mut moves = Vec::new();
        for linked in linked_cel_frames(start, frame, layer) {
            let mut cel = start
                .cel(linked, layer)
                .expect("linked frames have cels")
                .clone();
            cel.x = position(i32::from(cel.x) + dx)?;
            cel.y = position(i32::from(cel.y) + dy)?;
            moves.push((linked, cel));
        }
        let mask = start.selection().active().map(|mask| {
            let mut mask = mask.clone();
            mask.offset(dx, dy);
            mask
        });
        let linked = moves.len() > 1;
        self.apply(|sprite| {
            let mut area: Option<Rect> = None;
            let mut changed = false;
            for (linked, cel) in moves {
                if sprite.cel(linked, layer) == Some(&cel) {
                    continue;
                }
                let old = cel_move_bounds(sprite, linked, layer).expect("linked frames have cels");
                sprite.set_cel(linked, layer, cel)?;
                let new = cel_move_bounds(sprite, linked, layer).expect("the cel was set");
                let moved = union(old, new);
                area = Some(area.map_or(moved, |area| union(area, moved)));
                changed = true;
            }
            if let Some(mask) = mask
                && sprite.selection().mask != mask
            {
                sprite.set_selection(Selection {
                    mask,
                    visible: true,
                });
                changed = true;
            }
            Ok(changed.then(|| area_region(sprite, frame, area, linked)))
        })
    }

    /// Mirrors the selected pixels of a cel, like LibreSprite's flip
    /// command for the selection. Without a shown selection the whole cel
    /// is mirrored on the canvas. Exposed pixels of background layers take
    /// `background`. The selection is mirrored inside its bounds.
    pub fn flip_cel(
        &mut self,
        frame: u16,
        layer: LayerId,
        flip: Flip,
        background: Rgba,
    ) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        editable_layer(sprite, layer)?;
        let fill = background_value(sprite, frame, layer, background)?;
        let linked = linked_frames(sprite, frame, layer);
        self.apply(|sprite| {
            let mask = sprite.selection().active().cloned();
            let area = flip_pixels(sprite, frame, layer, flip, mask.as_ref(), &fill)?;
            let selection = sprite.selection().clone();
            if !selection.mask.is_empty() {
                sprite.set_selection(Selection {
                    mask: flip_mask(&selection.mask, flip),
                    ..selection
                });
            }
            let region = area_region(sprite, frame, area, linked.len() > 1);
            Ok((area.is_some() || *sprite.selection() != selection).then_some(region))
        })
    }

    /// Turns a cel and the shown selection a quarter or half turn on the
    /// canvas, like LibreSprite's rotate command for one cel.
    pub fn turn_cel(&mut self, frame: u16, layer: LayerId, turn: Turn) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        editable_layer(sprite, layer)?;
        if sprite.image(frame, layer).is_none() {
            return Ok(None);
        }
        let cels = turned_cels(sprite, frame, layer, turn)?;
        self.apply(|sprite| {
            for (linked, cel) in cels {
                sprite.set_cel(linked, layer, cel)?;
            }
            if let Some(mask) = sprite.selection().active() {
                let mask = turned_mask(sprite, mask, turn);
                sprite.set_selection(Selection {
                    mask,
                    visible: true,
                });
            }
            Ok(Some(Region::Document))
        })
    }

    /// Moves the shown selection without its pixels. It is an undo step
    /// that does not mark the document as changed.
    pub fn move_selection(&mut self, dx: i32, dy: i32) -> Result<Option<Edit>> {
        self.apply_selection(|sprite| {
            let Some(mut mask) = sprite.selection().active().cloned() else {
                return Ok(None);
            };
            if (dx, dy) == (0, 0) {
                return Ok(None);
            }
            mask.offset(dx, dy);
            sprite.set_selection(Selection {
                mask,
                visible: true,
            });
            Ok(Some(Region::Metadata))
        })
    }

    /// Moves the selected pixels of a cel by (`dx`, `dy`) inside the bounds
    /// of the selection, wrapping around them, like `cmd::ShiftMaskedCel`.
    pub fn shift_cel(
        &mut self,
        frame: u16,
        layer: LayerId,
        dx: i32,
        dy: i32,
    ) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        editable_layer(sprite, layer)?;
        let (Some(mask), Some(cel)) = (
            sprite.selection().active(),
            cel_bounds(sprite, frame, layer),
        ) else {
            return Ok(None);
        };
        let mut local = mask.clone();
        local.offset(-cel.x, -cel.y);
        let bounds = mask.bounds().expect("a shown mask has pixels");
        let fill = clear_value(sprite)[0];
        let linked = linked_frames(sprite, frame, layer).len() > 1;
        self.apply(|sprite| {
            let changed = sprite.edit_image::<Error>(frame, layer, |image| {
                Ok(shift_image_with_mask(image, &local, dx, dy, fill)?)
            })?;
            let area = intersect(bounds, cel);
            Ok(changed.then(|| area_region(sprite, frame, area, linked)))
        })
    }
}
