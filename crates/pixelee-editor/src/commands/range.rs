// SPDX-License-Identifier: GPL-2.0-only

//! Edits over a timeline cel range, each one undo step, as in the aseprite2
//! multi-cel commands. Callers route through [`CelRange::routed`] first.

use std::convert::Infallible;

use pixelee_codecs::{Error, Result};
use pixelee_core::{
    CelRange, CelRef, CelTarget, GroupExpansion, Ink, InkPaint, LayerFlag, LayerId, Mask, Rect,
    Rgba, Selection, Sprite, TiledMode,
};

use crate::session::{cel_bounds, clip, paint_region, union};
use crate::{Edit, Region, Session};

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

impl Session {
    /// Moves every movable cel of `range` by (`dx`, `dy`) from where it was
    /// when the open gesture began. Pixels shared by linked frames move once,
    /// together with every frame that shows them, and a shown selection
    /// moves too. With `snap`, the primary cel lands on the closest grid
    /// vertex and the other targets keep their offset from it.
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
            .ok_or(Error::Invalid("Nothing to move"))?;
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
        for target in range.cels_for(start, CelTarget::Move) {
            for linked in linked_frames(start, target) {
                let mut cel = start
                    .cel(linked, target.layer)
                    .expect("linked frames have cels")
                    .clone();
                cel.x = position(i32::from(cel.x) + dx)?;
                cel.y = position(i32::from(cel.y) + dy)?;
                moves.push((target.layer, linked, cel));
            }
        }
        let mask = start.selection().active().map(|mask| {
            let mut mask = mask.clone();
            mask.offset(dx, dy);
            mask
        });
        self.apply(|sprite| {
            let mut region = None;
            for (layer, frame, cel) in moves {
                if sprite.cel(frame, layer) == Some(&cel) {
                    continue;
                }
                let old = cel_bounds(sprite, frame, layer).expect("move targets have cels");
                sprite.set_cel(frame, layer, cel)?;
                let new = cel_bounds(sprite, frame, layer).expect("the cel was set");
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

    fn paint_range(&mut self, range: &CelRange, color: Rgba, edge: bool) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        let Some(mask) = sprite.selection().active() else {
            return Ok(None);
        };
        let targets = range.cels_for(sprite, CelTarget::Pixels);
        if targets.is_empty() {
            return Err(Error::Invalid("All selected layers are locked"));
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

fn merge(region: Option<Region>, other: Region) -> Region {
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

/// The frames whose cel on the target's layer shows the target's pixels.
fn linked_frames(sprite: &Sprite, target: CelRef) -> Vec<u16> {
    let Some(image) = sprite.image(target.frame, target.layer) else {
        return Vec::new();
    };
    (0..sprite.frames().len() as u16)
        .filter(|&other| {
            sprite
                .image(other, target.layer)
                .is_some_and(|other| std::ptr::eq(other, image))
        })
        .collect()
}

fn position(value: i32) -> Result<i16> {
    i16::try_from(value).map_err(|_| Error::Invalid("the cel position is out of range"))
}

/// The grid vertex closest to `point`, like LibreSprite's `snap_to_grid`
/// with `PreferSnapTo::ClosestGridVertex`.
fn snap_to_grid(grid: Rect, (x, y): (i32, i32)) -> (i32, i32) {
    let axis = |value: i32, origin: i32, size: u16| {
        let size = i32::from(size);
        let offset = origin % size;
        let (quot, rem) = ((value - offset) / size, (value - offset) % size);
        offset + quot * size + if rem > size / 2 { size } else { 0 }
    };
    (axis(x, grid.x, grid.w), axis(y, grid.y, grid.h))
}
