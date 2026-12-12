// SPDX-License-Identifier: GPL-2.0-only

//! Smart Object canvas handles: where they are, and the Move, Rotate and
//! Scale drags with a live preview that is refined once the pointer rests.

use crate::view::TiledAxis;
use pixelee_codecs::{Error, Result};
use pixelee_core::smart_object::{Quality, Transform};
use pixelee_core::{
    CelRef, CelTarget, GroupExpansion, Image, Layer, LayerId, LinkedCels, Rect, SmartObject, Sprite,
};
use pixelee_editor::commands::smart_object::{SmartTransform, TransformScope};
use pixelee_editor::smart_object::{Sources, resolve_source_path};
use pixelee_editor::{Document, Edit};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The side of the Rotate and Scale handles at GUI scale 1.
pub const HANDLE_SIZE: f32 = 9.0;
/// Pointer moves closer together than this share one preview.
pub const THROTTLE: Duration = Duration::from_millis(5);
/// After this long without pointer moves the preview is drawn with RotSprite.
pub const REFINE_DELAY: Duration = Duration::from_millis(50);
/// The smallest and largest ratio one Scale drag applies.
pub const RATIO_LIMITS: (f64, f64) = (0.05, 16.0);

/// One of the handles of the active Smart Object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Handle {
    /// The cel bounds.
    Move,
    Rotate,
    Scale,
}

/// How the canvas is shown, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub size: [f32; 2],
    pub zoom: f32,
    /// The sprite centre's offset from the viewport centre.
    pub scroll: [f32; 2],
    /// Tiled copies are drawn around the sprite; handles stay on the sprite.
    pub tiled: TiledAxis,
    pub gui_scale: f32,
}

impl Viewport {
    /// The screen point of sprite point `point` in a sprite of `size`.
    pub fn to_screen(&self, size: (u16, u16), (x, y): (f64, f64)) -> [f32; 2] {
        [
            self.size[0] * 0.5 + self.scroll[0] + (x as f32 - f32::from(size.0) * 0.5) * self.zoom,
            self.size[1] * 0.5 + self.scroll[1] + (y as f32 - f32::from(size.1) * 0.5) * self.zoom,
        ]
    }

    /// The sprite point under screen point `point`.
    pub fn to_sprite(&self, size: (u16, u16), point: [f32; 2]) -> (f64, f64) {
        let axis = |screen: f32, half_view: f32, scroll: f32, side: u16| {
            f64::from((screen - half_view - scroll) / self.zoom + f32::from(side) * 0.5)
        };
        (
            axis(point[0], self.size[0] * 0.5, self.scroll[0], size.0),
            axis(point[1], self.size[1] * 0.5, self.scroll[1], size.1),
        )
    }
}

/// An area of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl ScreenRect {
    fn around(center: [f32; 2], size: f32) -> Self {
        let half = size * 0.5;
        Self {
            min: [center[0] - half, center[1] - half],
            max: [center[0] + half, center[1] + half],
        }
    }

    /// The part inside a viewport of `size`, if any.
    fn clip(self, size: [f32; 2]) -> Option<Self> {
        let min = [self.min[0].max(0.0), self.min[1].max(0.0)];
        let max = [self.max[0].min(size[0]), self.max[1].min(size[1])];
        (min[0] < max[0] && min[1] < max[1]).then_some(Self { min, max })
    }

    pub fn contains(&self, point: [f32; 2]) -> bool {
        (self.min[0]..=self.max[0]).contains(&point[0])
            && (self.min[1]..=self.max[1]).contains(&point[1])
    }
}

/// What the frontend knows about the editor around the canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    /// The Move tool is active.
    pub move_tool: bool,
    /// The document cannot be changed.
    pub read_only: bool,
    /// The Timeline is shown, so its range is in use.
    pub timeline_visible: bool,
}

/// The handles shown on the active Smart Object, clipped to the viewport.
#[derive(Clone, Debug, PartialEq)]
pub struct Handles {
    pub layer: LayerId,
    pub frame: u16,
    /// `None` while a range is in use; dragging the body then moves the
    /// range's cels.
    pub body: Option<ScreenRect>,
    pub rotate: Option<ScreenRect>,
    pub scale: Option<ScreenRect>,
}

