// SPDX-License-Identifier: GPL-2.0-only

//! Smart Object layers: an external source document placed through a 2D
//! transform. The layer's cels hold the rendered pixels; this module holds
//! the layer data and the transform maths.

use crate::convert::IndexedPalette;
use crate::rotate::{Flip, Turn, flip_image, parallelogram, rotsprite_image_subpixel, turn_image};
use crate::{Cel, CelData, Depth, Error, Image, LayerId, Rect, Result, Sprite};
use std::collections::{BTreeMap, BTreeSet};

mod pack;
mod properties;
pub mod tag_states;

pub use properties::{OVERRIDES_EXTENSION, PROPERTIES_EXTENSION};

/// Drawing tools on a Smart Object layer.
pub const DRAW_REFUSED: &str = "cannot draw on a smart object layer";
/// Script writes to a Smart Object layer's pixels.
pub const PIXELS_REFUSED: &str = "cannot modify pixels on a smart object layer";
/// A script creating a cel on a Smart Object layer.
pub const NEW_CEL_REFUSED: &str = "cannot create new cel on a smart object layer";
/// Flattening a sprite that has a Smart Object layer.
pub const FLATTEN_REFUSED: &str =
    "cannot flatten a sprite containing smart object layers without explicit rasterization";
/// Merging down from or into a Smart Object or reference layer.
pub const MERGE_REFUSED: &str = "cannot merge a smart object or reference layer";
/// Background conversions of a Smart Object or reference layer.
pub const BACKGROUND_REFUSED: &str = "cannot convert a smart object or reference layer";

/// Whether merges and background conversions must leave `layer` alone:
/// it is a Smart Object or reference layer.
pub fn protected_layer(layer: &crate::Layer) -> bool {
    layer.is_smart_object() || layer.flags().contains(crate::LayerFlag::Reference)
}

/// The status tip shown when a tool tries to change a Smart Object's pixels.
pub fn lockout_status(layer_name: &str) -> String {
    format!("Layer \"{layer_name}\" is a smart object and direct pixel editing is disabled")
}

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

impl TimelineMapping {
    /// Resolves a zero-based host frame. Negative indices wrap only in Loop mode.
    pub fn source_frame(self, host_frame: i32, source_frames: u16) -> Option<u16> {
        if source_frames == 0 {
            return None;
        }
        let count = i32::from(source_frames);
        Some(match self {
            Self::Loop => host_frame.rem_euclid(count),
            Self::Hold => host_frame.clamp(0, count - 1),
            Self::Fixed => 0,
        } as u16)
    }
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

impl FrameTransform {
    /// Turned `degrees` clockwise around the pivot: the angle wraps so that
    /// a whole turn is 0, then snaps.
    pub fn turned(self, degrees: f64) -> Self {
        Self {
            angle: turned_angle(self.angle, degrees),
            ..self
        }
    }

    /// Mirrored around the pivot: the flip toggles and a non-zero angle
    /// changes sign, so 180 becomes -180.
    pub fn mirrored(self, flip: Flip) -> Self {
        let mut mirrored = self;
        match flip {
            Flip::Horizontal => mirrored.flip_h = !mirrored.flip_h,
            Flip::Vertical => mirrored.flip_v = !mirrored.flip_v,
        }
        if mirrored.angle != 0.0 {
            mirrored.angle = -mirrored.angle;
        }
        mirrored
    }
}

/// `angle` plus `degrees`, wrapped to less than a whole turn either way and
/// snapped; a whole turn is 0.
pub fn turned_angle(angle: f64, degrees: f64) -> f64 {
    let wrapped = snap_affine((angle + degrees) % 360.0);
    if wrapped.abs() == 360.0 { 0.0 } else { wrapped }
}

/// A turn or mirror of the whole canvas.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CanvasChange {
    Turn(Turn),
    Flip(Flip),
}

