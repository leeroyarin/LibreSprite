// SPDX-License-Identifier: GPL-2.0-only

//! Edits over a timeline cel range, each one undo step, as in the aseprite2
//! multi-cel commands. Callers route through [`CelRange::routed`] first.

use std::collections::BTreeSet;
use std::convert::Infallible;

use pixelee_codecs::{Error, Result};
use pixelee_core::rotate::{Flip, Turn, shift_image_with_mask};
use pixelee_core::smart_object::FrameTransform;
use pixelee_core::{
    Cel, CelRange, CelRef, CelTarget, GroupExpansion, Ink, InkPaint, Layer, LayerFlag, LayerId,
    LinkedCels, Mask, Rect, Rgba, Selection, SmartObject, Sprite, TiledMode,
};

use crate::commands::clipboard::{clear_mask, clear_value};
use crate::commands::transform::{
    area_region, background_value, flip_mask, flip_pixels, intersect, linked_cel_frames,
    linked_frames, position, turned_cels, turned_mask,
};
use crate::session::{cel_bounds, cel_move_bounds, clip, paint_region, union};
use crate::{Edit, Region, Session};

pub(crate) const LOCKED: &str = "All selected layers are locked";

/// The result of [`Session::cut_range`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeCut {
    pub edit: Option<Edit>,
    /// A locked layer had a cel in the range and was left alone, so the
    /// frontend shows "There are locked layers".
    pub locked_layers: bool,
}

/// The grid a range move snaps to: `grid` when both the selection and the
/// document snap flags are on and the grid has a size.
pub fn move_snap(selection_snap: bool, document_snap: bool, grid: Rect) -> Option<Rect> {
    (selection_snap && document_snap && grid.w > 0 && grid.h > 0).then_some(grid)
}

/// Why a Move over `range` cannot start, or `None` when some target can move.
pub(crate) fn range_movement_error(
    sprite: &Sprite,
    range: &CelRange,
    active: Option<LayerId>,
    frame: u16,
) -> Option<String> {
    range
        .primary(sprite, active, frame, CelTarget::Move)
        .is_none()
        .then(|| move_tip(sprite, active))
}

/// The tip for a range with nothing to move, in LibreSprite's order for the
/// active layer, which is checked through its groups.
fn move_tip(sprite: &Sprite, active: Option<LayerId>) -> String {
    let states = sprite.layer_states();
    let Some(state) = states
        .iter()
        .find(|state| Some(state.layer.id()) == active && !state.layer.is_group())
    else {
        return "Nothing to move".into();
    };
    let layer = state.layer;
    if layer.background() {
        "The background layer cannot be moved".into()
    } else if !state.visible {
        format!("Layer '{}' is hidden", layer.name())
    } else if !state.editable || layer.flags().contains(LayerFlag::LockMovement) {
        format!("Layer '{}' is locked", layer.name())
    } else {
        "Nothing to move".into()
    }
}

/// The quarter or half turn for `degrees`, or `None` for whole turns. Other
/// angles cannot turn normal cels or the sprite and fail with aseprite2's
/// message, before anything changes.
pub fn turn_for(degrees: f64) -> Result<Option<Turn>> {
    let quarters = degrees / 90.0;
    if !quarters.is_finite() || quarters.fract() != 0.0 {
        return Err(Error::Unsupported(format!(
            "Invalid angle {degrees} specified to rotate the image"
        )));
    }
    Ok(match (quarters as i64).rem_euclid(4) {
        0 => None,
        1 => Some(Turn::Clockwise),
        2 => Some(Turn::Half),
        _ => Some(Turn::Counterclockwise),
    })
}