impl Handles {
    /// The handle under `point`; Rotate and Scale win over the body.
    pub fn hit(&self, point: [f32; 2]) -> Option<Handle> {
        [
            (self.rotate, Handle::Rotate),
            (self.scale, Handle::Scale),
            (self.body, Handle::Move),
        ]
        .into_iter()
        .find_map(|(area, handle)| area.filter(|area| area.contains(point)).map(|_| handle))
    }
}

/// The active Smart Object and frame when its handles are offered: the
/// Move tool is active, the document can change, and the layer is visible,
/// editable and movable through its groups, with a cel on the active frame.
fn anchor(document: &Document, context: Context) -> Option<(LayerId, u16)> {
    if !context.move_tool || context.read_only {
        return None;
    }
    let (layer, frame) = (document.layer()?, document.frame());
    let sprite = document.sprite();
    let states = sprite.layer_states();
    let state = states.iter().find(|state| state.layer.id() == layer)?;
    (state.layer.is_smart_object()
        && CelTarget::Move.accepts(state)
        && sprite.cel(frame, layer).is_some())
    .then_some((layer, frame))
}

fn cel_bounds(sprite: &Sprite, frame: u16, layer: LayerId) -> Option<Rect> {
    let cel = sprite.cel(frame, layer)?;
    let image = sprite.image(frame, layer)?;
    Some(Rect {
        x: i32::from(cel.x),
        y: i32::from(cel.y),
        w: image.width(),
        h: image.height(),
    })
}

/// The handles of the active Smart Object, following `drag`'s preview.
pub fn handles(
    document: &Document,
    context: Context,
    viewport: &Viewport,
    drag: Option<&HandleDrag>,
) -> Option<Handles> {
    let (layer, frame) = anchor(document, context)?;
    let sprite = document.sprite();
    let bounds = drag
        .and_then(|drag| drag.preview_bounds(layer))
        .or_else(|| cel_bounds(sprite, frame, layer))?;
    let size = (sprite.width, sprite.height);
    let left_top = (f64::from(bounds.x), f64::from(bounds.y));
    let right_bottom = (
        f64::from(bounds.x) + f64::from(bounds.w),
        f64::from(bounds.y) + f64::from(bounds.h),
    );
    let body = ScreenRect {
        min: viewport.to_screen(size, left_top),
        max: viewport.to_screen(size, right_bottom),
    };
    let side = HANDLE_SIZE * viewport.gui_scale;
    let top_centre = [(body.min[0] + body.max[0]) * 0.5, body.min[1]];
    let rotate = ScreenRect::around([top_centre[0], top_centre[1] - 2.0 * side], side);
    let scale = ScreenRect::around(body.max, side);
    let range = context.timeline_visible && document.range().is_some();
    Some(Handles {
        layer,
        frame,
        body: body.clip(viewport.size).filter(|_| !range),
        rotate: rotate.clip(viewport.size),
        scale: scale.clip(viewport.size),
    })
}

/// A preview drawn in place of a cel during a drag.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub layer: LayerId,
    pub frame: u16,
    pub image: Arc<Image>,
    pub x: i32,
    pub y: i32,
}

/// Wheel bindings, which a handle drag partly blocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WheelAction {
    Zoom,
    Scroll,
    Frame,
    Layer,
    Tool,
}

/// One Smart Object a drag changes.
struct Target {
    layer: LayerId,
    frames: Vec<u16>,
    /// Its transform on the active frame.
    base: Transform,
    source: Option<Arc<Sprite>>,
}

/// A Move, Rotate or Scale drag. The document is left alone until
/// [`HandleDrag::commit`]; dropping the drag cancels it.
pub struct HandleDrag {
    handle: Handle,
    anchor: (LayerId, u16),
    range: bool,
    targets: Vec<Target>,
    /// The anchor's cel, moved as it is during a Move.
    cached: Option<(Arc<Image>, i32, i32)>,
    pivot: (f64, f64),
    start: (f64, f64),
    current: (f64, f64),
    last_input: Instant,
    last_render: Option<Instant>,
    pending: bool,
    refined: bool,
    previews: Vec<Preview>,
}