impl CanvasChange {
    /// Where a `w` by `h` area at (`x`, `y`) of a `width` by `height` canvas
    /// lands.
    fn place(self, (width, height): (f64, f64), (x, y, w, h): (f64, f64, f64, f64)) -> (f64, f64) {
        match self {
            Self::Turn(Turn::Half) => (width - x - w, height - y - h),
            Self::Turn(Turn::Clockwise) => (height - y - h, x),
            Self::Turn(Turn::Counterclockwise) => (y, width - x - w),
            Self::Flip(Flip::Horizontal) => (width - x - w, y),
            Self::Flip(Flip::Vertical) => (x, height - y - h),
        }
    }

    /// `frame` turned or mirrored with the canvas, then moved so that it
    /// covers the area it covered before, turned or mirrored.
    fn frame(
        self,
        frame: FrameTransform,
        pivot: (f64, f64),
        (width, height): (u32, u32),
        canvas: (u16, u16),
    ) -> Result<FrameTransform> {
        let before = Transform { frame, pivot };
        let mut after = before;
        after.frame = match self {
            Self::Turn(turn) => frame.turned(f64::from(turn.degrees())),
            Self::Flip(flip) => frame.mirrored(flip),
        };
        let canvas = (f64::from(canvas.0), f64::from(canvas.1));
        let size = u16::try_from(width).ok().zip(u16::try_from(height).ok());
        let bounds = |transform: &Transform| match size {
            Some((w, h)) => transformed_bounds(w, h, transform),
            None => Ok(None),
        };
        let (dx, dy) = match (bounds(&before)?, bounds(&after)?) {
            (Some(old), Some(new)) => {
                let area = |rect: Rect| {
                    let (x, y) = (f64::from(rect.x), f64::from(rect.y));
                    (x, y, f64::from(rect.w), f64::from(rect.h))
                };
                let (x, y) = self.place(canvas, area(old));
                (x - f64::from(new.x), y - f64::from(new.y))
            }
            // Without a source size the position moves as a point.
            _ => {
                let (x, y) = frame.position;
                let (to_x, to_y) = self.place(canvas, (x, y, 0.0, 0.0));
                (to_x - x, to_y - y)
            }
        };
        after.frame.position.0 += dx;
        after.frame.position.1 += dy;
        Ok(after.frame)
    }
}

impl Transform {
    /// The canvas point a `width` by `height` source scales and turns
    /// around.
    pub fn pivot_point(&self, (width, height): (u32, u32)) -> (f64, f64) {
        let (x, y) = self.frame.position;
        (
            x + self.pivot.0 * f64::from(width),
            y + self.pivot.1 * f64::from(height),
        )
    }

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

/// When and how large the source file was when it was last loaded.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd)]
pub struct SourceStamp {
    /// Unix seconds; zero means never loaded.
    pub seconds: i64,
    /// The sub-second part of the modification time.
    pub nanos: u32,
    /// The file length in bytes; zero means unknown.
    pub length: u64,
}

impl SourceStamp {
    /// Whether a file with stamp `disk` has changed since this one: it is
    /// newer, or it has the same time and a different known length. A
    /// stamp of zero seconds always counts as changed.
    pub fn is_outdated_by(self, disk: Self) -> bool {
        self.seconds == 0
            || (disk.seconds, disk.nanos) > (self.seconds, self.nanos)
            || ((disk.seconds, disk.nanos) == (self.seconds, self.nanos)
                && self.length != 0
                && disk.length != self.length)
    }
}

/// The data of a Smart Object layer. The source is always an external
/// file; there is no embedded source. Every stored value is finite and
/// snapped.
#[derive(Clone, Debug, PartialEq)]
pub struct SmartObject {
    filepath: String,
    relative_path: String,
    transform: Transform,
    overrides: BTreeMap<u16, FrameTransform>,
    mapping: TimelineMapping,
    animation_states: String,
    source_size: (u32, u32),
    stamp: SourceStamp,
    had_cels: bool,
    baked_source_frames: u16,
    pending_frames: BTreeSet<u16>,
}

// Every stored float is finite, so equality is reflexive.
impl Eq for SmartObject {}

impl SmartObject {
    /// A Smart Object linked to `filepath` with the identity transform, a
    /// centred pivot, the Loop mapping and no frame overrides.
    pub fn new(filepath: impl Into<String>) -> Self {
        Self {
            filepath: filepath.into(),
            relative_path: String::new(),
            transform: Transform::default(),
            overrides: BTreeMap::new(),
            mapping: TimelineMapping::default(),
            animation_states: String::new(),
            source_size: (0, 0),
            stamp: SourceStamp::default(),
            had_cels: false,
            baked_source_frames: 0,
            pending_frames: BTreeSet::new(),
        }
    }