impl Session {
    /// Moves every movable cel of `range` by (`dx`, `dy`) from where it was
    /// when the open gesture began. Pixels shared by linked frames move once,
    /// together with every frame that shows them, and a shown selection
    /// moves too. With `snap`, the primary cel lands on the closest grid
    /// vertex and the other targets keep their offset from it.
    ///
    /// A Smart Object moves through its transform, with its baked cels
    /// shifted to match, so no source is needed: when the range selects
    /// every frame its layer transform and every override move, otherwise
    /// each selected frame with a cel gets an override, linked or not.
    pub fn move_range(
        &mut self,
        range: &CelRange,
        active: Option<LayerId>,
        frame: u16,
        dx: i32,
        dy: i32,
        snap: Option<Rect>,
    ) -> Result<Option<Edit>> {
        let start = self.gesture_start();
        let primary = range
            .primary(start, active, frame, CelTarget::Move)
            .ok_or_else(|| Error::Unsupported(move_tip(start, active)))?;
        let (mut dx, mut dy) = (dx, dy);
        if let Some(grid) = snap {
            let cel = start
                .cel(primary.frame, primary.layer)
                .expect("a move target has a cel");
            let origin = (i32::from(cel.x) + dx, i32::from(cel.y) + dy);
            let snapped = snap_to_grid(grid, origin);
            dx += snapped.0 - origin.0;
            dy += snapped.1 - origin.1;
        }
        let mut moves = Vec::new();
        let plain = range.cels_where(start, GroupExpansion::All, LinkedCels::EachFrame, |state| {
            CelTarget::Move.accepts(state) && !state.layer.is_smart_object()
        });
        let mut seen = BTreeSet::new();
        for target in plain {
            for linked in linked_cel_frames(start, target.frame, target.layer) {
                if !seen.insert((target.layer, linked)) {
                    continue;
                }
                let mut cel = start
                    .cel(linked, target.layer)
                    .expect("linked frames have cels")
                    .clone();
                cel.x = position(i32::from(cel.x) + dx)?;
                cel.y = position(i32::from(cel.y) + dy)?;
                moves.push((target.layer, linked, cel));
            }
        }
        let every_frame = range.frames_in(start).len() == start.frames().len();
        let mut objects = Vec::new();
        for (layer, frames) in smart_object_targets(start, range) {
            let mut object = start
                .layer(layer)
                .and_then(Layer::smart_object_data)
                .expect("a Smart Object target has its data")
                .clone();
            if (dx, dy) != (0, 0) {
                shift_smart_object(&mut object, &frames, every_frame, (dx, dy))?;
            }
            objects.push((layer, object));
        }
        let mask = start.selection().active().map(|mask| {
            let mut mask = mask.clone();
            mask.offset(dx, dy);
            mask
        });
        self.apply(|sprite| {
            let mut region = None;
            for (layer, object) in objects {
                let frames = 0..sprite.frames().len() as u16;
                let before: Vec<_> = frames
                    .clone()
                    .map(|frame| cel_bounds(sprite, frame, layer))
                    .collect();
                if !sprite.translate_smart_object_timeline(layer, |current| {
                    *current = object;
                    Ok(())
                })? {
                    continue;
                }
                region = Some(merge(region, Region::Metadata));
                for (frame, old) in frames.zip(before) {
                    let new = cel_bounds(sprite, frame, layer);
                    if old == new {
                        continue;
                    }
                    let area = old.into_iter().chain(new).reduce(union);
                    if let Some(area) = area.and_then(|area| clip(area, sprite)) {
                        region = Some(merge(region, Region::Frame { frame, area }));
                    }
                }
            }
            for (layer, frame, cel) in moves {
                if sprite.cel(frame, layer) == Some(&cel) {
                    continue;
                }
                let old = cel_move_bounds(sprite, frame, layer).expect("move targets have cels");
                sprite.set_cel(frame, layer, cel)?;
                let new = cel_move_bounds(sprite, frame, layer).expect("the cel was set");
                let moved = clip(union(old, new), sprite)
                    .map_or(Region::Metadata, |area| Region::Frame { frame, area });
                region = Some(merge(region, moved));
            }
            if let Some(mask) = mask
                && sprite.selection().mask != mask
            {
                sprite.set_selection(Selection {
                    mask,
                    visible: true,
                });
                region = Some(merge(region, Region::Metadata));
            }
            Ok(region)
        })
    }