impl HandleDrag {
    /// Starts dragging `handle` from sprite point `at`. Move needs no
    /// source and is not offered while a range is in use; Rotate and Scale
    /// need the active Smart Object's source, and skip other targets whose
    /// source cannot be loaded.
    pub fn begin(
        document: &Document,
        context: Context,
        handle: Handle,
        at: (f64, f64),
        now: Instant,
        sources: Sources,
    ) -> Result<Self> {
        let (layer, frame) =
            anchor(document, context).ok_or(Error::Invalid("no Smart Object handles here"))?;
        let sprite = document.sprite();
        let range = context.timeline_visible.then(|| document.range()).flatten();
        if handle == Handle::Move && range.is_some() {
            return Err(Error::Invalid("the range moves its cels instead"));
        }
        let mut chosen = match range {
            Some(range) => handle_targets(sprite, range),
            None => Vec::new(),
        };
        match chosen.iter_mut().find(|(target, _)| *target == layer) {
            Some((_, frames)) if !frames.contains(&frame) => frames.push(frame),
            Some(_) => {}
            None => chosen.insert(0, (layer, vec![frame])),
        }
        let Sources {
            cache,
            files,
            host_folder,
        } = sources;
        let mut targets = Vec::new();
        for (target, frames) in chosen {
            let Some(object) = sprite.layer(target).and_then(Layer::smart_object_data) else {
                continue;
            };
            let source = match handle {
                Handle::Move => None,
                _ => {
                    let path = resolve_source_path(object, host_folder, files);
                    match cache.source(&path, files) {
                        Ok((source, _)) => Some(source),
                        Err(error) if target == layer => return Err(error),
                        Err(_) => continue,
                    }
                }
            };
            targets.push(Target {
                layer: target,
                frames,
                base: object.frame_transform(frame),
                source,
            });
        }
        let anchor_target = targets
            .iter()
            .find(|target| target.layer == layer)
            .ok_or(Error::Invalid("no Smart Object handles here"))?;
        let pivot = match &anchor_target.source {
            Some(source) => anchor_target
                .base
                .pivot_point((u32::from(source.width), u32::from(source.height))),
            None => (0.0, 0.0),
        };
        let cached = match handle {
            Handle::Move => {
                let image = sprite.image(frame, layer).cloned().map(Arc::new);
                let cel = sprite.cel(frame, layer);
                image
                    .zip(cel)
                    .map(|(image, cel)| (image, i32::from(cel.x), i32::from(cel.y)))
            }
            _ => None,
        };
        Ok(Self {
            handle,
            anchor: (layer, frame),
            range: range.is_some(),
            targets,
            cached,
            pivot,
            start: at,
            current: at,
            last_input: now,
            last_render: None,
            pending: false,
            refined: false,
            previews: Vec::new(),
        })
    }

    pub fn handle(&self) -> Handle {
        self.handle
    }

    /// The pointer moved to sprite point `at`. Returns whether the preview
    /// changed; moves within [`THROTTLE`] of the last preview wait for
    /// [`HandleDrag::poll`].
    pub fn drag(&mut self, document: &Document, at: (f64, f64), now: Instant) -> Result<bool> {
        self.current = at;
        self.last_input = now;
        self.pending = true;
        self.refined = false;
        if self
            .last_render
            .is_some_and(|last| now.saturating_duration_since(last) < THROTTLE)
        {
            return Ok(false);
        }
        self.render(document, Quality::Fast, now)?;
        Ok(true)
    }

    /// Draws a waiting preview once the throttle allows, and the RotSprite
    /// preview once the pointer has rested for [`REFINE_DELAY`]. Returns
    /// whether the preview changed.
    pub fn poll(&mut self, document: &Document, now: Instant) -> Result<bool> {
        let ready = self
            .last_render
            .is_none_or(|last| now.saturating_duration_since(last) >= THROTTLE);
        if self.pending && ready {
            self.render(document, Quality::Fast, now)?;
            return Ok(true);
        }
        let rested = now.saturating_duration_since(self.last_input) >= REFINE_DELAY;
        if !self.refined && rested && self.handle != Handle::Move && self.last_render.is_some() {
            self.render(document, Quality::RotSprite, now)?;
            self.refined = true;
            return Ok(true);
        }
        Ok(false)
    }