    pub fn filepath(&self) -> &str {
        &self.filepath
    }

    pub fn set_filepath(&mut self, filepath: impl Into<String>) {
        self.filepath = filepath.into();
    }

    /// The source path relative to the host's folder, or empty.
    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    pub fn set_relative_path(&mut self, path: impl Into<String>) {
        self.relative_path = path.into();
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

    /// Turns or mirrors the layer transform and every override with a
    /// `canvas` sized canvas, so that each covers the turned or mirrored
    /// area it covered before.
    pub fn change_canvas(&mut self, change: CanvasChange, canvas: (u16, u16)) -> Result<()> {
        let pivot = self.transform.pivot;
        let moved = |frame| change.frame(frame, pivot, self.source_size, canvas);
        let layer = moved(self.transform.frame)?;
        let overrides = self
            .overrides
            .iter()
            .map(|(&frame, &transform)| Ok((frame, moved(transform)?)))
            .collect::<Result<Vec<_>>>()?;
        self.set_transform(Transform {
            frame: layer,
            pivot,
        })?;
        for (frame, transform) in overrides {
            self.set_frame_override(frame, Some(transform))?;
        }
        Ok(())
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

    /// Stores `states` unchecked, as when reading a file. See
    /// [`tag_states::parse`] for the syntax check a reader applies.
    pub fn set_animation_states(&mut self, states: impl Into<String>) {
        self.animation_states = states.into();
    }

    /// Stores `states` after checking its syntax and that every cue names
    /// a tag of `source`, as an edit must.
    pub fn set_animation_states_for(&mut self, states: &str, source: &Sprite) -> Result<()> {
        tag_states::validate(states, source)?;
        self.animation_states = states.to_owned();
        Ok(())
    }

    /// The zero-based source frame shown at host frame `frame`. `cues` are
    /// this object's parsed tag states.
    fn source_frame_with(&self, cues: &[tag_states::Cue], frame: u16, source: &Sprite) -> u16 {
        tag_states::source_frame(cues, frame, self.mapping, source).unwrap_or_else(|| {
            self.mapping
                .source_frame(i32::from(frame), source.frames().len() as u16)
                .expect("source has at least one frame")
        })
    }

    /// The zero-based source frame shown at host frame `frame`, through the
    /// tag states or else the timeline mapping. A stored string that fails
    /// the syntax check counts as no states.
    pub fn map_frame(&self, frame: u16, source: &Sprite) -> Option<u16> {
        if source.frames().is_empty() {
            return None;
        }
        let cues = tag_states::parse(&self.animation_states).unwrap_or_default();
        Some(self.source_frame_with(&cues, frame, source))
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
        self.stamp.seconds
    }

    /// Sets the whole seconds, as stored in files, and clears the rest of
    /// the stamp.
    pub fn set_last_modified(&mut self, seconds: i64) {
        self.stamp = SourceStamp {
            seconds,
            ..SourceStamp::default()
        };
    }

    /// The source file's stamp when it was last loaded.
    pub fn source_stamp(&self) -> SourceStamp {
        self.stamp
    }

    pub fn set_source_stamp(&mut self, stamp: SourceStamp) {
        self.stamp = stamp;
    }

    /// Whether the layer ever had cels, so cleared cels are not recreated.
    pub fn had_cels(&self) -> bool {
        self.had_cels
    }

    pub fn set_had_cels(&mut self, had_cels: bool) {
        self.had_cels = had_cels;
    }
}

impl SmartObject {
    fn plain_timeline(&self) -> bool {
        self.overrides.is_empty() && self.animation_states.is_empty()
    }

    pub(crate) fn remap_frames(&mut self, origins: &[Option<u16>], populated: bool) {
        let mut overrides = BTreeMap::new();
        let mut pending = BTreeSet::new();
        for (new, origin) in origins.iter().copied().enumerate() {
            let new = new as u16;
            if let Some(old) = origin {
                if let Some(value) = self.overrides.get(&old) {
                    overrides.insert(new, *value);
                }
                if self.pending_frames.contains(&old) {
                    pending.insert(new);
                }
            } else if self.had_cels || populated {
                pending.insert(new);
            }
        }
        self.overrides = overrides;
        self.pending_frames = pending;
    }
}

pub(crate) type BakedSmartCels = BTreeMap<LayerId, BTreeMap<u16, Cel>>;

impl Sprite {
    /// What host frame `frame` of Smart Object `layer` would show drawn
    /// with `transform`, for a live preview that leaves the sprite alone.
    /// `None` when the source is empty or the layer is not a Smart Object.
    pub fn smart_object_preview(
        &self,
        layer: LayerId,
        frame: u16,
        source: &Self,
        transform: &Transform,
        quality: Quality,
    ) -> Result<Option<Rendered>> {
        let Some(object) = self
            .layer(layer)
            .and_then(|layer| layer.smart_object_data())
        else {
            return Ok(None);
        };
        let Some(mapped) = object.map_frame(frame, source) else {
            return Ok(None);
        };
        let image = source.render(mapped, None, false)?;
        let image = self.import_cel_image(
            frame,
            &image,
            IndexedPalette {
                palette: source.palette(mapped),
                transparent: source.transparent,
                background: false,
            },
        )?;
        render_transformed(&image, transform, quality, u32::from(self.transparent))
    }

    /// Rebuilds a Smart Object's existing cels from an explicitly loaded source.
    /// A never-populated layer initializes once.
    pub fn sync_smart_object_timeline(&mut self, layer: LayerId, source: &Self) -> Result<bool> {
        let object = self
            .layer(layer)
            .and_then(crate::Layer::smart_object_data)
            .ok_or(Error::Invalid("missing Smart Object layer"))?;
        self.rebuild_smart_object_cels(layer, source, object.clone(), None)
    }

    /// Edits the transform or mapping, keeping unaffected baked pixels.
    /// Use sync_smart_object_timeline when the source contents have changed.
    pub fn update_smart_object_timeline(
        &mut self,
        layer: LayerId,
        source: &Self,
        update: impl FnOnce(&mut SmartObject) -> Result<()>,
    ) -> Result<bool> {
        let old = self
            .layer(layer)
            .and_then(crate::Layer::smart_object_data)
            .ok_or(Error::Invalid("missing Smart Object layer"))?
            .clone();
        let mut updated = old.clone();
        update(&mut updated)?;
        // Replacing the properties never forgets that cels existed.
        updated.had_cels |= old.had_cels;
        updated.pending_frames.clone_from(&old.pending_frames);
        self.rebuild_smart_object_cels(layer, source, updated, Some(&old))
    }

    /// Draws host frame `frame` of Smart Object `layer` again as an
    /// unlinked cel, from source frame `linked` or else the frame it maps
    /// to; cels linked to it keep their pixels. A frame cleared after the
    /// layer had cels stays cleared. `false` when nothing was drawn.
    pub fn render_smart_object_frame(
        &mut self,
        layer: LayerId,
        frame: u16,
        source: &Self,
        linked: Option<u16>,
    ) -> Result<bool> {
        let mut object = self
            .layer(layer)
            .and_then(crate::Layer::smart_object_data)
            .ok_or(Error::Invalid("missing Smart Object layer"))?
            .clone();
        if usize::from(frame) >= self.frames().len() {
            return Ok(false);
        }
        let Some(mapped) = linked.or_else(|| object.map_frame(frame, source)) else {
            return Ok(false);
        };
        if usize::from(mapped) >= source.frames().len() {
            return Ok(false);
        }
        let existing = self.cel(frame, layer).cloned();
        let initialized =
            object.had_cels || self.frames().iter().any(|frame| frame.cel(layer).is_some());
        if existing.is_none() && initialized && !object.pending_frames.contains(&frame) {
            return Ok(false);
        }
        let image = source.render(mapped, None, false)?;
        let image = self.import_cel_image(
            frame,
            &image,
            IndexedPalette {
                palette: source.palette(mapped),
                transparent: source.transparent,
                background: false,
            },
        )?;
        let Some(rendered) = render_transformed(
            &image,
            &object.frame_transform(frame),
            Quality::RotSprite,
            u32::from(self.transparent),
        )?
        else {
            return Ok(false);
        };
        let position = |value: i32| {
            i16::try_from(value)
                .map_err(|_| Error::Invalid("Smart Object cel position is out of range"))
        };
        let mut cel = Cel::image(rendered.image);
        (cel.x, cel.y) = (position(rendered.x)?, position(rendered.y)?);
        if let Some(old) = &existing {
            cel.z = old.z;
            cel.opacity = old.opacity;
            cel.user_data.clone_from(&old.user_data);
        }
        let mut detached = Vec::new();
        for other in 0..self.frames().len() as u16 {
            if self
                .cel(other, layer)
                .is_some_and(|cel| cel.data == CelData::Link(frame))
            {
                let image = self.image(other, layer).expect("valid linked cel").clone();
                detached.push((other, image));
            }
        }
        for (other, image) in detached {
            let cel = self.frames[usize::from(other)]
                .cels
                .get_mut(&layer)
                .expect("linked cel exists");
            cel.data = CelData::Pixels(image);
        }
        self.frames[usize::from(frame)].cels.insert(layer, cel);
        object.pending_frames.remove(&frame);
        object.had_cels = true;
        object.source_size = (u32::from(source.width), u32::from(source.height));
        let stored = self
            .layers
            .iter_mut()
            .find(|entry| entry.id() == layer)
            .and_then(crate::Layer::smart_object_data_mut)
            .expect("Smart Object still exists");
        *stored = object;
        Ok(true)
    }

    /// Turns or mirrors the transforms of every Smart Object, locked ones
    /// included, with a canvas that was `canvas` pixels before the change;
    /// the cels are left as they are.
    pub fn change_smart_object_canvas(
        &mut self,
        change: CanvasChange,
        canvas: (u16, u16),
    ) -> Result<()> {
        let mut changed = Vec::new();
        for layer in &self.layers {
            if let Some(object) = layer.smart_object_data() {
                let mut object = object.clone();
                object.change_canvas(change, canvas)?;
                changed.push((layer.id(), object));
            }
        }
        for (id, object) in changed {
            let stored = self
                .layers
                .iter_mut()
                .find(|layer| layer.id() == id)
                .and_then(crate::Layer::smart_object_data_mut)
                .expect("Smart Object still exists");
            *stored = object;
        }
        Ok(())
    }

    /// Applies a transform edit without the source, using the baked pixels.
    /// Only positions may change: each cel moves by the change in its
    /// frame's placement. Any other change is refused and changes nothing.
    pub fn translate_smart_object_timeline(
        &mut self,
        layer: LayerId,
        update: impl FnOnce(&mut SmartObject) -> Result<()>,
    ) -> Result<bool> {
        let old = self
            .layer(layer)
            .and_then(crate::Layer::smart_object_data)
            .ok_or(Error::Invalid("missing Smart Object layer"))?
            .clone();
        let mut updated = old.clone();
        update(&mut updated)?;
        let refused = Error::Invalid("rotating or scaling a Smart Object needs its linked file");
        if (
            &updated.filepath,
            &updated.mapping,
            &updated.animation_states,
        ) != (&old.filepath, &old.mapping, &old.animation_states)
        {
            return Err(refused);
        }
        let mut moves = Vec::new();
        for frame in 0..self.frames().len() as u16 {
            let (before, after) = (old.frame_transform(frame), updated.frame_transform(frame));
            let mut moved = before;
            moved.frame.position = after.frame.position;
            if moved != after {
                return Err(refused);
            }
            let Some(cel) = self.cel(frame, layer) else {
                continue;
            };
            let (dx, dy) = placement_shift(old.source_size, &before, &after)?;
            if (dx, dy) != (0, 0) {
                let position = |value: i16, delta: i32| {
                    i16::try_from(i32::from(value) + delta)
                        .map_err(|_| Error::Invalid("Smart Object cel position is out of range"))
                };
                moves.push((frame, position(cel.x, dx)?, position(cel.y, dy)?));
            }
        }
        let current = self
            .layers
            .iter_mut()
            .find(|entry| entry.id() == layer)
            .and_then(crate::Layer::smart_object_data_mut)
            .expect("Smart Object still exists");
        let changed = *current != updated || !moves.is_empty();
        *current = updated;
        for (frame, x, y) in moves {
            let cel = self.frames[usize::from(frame)]
                .cels
                .get_mut(&layer)
                .expect("moved cel exists");
            (cel.x, cel.y) = (x, y);
        }
        Ok(changed)
    }

    fn rebuild_smart_object_cels(
        &mut self,
        layer: LayerId,
        source: &Self,
        mut object: SmartObject,
        reuse: Option<&SmartObject>,
    ) -> Result<bool> {
        let source_frames = source.frames().len() as u16;
        if source_frames == 0 {
            return Ok(false);
        }
        let initialized =
            object.had_cels || self.frames().iter().any(|frame| frame.cel(layer).is_some());
        let cues = tag_states::parse(&object.animation_states).unwrap_or_default();
        let mut rendered = BTreeMap::new();
        let mut anchors = BTreeMap::new();
        let mut updates = Vec::new();
        let mut rewritten = BTreeSet::new();
        for frame in 0..self.frames().len() as u16 {
            let existing = self.cel(frame, layer);
            if initialized && existing.is_none() && !object.pending_frames.contains(&frame) {
                continue;
            }
            let mapped = object.source_frame_with(&cues, frame, source);
            // Only a plain timeline records anchors.
            let cel = if let Some((earlier, x, y)) = anchors.get(&mapped) {
                let mut cel = existing.cloned().unwrap_or_else(|| Cel {
                    x: *x,
                    y: *y,
                    z: 0,
                    opacity: 255,
                    data: CelData::Link(*earlier),
                    user_data: Default::default(),
                });
                (cel.x, cel.y, cel.data) = (*x, *y, CelData::Link(*earlier));
                cel
            } else {
                let transform = object.frame_transform(frame);
                let can_reuse = reuse.is_some_and(|old| {
                    old.filepath == object.filepath
                        && old.baked_source_frames == source_frames
                        // Reuse needs equal tag states, so the old frame uses the same cues.
                        && old.source_frame_with(&cues, frame, source) == mapped
                        && old.frame_transform(frame) == transform
                        && old.animation_states == object.animation_states
                });
                if can_reuse
                    && !object.plain_timeline()
                    && let Some(old) = existing
                {
                    // An unchanged frame keeps its cel, links included, unless
                    // the frame it links to is rendered again.
                    let mut cel = old.clone();
                    if let CelData::Link(target) = cel.data
                        && rewritten.contains(&target)
                    {
                        let image = self.image(frame, layer).expect("valid baked cel");
                        cel.data = CelData::Pixels(image.clone());
                    }
                    object.pending_frames.remove(&frame);
                    if existing != Some(&cel) {
                        rewritten.insert(frame);
                        updates.push((frame, cel));
                    }
                    continue;
                }
                let rendered_cel = if can_reuse && let Some(old) = existing {
                    let image = self.image(frame, layer).expect("valid baked cel");
                    (image.clone(), old.x, old.y)
                } else {
                    let source_image = match rendered.entry(mapped) {
                        std::collections::btree_map::Entry::Occupied(value) => value.into_mut(),
                        std::collections::btree_map::Entry::Vacant(slot) => {
                            slot.insert(source.render(mapped, None, false)?)
                        }
                    };
                    let image = self.import_cel_image(
                        frame,
                        source_image,
                        IndexedPalette {
                            palette: source.palette(mapped),
                            transparent: source.transparent,
                            background: false,
                        },
                    )?;
                    let Some(image) = render_transformed(
                        &image,
                        &transform,
                        Quality::RotSprite,
                        u32::from(self.transparent),
                    )?
                    else {
                        continue;
                    };
                    let x = i16::try_from(image.x)
                        .map_err(|_| Error::Invalid("Smart Object cel position is out of range"))?;
                    let y = i16::try_from(image.y)
                        .map_err(|_| Error::Invalid("Smart Object cel position is out of range"))?;
                    (image.image, x, y)
                };
                let (image, x, y) = rendered_cel;
                if object.plain_timeline() {
                    anchors.insert(mapped, (frame, x, y));
                }
                let mut cel = Cel::image(image);
                (cel.x, cel.y) = (x, y);
                if let Some(old) = existing {
                    cel.z = old.z;
                    cel.opacity = old.opacity;
                    cel.user_data = old.user_data.clone();
                }
                cel
            };
            object.pending_frames.remove(&frame);
            if existing != Some(&cel) {
                if existing.is_none_or(|old| old.data != cel.data) {
                    rewritten.insert(frame);
                }
                updates.push((frame, cel));
            }
        }
        object.baked_source_frames = source_frames;
        object.source_size = (u32::from(source.width), u32::from(source.height));
        object.had_cels = initialized || !updates.is_empty();
        let current = self
            .layers
            .iter_mut()
            .find(|entry| entry.id() == layer)
            .and_then(crate::Layer::smart_object_data_mut)
            .expect("Smart Object still exists");
        let changed = *current != object || !updates.is_empty();
        *current = object;
        for (frame, cel) in updates {
            self.frames[usize::from(frame)].cels.insert(layer, cel);
        }
        Ok(changed)
    }

    pub(crate) fn baked_plain_smart_cels(&self) -> BakedSmartCels {
        let mut result = BTreeMap::new();
        for layer in &self.layers {
            let Some(object) = layer
                .smart_object_data()
                .filter(|object| object.plain_timeline())
            else {
                continue;
            };
            let mut cached = BTreeMap::new();
            let id = layer.id();
            for (index, frame) in self.frames.iter().enumerate() {
                let host = index as u16;
                if let (Some(cel), Some(mapped)) = (
                    frame.cel(id),
                    object
                        .mapping
                        .source_frame(i32::from(host), object.baked_source_frames),
                ) && let std::collections::btree_map::Entry::Vacant(slot) = cached.entry(mapped)
                    && let Some(image) = self.image(host, id)
                {
                    let mut cached_cel = cel.clone();
                    cached_cel.data = CelData::Pixels(image.clone());
                    slot.insert(cached_cel);
                }
            }
            result.insert(id, cached);
        }
        result
    }

    pub(crate) fn remap_smart_cels(&mut self, origins: &[Option<u16>], mut baked: BakedSmartCels) {
        for layer in &mut self.layers {
            let id = layer.id();
            let Some(object) = layer.smart_object_data_mut() else {
                continue;
            };
            let populated = self.frames.iter().any(|frame| frame.cel(id).is_some());
            object.remap_frames(origins, populated);
            let Some(cached) = baked.remove(&id) else {
                continue;
            };
            let mut anchors = BTreeMap::new();
            for (index, frame) in self.frames.iter_mut().enumerate() {
                let host = index as u16;
                let existing = frame.cel(id);
                if existing.is_none() && !object.pending_frames.contains(&host) {
                    continue;
                }
                let Some(mapped) = object
                    .mapping
                    .source_frame(i32::from(host), object.baked_source_frames)
                else {
                    continue;
                };
                let Some(mut cel) = cached.get(&mapped).cloned() else {
                    continue;
                };
                if let Some(old) = existing {
                    cel.z = old.z;
                    cel.opacity = old.opacity;
                    cel.user_data.clone_from(&old.user_data);
                }
                match anchors.entry(mapped) {
                    std::collections::btree_map::Entry::Occupied(anchor) => {
                        cel.data = CelData::Link(*anchor.get());
                    }
                    std::collections::btree_map::Entry::Vacant(anchor) => {
                        anchor.insert(host);
                    }
                }
                frame.cels.insert(id, cel);
                object.pending_frames.remove(&host);
            }
        }
    }
}

/// How far a cel drawn with `before` moves when drawn with `after`.
fn placement_shift(
    (width, height): (u32, u32),
    before: &Transform,
    after: &Transform,
) -> Result<(i32, i32)> {
    if let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height))
        && width > 0
        && height > 0
        && let (Some(old), Some(new)) = (
            transformed_bounds(width, height, before)?,
            transformed_bounds(width, height, after)?,
        )
    {
        return Ok((new.x - old.x, new.y - old.y));
    }
    let floor = |value: f64| value.floor() as i32;
    Ok((
        floor(after.frame.position.0) - floor(before.frame.position.0),
        floor(after.frame.position.1) - floor(before.frame.position.1),
    ))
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
        corners: [(f64, f64); 4],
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
            let corners = corners.map(|(x, y)| (x - left, y - top));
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
        |dst, src, corners| {
            rotsprite_image_subpixel(dst, src, None, corners, mask_color, mask_color)
        },
    )
}