    /// Clears the range, like the Timeline's Cut. Every selected slot of a
    /// normal layer loses its cel, so linked cels in other frames keep their
    /// pixels; the shared pixels of a background layer are filled once with
    /// `background`, in every frame linked to them. Hidden and reference
    /// layers are skipped, and locked layers are skipped and reported.
    /// Nothing is copied and the selection stays.
    pub fn cut_range(&mut self, range: &CelRange, background: Rgba) -> Result<RangeCut> {
        let sprite = self.sprite();
        let picked = range.layers_in(sprite, GroupExpansion::WithoutSelectedDescendants);
        let frames = range.frames_in(sprite);
        let [r, g, b, _] = background;
        let mut locked_layers = false;
        let mut removals = Vec::new();
        let mut fills: Vec<(CelRef, Vec<u8>)> = Vec::new();
        for state in sprite.layer_states() {
            let layer = state.layer;
            let id = layer.id();
            if !picked.contains(&id)
                || layer.is_group()
                || !state.visible
                || layer.flags().contains(LayerFlag::Reference)
                || layer.is_smart_object()
            {
                continue;
            }
            for &frame in &frames {
                let Some(image) = sprite.image(frame, id) else {
                    continue;
                };
                if !state.editable {
                    locked_layers = true;
                    continue;
                }
                let at = CelRef { layer: id, frame };
                if !layer.background() {
                    removals.push(at);
                    continue;
                }
                let shared = fills.iter().any(|(other, _)| {
                    other.layer == id
                        && sprite
                            .image(other.frame, id)
                            .is_some_and(|other| std::ptr::eq(other, image))
                });
                let value = sprite.native_color(frame, [r, g, b, 255])?;
                if !shared
                    && image
                        .bounds_where(|pixel| pixel != value.as_slice())
                        .is_some()
                {
                    fills.push((at, value));
                }
            }
        }
        let edit = self.apply(|sprite| {
            let mut changed = false;
            for (at, value) in fills {
                changed |= sprite
                    .edit_image(at.frame, at.layer, |image| {
                        image.fill_pixel(&value);
                        Ok::<_, Infallible>(())
                    })
                    .unwrap_or_else(|never| match never {});
            }
            for at in removals {
                changed |= sprite.clear_timeline_cel((at.frame, at.layer), None)?;
            }
            Ok(changed.then_some(Region::Document))
        })?;
        Ok(RangeCut {
            edit,
            locked_layers,
        })
    }

    /// Clears the selected pixels of each pixel-editable range cel, like
    /// LibreSprite's Clear: pixels that linked frames share are cleared
    /// once, background layers take `background`, other layers are trimmed,
    /// and the selection is then hidden. Without a shown selection the
    /// range's cels are cleared as by [`Session::cut_range`]. One undo step.
    /// A range of only Smart Objects keeps the selection and adds no step.
    pub fn clear_range(&mut self, range: &CelRange, background: Rgba) -> Result<RangeCut> {
        let sprite = self.sprite();
        let Some(mask) = sprite.selection().active().cloned() else {
            return self.cut_range(range, background);
        };
        let targets: Vec<_> = range
            .cels_for(sprite, CelTarget::Pixels)
            .into_iter()
            .filter(|cel| !sprite.layer(cel.layer).is_some_and(Layer::is_tilemap))
            .collect();
        let picked = range.layers_in(sprite, GroupExpansion::WithoutSelectedDescendants);
        // Only Smart Objects or tilemaps picked: nothing to clear, and the selection stays.
        if !picked.is_empty()
            && picked.iter().all(|&id| {
                sprite
                    .layer(id)
                    .is_some_and(|layer| layer.is_smart_object() || layer.is_tilemap())
            })
        {
            return Ok(RangeCut {
                edit: None,
                locked_layers: false,
            });
        }
        let frames = range.frames_in(sprite);
        let locked_layers = sprite.layer_states().iter().any(|state| {
            let id = state.layer.id();
            picked.contains(&id)
                && !state.layer.is_group()
                && state.visible
                && !state.editable
                && frames.iter().any(|&frame| sprite.cel(frame, id).is_some())
        });
        let edit = self.apply(|sprite| {
            let mut region = None;
            for CelRef { layer, frame } in targets {
                if let Some(cleared) = clear_mask(sprite, frame, layer, &mask, background)? {
                    region = Some(merge(region, cleared));
                }
            }
            sprite.set_selection(Selection {
                mask,
                visible: false,
            });
            Ok(Some(merge(region, Region::Metadata)))
        })?;
        Ok(RangeCut {
            edit,
            locked_layers,
        })
    }