    /// Whether the preview is drawn at full quality.
    pub fn refined(&self) -> bool {
        self.refined
    }

    /// The previews to draw in place of their cels; empty before the first
    /// move.
    pub fn previews(&self) -> &[Preview] {
        &self.previews
    }

    fn preview_bounds(&self, layer: LayerId) -> Option<Rect> {
        let preview = self
            .previews
            .iter()
            .find(|preview| preview.layer == layer)?;
        Some(Rect {
            x: preview.x,
            y: preview.y,
            w: preview.image.width(),
            h: preview.image.height(),
        })
    }

    /// Whole pixels moved since the drag began.
    fn shift(&self) -> (i32, i32) {
        (
            (self.current.0 - self.start.0).round() as i32,
            (self.current.1 - self.start.1).round() as i32,
        )
    }

    /// Degrees turned around the pivot since the drag began, clockwise.
    fn angle(&self) -> f64 {
        let towards = |(x, y): (f64, f64)| (y - self.pivot.1).atan2(x - self.pivot.0);
        let turned = (towards(self.current) - towards(self.start)).to_degrees();
        let turned = (turned + 180.0).rem_euclid(360.0) - 180.0;
        if turned.is_finite() { turned } else { 0.0 }
    }

    /// The uniform scale ratio since the drag began, within
    /// [`RATIO_LIMITS`].
    fn ratio(&self) -> f64 {
        let distance = |(x, y): (f64, f64)| (x - self.pivot.0).hypot(y - self.pivot.1);
        let start = distance(self.start);
        if start < 1e-9 {
            return 1.0;
        }
        (distance(self.current) / start).clamp(RATIO_LIMITS.0, RATIO_LIMITS.1)
    }

    /// The transform change a Rotate or Scale drag makes so far.
    fn change(&self) -> Option<SmartTransform> {
        match self.handle {
            Handle::Move => None,
            Handle::Rotate => Some(SmartTransform::Rotate(self.angle())),
            Handle::Scale => Some(SmartTransform::Scale(self.ratio())),
        }
    }

    fn render(&mut self, document: &Document, quality: Quality, now: Instant) -> Result<()> {
        self.pending = false;
        self.last_render = Some(now);
        if let Some((image, x, y)) = &self.cached {
            let (dx, dy) = self.shift();
            self.previews = vec![Preview {
                layer: self.anchor.0,
                frame: self.anchor.1,
                image: image.clone(),
                x: x + dx,
                y: y + dy,
            }];
            return Ok(());
        }
        let Some(change) = self.change() else {
            return Ok(());
        };
        let sprite = document.sprite();
        let frame = self.anchor.1;
        let mut previews = Vec::new();
        for target in &self.targets {
            let Some(source) = &target.source else {
                continue;
            };
            // Only the active frame is previewed, where the drag changes it.
            if !target.frames.contains(&frame) {
                continue;
            }
            let transform = Transform {
                frame: change.frame(target.base.frame),
                pivot: target.base.pivot,
            };
            if let Some(rendered) =
                sprite.smart_object_preview(target.layer, frame, source, &transform, quality)?
            {
                previews.push(Preview {
                    layer: target.layer,
                    frame,
                    image: Arc::new(rendered.image),
                    x: rendered.x,
                    y: rendered.y,
                });
            }
        }
        self.previews = previews;
        Ok(())
    }