/// [`render_transformed`] with the RotSprite step given, so its failure can
/// be tested.
fn render_with(
    source: &Image,
    transform: &Transform,
    quality: Quality,
    mask_color: u32,
    rotsprite: impl FnOnce(&mut Image, &Image, [(f64, f64); 4]) -> Result<()>,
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
                let corners = corners.map(|(x, y)| (x.round() as i32, y.round() as i32));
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
    fn quality_render_preserves_fractional_corners() {
        let transform = Transform {
            frame: FrameTransform {
                position: (3.25, 2.75),
                angle: 30.0,
                ..FrameTransform::default()
            },
            ..Transform::default()
        };
        let source = square();
        let plan = analyze(source.width(), source.height(), &transform)
            .unwrap()
            .unwrap()
            .plan;
        let Plan::Arbitrary { bounds, corners } = plan else {
            panic!("expected arbitrary rotation");
        };
        assert!(
            corners
                .iter()
                .any(|&(x, y)| x.fract() != 0.0 || y.fract() != 0.0)
        );

        let mut expected = Image::blank(bounds.w, bounds.h, source.depth(), 0).unwrap();
        rotsprite_image_subpixel(&mut expected, &source, None, corners, 0, 0).unwrap();
        let rendered = render_transformed(&source, &transform, Quality::RotSprite, 0)
            .unwrap()
            .unwrap();
        assert_eq!(rendered.image, expected);

        let mut rounded = Image::blank(bounds.w, bounds.h, source.depth(), 0).unwrap();
        let rounded_corners = corners.map(|(x, y)| (x.round(), y.round()));
        rotsprite_image_subpixel(&mut rounded, &source, None, rounded_corners, 0, 0).unwrap();
        assert_ne!(rendered.image, rounded);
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