    /// Fills the selected pixels of each pixel-editable range cel with
    /// `color`, writing pixels that linked frames share once and leaving
    /// empty slots empty. Does nothing without a shown selection.
    pub fn fill_range(&mut self, range: &CelRange, color: Rgba) -> Result<Option<Edit>> {
        self.paint_range(range, color, false)
    }

    /// Like [`Session::fill_range`], but writes only the selected pixels on
    /// the edge of the selection: those with a side next to an unselected
    /// pixel.
    pub fn stroke_range(&mut self, range: &CelRange, color: Rgba) -> Result<Option<Edit>> {
        self.paint_range(range, color, true)
    }

    /// Moves the selected pixels of each pixel-editable range cel by
    /// (`dx`, `dy`) inside the selection bounds, wrapping around them, like
    /// MoveMask with wrap. Pixels that linked frames share move once. Does
    /// nothing without a shown selection or with a zero offset.
    pub fn shift_range(&mut self, range: &CelRange, dx: i32, dy: i32) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        let Some(mask) = sprite.selection().active() else {
            return Ok(None);
        };
        if (dx, dy) == (0, 0) {
            return Ok(None);
        }
        let bounds = mask.bounds().expect("a shown mask has pixels");
        let fill = clear_value(sprite)[0];
        let mut shifts = Vec::new();
        for CelRef { layer, frame } in range
            .cels_for(sprite, CelTarget::Pixels)
            .into_iter()
            .filter(|cel| !sprite.layer(cel.layer).is_some_and(Layer::is_tilemap))
        {
            let cel = cel_bounds(sprite, frame, layer).expect("range targets have cels");
            let mut local = mask.clone();
            local.offset(-cel.x, -cel.y);
            let linked = linked_frames(sprite, frame, layer).len() > 1;
            shifts.push((layer, frame, local, intersect(bounds, cel), linked));
        }
        self.apply(|sprite| {
            let mut region = None;
            for (layer, frame, local, area, linked) in shifts {
                let before = sprite.image(frame, layer).cloned();
                sprite.edit_image::<Error>(frame, layer, |image| {
                    Ok(shift_image_with_mask(image, &local, dx, dy, fill)?)
                })?;
                if sprite.image(frame, layer) != before.as_ref() {
                    region = Some(merge(region, area_region(sprite, frame, area, linked)));
                }
            }
            Ok(region)
        })
    }

    /// Mirrors each pixel-editable range cel once: its selected pixels with
    /// a shown selection, or the whole cel on the canvas without one, like
    /// LibreSprite's flip over a range. Exposed pixels of background layers
    /// take `background`. The selection is mirrored inside its bounds once.
    pub fn flip_range(
        &mut self,
        range: &CelRange,
        flip: Flip,
        background: Rgba,
    ) -> Result<Option<Edit>> {
        let plan = FlipPlan::new(self.sprite(), range, background)?;
        if plan.is_empty() {
            return Err(Error::Invalid(LOCKED));
        }
        self.apply(|sprite| plan.run(sprite, flip))
    }

    /// Turns each pixel-editable range cel once on the canvas by `degrees`,
    /// and the shown selection with them, like LibreSprite's rotate over a
    /// range. See [`turn_for`] for the angles.
    pub fn rotate_range(&mut self, range: &CelRange, degrees: f64) -> Result<Option<Edit>> {
        let turn = turn_for(degrees)?;
        let sprite = self.sprite();
        let targets: Vec<_> = range
            .cels_for(sprite, CelTarget::Pixels)
            .into_iter()
            .filter(|cel| !sprite.layer(cel.layer).is_some_and(Layer::is_tilemap))
            .collect();
        if targets.is_empty() {
            return Err(Error::Invalid(LOCKED));
        }
        let Some(turn) = turn else {
            return Ok(None);
        };
        let plan = TurnPlan::new(sprite, &targets, turn)?;
        self.apply(|sprite| plan.run(sprite).map(Some))
    }

    fn paint_range(&mut self, range: &CelRange, color: Rgba, edge: bool) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        let Some(mask) = sprite.selection().active() else {
            return Ok(None);
        };
        let targets: Vec<_> = range
            .cels_for(sprite, CelTarget::Pixels)
            .into_iter()
            .filter(|cel| !sprite.layer(cel.layer).is_some_and(Layer::is_tilemap))
            .collect();
        if targets.is_empty() {
            return Err(Error::Invalid(LOCKED));
        }
        let points = mask_points(sprite, mask, edge);
        let ink = InkPaint {
            ink: Ink::Copy,
            primary: color,
            secondary: color,
            opacity: 255,
            tiled: TiledMode::default(),
        };
        self.apply(|sprite| {
            let mut region = None;
            for CelRef { layer, frame } in targets {
                let pixels = sprite.ink_pixels(frame, layer, &points, &ink);
                let old = cel_bounds(sprite, frame, layer);
                if sprite.paint_native(frame, layer, &pixels)? {
                    let painted = paint_region(sprite, frame, layer, &points, old);
                    region = Some(merge(region, painted));
                }
            }
            Ok(region)
        })
    }
}