    /// The status bar text, in LibreSprite's style.
    pub fn status(&self) -> String {
        let base = self
            .targets
            .iter()
            .find(|target| target.layer == self.anchor.0)
            .map_or_else(Default::default, |target| target.base.frame);
        match self.handle {
            Handle::Move => {
                let (dx, dy) = self.shift();
                let (image, x, y) = match &self.cached {
                    Some((image, x, y)) => ((image.width(), image.height()), *x, *y),
                    None => ((0, 0), 0, 0),
                };
                format!(
                    ":pos: {} {} :start: {x} {y} :size: {} {} :delta: {dx} {dy}",
                    x + dx,
                    y + dy,
                    image.0,
                    image.1
                )
            }
            Handle::Rotate => {
                let frame = SmartTransform::Rotate(self.angle()).frame(base);
                format!(":angle: {:.1}", frame.angle)
            }
            Handle::Scale => {
                let frame = SmartTransform::Scale(self.ratio()).frame(base);
                format!(
                    ":scale: {:.2}% {:.2}%",
                    frame.scale.0 * 100.0,
                    frame.scale.1 * 100.0
                )
            }
        }
    }

    /// Whether a wheel binding works during the drag: zoom and scrolling
    /// do, while changing the frame, the layer or the tool does not.
    pub fn wheel_allowed(action: WheelAction) -> bool {
        matches!(action, WheelAction::Zoom | WheelAction::Scroll)
    }

    /// Ends the drag as one undo step, or none when nothing moved. Move
    /// shifts the active frame's transform, keeping baked pixels when the
    /// source is missing; Rotate and Scale change every target frame.
    pub fn commit(self, document: &mut Document, sources: Sources) -> Result<Option<Edit>> {
        let (layer, frame) = self.anchor;
        match self.change() {
            None => {
                let (dx, dy) = self.shift();
                if (dx, dy) == (0, 0) {
                    return Ok(None);
                }
                let per_frame = document.sprite().frames().len() > 1;
                document.edit_smart_object(layer, sources, |object| {
                    move_object(object, frame, per_frame, (f64::from(dx), f64::from(dy)))
                })
            }
            Some(change) => {
                let unchanged = match change {
                    SmartTransform::Rotate(angle) => angle == 0.0,
                    SmartTransform::Scale(ratio) => ratio == 1.0,
                    _ => false,
                };
                if unchanged {
                    return Ok(None);
                }
                let frames: Vec<(LayerId, Vec<u16>)> = self
                    .targets
                    .iter()
                    .map(|target| (target.layer, target.frames.clone()))
                    .collect();
                let scope = match self.range {
                    true => TransformScope::Frames(&frames),
                    false => TransformScope::Cel { layer, frame },
                };
                document.finish();
                document
                    .session_mut()
                    .transform_smart_objects(scope, change, sources)
            }
        }
    }
}

/// Moves the transform `frame` is drawn with: its override on a sprite
/// with several frames, otherwise the layer transform and any frame 0
/// override.
fn move_object(
    object: &mut SmartObject,
    frame: u16,
    per_frame: bool,
    (dx, dy): (f64, f64),
) -> pixelee_core::Result<()> {
    let shifted = |mut transform: pixelee_core::smart_object::FrameTransform| {
        transform.position = (transform.position.0 + dx, transform.position.1 + dy);
        transform
    };
    if per_frame {
        let moved = shifted(object.frame_transform(frame).frame);
        return object.set_frame_override(frame, Some(moved));
    }
    let mut transform = object.transform();
    transform.frame = shifted(transform.frame);
    object.set_transform(transform)?;
    if let Some(first) = object.frame_override(0) {
        object.set_frame_override(0, Some(shifted(first)))?;
    }
    Ok(())
}

/// The Smart Objects a handle drag over `range` changes: every selected
/// group adds all its descendants, and each visible, editable, movable
/// Smart Object other than the background takes every selected frame with
/// a cel.
fn handle_targets(sprite: &Sprite, range: &pixelee_core::CelRange) -> Vec<(LayerId, Vec<u16>)> {
    let cels = range.cels_where(
        sprite,
        GroupExpansion::All,
        LinkedCels::EachFrame,
        |state| CelTarget::Move.accepts(state) && state.layer.is_smart_object(),
    );
    let mut targets: Vec<(LayerId, Vec<u16>)> = Vec::new();
    for CelRef { layer, frame } in cels {
        match targets.iter_mut().find(|(target, _)| *target == layer) {
            Some((_, frames)) => frames.push(frame),
            None => targets.push((layer, vec![frame])),
        }
    }
    targets
}