/// The pixel part of a range Flip, worked out before the document changes.
pub(crate) struct FlipPlan {
    cels: Vec<(LayerId, u16, Vec<u8>, bool)>,
    mask: Option<Mask>,
}

impl FlipPlan {
    pub(crate) fn new(sprite: &Sprite, range: &CelRange, background: Rgba) -> Result<Self> {
        let mut cels = Vec::new();
        for CelRef { layer, frame } in range
            .cels_for(sprite, CelTarget::Pixels)
            .into_iter()
            .filter(|cel| !sprite.layer(cel.layer).is_some_and(Layer::is_tilemap))
        {
            let fill = background_value(sprite, frame, layer, background)?;
            let linked = linked_frames(sprite, frame, layer).len() > 1;
            cels.push((layer, frame, fill, linked));
        }
        Ok(Self {
            cels,
            mask: sprite.selection().active().cloned(),
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.cels.is_empty()
    }

    /// Mirrors the cels, then the selection inside its bounds.
    pub(crate) fn run(self, sprite: &mut Sprite, flip: Flip) -> Result<Option<Region>> {
        let mut region = None;
        for (layer, frame, fill, linked) in self.cels {
            let area = flip_pixels(sprite, frame, layer, flip, self.mask.as_ref(), &fill)?;
            if area.is_some() {
                region = Some(merge(region, area_region(sprite, frame, area, linked)));
            }
        }
        let selection = sprite.selection().clone();
        if !selection.mask.is_empty() {
            let mask = flip_mask(&selection.mask, flip);
            if mask != selection.mask {
                sprite.set_selection(Selection { mask, ..selection });
                region = Some(merge(region, Region::Metadata));
            }
        }
        Ok(region)
    }
}

/// The pixel part of a range Rotate, worked out before the document
/// changes.
pub(crate) struct TurnPlan {
    cels: Vec<(LayerId, u16, Cel)>,
    turn: Turn,
}

impl TurnPlan {
    pub(crate) fn new(sprite: &Sprite, targets: &[CelRef], turn: Turn) -> Result<Self> {
        let mut cels = Vec::new();
        for &CelRef { layer, frame } in targets {
            for (linked, cel) in turned_cels(sprite, frame, layer, turn)? {
                cels.push((layer, linked, cel));
            }
        }
        Ok(Self { cels, turn })
    }

    /// Turns the cels and the shown selection.
    pub(crate) fn run(self, sprite: &mut Sprite) -> Result<Region> {
        for (layer, frame, cel) in self.cels {
            sprite.set_cel(frame, layer, cel)?;
        }
        if let Some(mask) = sprite.selection().active() {
            let mask = turned_mask(sprite, mask, self.turn);
            sprite.set_selection(Selection {
                mask,
                visible: true,
            });
        }
        Ok(Region::Document)
    }
}

pub(crate) fn merge(region: Option<Region>, other: Region) -> Region {
    region.map_or(other, |region| region.merge(other))
}

/// The selected canvas points, or only those on the selection's edge.
fn mask_points(sprite: &Sprite, mask: &Mask, edge: bool) -> Vec<(u16, u16)> {
    let on_edge = |x: i32, y: i32| {
        [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
            .iter()
            .any(|&(x, y)| !mask.contains(x, y))
    };
    mask.spans()
        .into_iter()
        .flat_map(|(left, y, right)| (left..=right).map(move |x| (x, y)))
        .filter(|&(x, y)| !edge || on_edge(x, y))
        .filter_map(|(x, y)| Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?)))
        .filter(|&(x, y)| x < sprite.width && y < sprite.height)
        .collect()
}

/// The grid vertex closest to `point`, like LibreSprite's `snap_to_grid`
/// with `PreferSnapTo::ClosestGridVertex`.
/// The Smart Objects a range Move changes, each with its selected frames
/// that have a cel: every selected group adds all its descendants, and
/// linked cels count once per frame.
fn smart_object_targets(sprite: &Sprite, range: &CelRange) -> Vec<(LayerId, Vec<u16>)> {
    let cels = range.cels_where(
        sprite,
        GroupExpansion::All,
        LinkedCels::EachFrame,
        |state| CelTarget::Move.accepts(state) && state.layer.is_smart_object(),
    );
    let mut targets: Vec<(LayerId, Vec<u16>)> = Vec::new();
    for CelRef { layer, frame } in cels {
        match targets.last_mut() {
            Some((last, frames)) if *last == layer => frames.push(frame),
            _ => targets.push((layer, vec![frame])),
        }
    }
    targets
}

/// Moves `object` by a whole-pixel offset: its layer transform and every
/// override when `every_frame`, otherwise an override for each of `frames`.
fn shift_smart_object(
    object: &mut SmartObject,
    frames: &[u16],
    every_frame: bool,
    (dx, dy): (i32, i32),
) -> pixelee_core::Result<()> {
    let shifted = |mut frame: FrameTransform| {
        frame.position = (
            frame.position.0 + f64::from(dx),
            frame.position.1 + f64::from(dy),
        );
        frame
    };
    if !every_frame {
        for &frame in frames {
            let moved = shifted(object.frame_transform(frame).frame);
            object.set_frame_override(frame, Some(moved))?;
        }
        return Ok(());
    }
    let mut transform = object.transform();
    transform.frame = shifted(transform.frame);
    object.set_transform(transform)?;
    let overrides: Vec<(u16, FrameTransform)> = object
        .frame_overrides()
        .iter()
        .map(|(&frame, &transform)| (frame, transform))
        .collect();
    for (frame, transform) in overrides {
        object.set_frame_override(frame, Some(shifted(transform)))?;
    }
    Ok(())
}

fn snap_to_grid(grid: Rect, (x, y): (i32, i32)) -> (i32, i32) {
    let axis = |value: i32, origin: i32, size: u16| {
        let size = i32::from(size);
        let offset = origin % size;
        let (quot, rem) = ((value - offset) / size, (value - offset) % size);
        offset + quot * size + if rem > size / 2 { size } else { 0 }
    };
    (axis(x, grid.x, grid.w), axis(y, grid.y, grid.h))
}
