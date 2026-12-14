// SPDX-License-Identifier: GPL-2.0-only

//! Custom brush commands, ported from LibreSprite's `cmd_new_brush.cpp`,
//! `cmd_discard_brush.cpp`, `cmd_change_brush.cpp`, the brush slots of
//! `app_brushes.cpp`, and `ContextBar::setActiveBrushBySlot`,
//! `ContextBar::discardActiveBrush` and `new_image_from_mask`.
//!
//! LibreSprite keeps one active brush in the context bar. Here each
//! [`tools::Brush`] holds its own brush settings and custom brush, and the
//! frontend owns the [`BrushSlots`].

use pixelee_codecs::Result;
use pixelee_core::{Brush as Shape, BrushType, Depth, Image, LayerId, Mask, Rect, Rgba, Sprite};

use crate::commands::select::SelectCommand;
use crate::session::{cel_bounds, paint_region};
use crate::{Document, Edit, Region, Tool, tools};

/// An image brush from the pixels of a cel under `mask`, like LibreSprite's
/// `NewBrushCommand::createBrush`. Pixels outside the mask, or outside the
/// cel, take the mask color: the transparent index of indexed sprites and
/// the zero pixel of others. Hidden layers, and layers without a cel, give
/// a brush as well, as in LibreSprite. The pattern starts at the mask's
/// corner, so a brush aligned to its source paints the pixels back in
/// place. `None` when the mask is empty.
pub fn brush_from_mask(
    sprite: &Sprite,
    frame: u16,
    layer: Option<LayerId>,
    mask: &Mask,
) -> Result<Option<Shape>> {
    let Some(area) = mask.bounds() else {
        return Ok(None);
    };
    let transparent = match sprite.depth {
        Depth::Indexed => sprite.transparent,
        _ => 0,
    };
    let mut image = Image::blank(area.w, area.h, sprite.depth, transparent)?;
    let source = layer.and_then(|layer| sprite.cel(frame, layer).zip(sprite.image(frame, layer)));
    if let Some((cel, cel_image)) = source {
        for v in 0..area.h {
            for u in 0..area.w {
                let (x, y) = (area.x + i32::from(u), area.y + i32::from(v));
                if !mask.contains(x, y) {
                    continue;
                }
                let pixel = u16::try_from(x - i32::from(cel.x))
                    .ok()
                    .zip(u16::try_from(y - i32::from(cel.y)).ok())
                    .and_then(|(x, y)| cel_image.pixel(x, y));
                if let Some(pixel) = pixel {
                    image.set_pixel(u, v, pixel);
                }
            }
        }
    }
    let mut brush = Shape::from_image(image, transparent);
    brush.set_pattern_origin((area.x, area.y));
    Ok(Some(brush))
}

/// The tool IDs whose ink selects, which New Brush swaps for the pencil
/// like `NewBrushCommand::selectPencilTool`.
const SELECTION_TOOLS: [&str; 5] = [
    "rectangular_marquee",
    "elliptical_marquee",
    "lasso",
    "polygonal_lasso",
    "magic_wand",
];

/// Whether the frontend should switch to the pencil after New Brush, as
/// LibreSprite does when the current tool selects.
pub fn selects_pencil(tool: &dyn Tool) -> bool {
    SELECTION_TOOLS.contains(&tool.id())
}

/// The result of New Brush.
#[derive(Clone, Debug)]
pub struct NewBrush {
    pub brush: Shape,
    /// The slot that now holds the brush, counted from 1.
    pub slot: usize,
    /// The deselection or the cleared rectangle, which is its own undo step.
    pub edit: Option<Edit>,
}

impl Document {
    /// New Brush from the shown selection of the current cel: makes an image
    /// brush, adds it to `slots`, and deselects. Returns `None` without a
    /// shown selection; LibreSprite then lets the user drag a rectangle,
    /// which [`Document::new_brush_from_rect`] takes. The frontend sets the
    /// brush on its tools and, when [`selects_pencil`] says so, picks the
    /// pencil.
    pub fn new_brush(&mut self, slots: &mut BrushSlots) -> Result<Option<NewBrush>> {
        let Some(mask) = self.mask().cloned() else {
            return Ok(None);
        };
        let Some(brush) = brush_from_mask(self.sprite(), self.frame(), self.layer(), &mask)? else {
            return Ok(None);
        };
        let slot = slots.add(brush.clone());
        let edit = self.select(SelectCommand::Deselect)?;
        Ok(Some(NewBrush { brush, slot, edit }))
    }

    /// New Brush from a rectangle dragged on the canvas, like
    /// `NewBrushCommand::onQuickboxEnd`. With `clear`, as after a drag with
    /// the secondary button, the rectangle of the current cel is cleared
    /// like `cmd::ClearRect`: to `clear` made opaque on background layers
    /// and to transparent on others. The selection is kept.
    pub fn new_brush_from_rect(
        &mut self,
        rect: Rect,
        clear: Option<Rgba>,
        slots: &mut BrushSlots,
    ) -> Result<Option<NewBrush>> {
        let mask = Mask::from_rect(rect);
        let Some(brush) = brush_from_mask(self.sprite(), self.frame(), self.layer(), &mask)? else {
            return Ok(None);
        };
        let slot = slots.add(brush.clone());
        let edit = match (clear, self.layer()) {
            (Some(background), Some(layer)) => self.clear_rect(layer, rect, background)?,
            _ => None,
        };
        Ok(Some(NewBrush { brush, slot, edit }))
    }

    fn clear_rect(&mut self, layer: LayerId, rect: Rect, background: Rgba) -> Result<Option<Edit>> {
        self.finish();
        let frame = self.frame();
        let sprite = self.sprite();
        let Some(info) = sprite.layer(layer) else {
            return Ok(None);
        };
        let Some(cel) = cel_bounds(sprite, frame, layer) else {
            return Ok(None);
        };
        // Painting refuses locked layers, which LibreSprite would clear, and
        // Smart Objects.
        if info.is_group()
            || !sprite.layer_effectively_editable(layer)
            || info.is_smart_object()
            || info.is_reference()
        {
            return Ok(None);
        }
        let mut value = [0; 4];
        if info.background() {
            let [r, g, b, _] = background;
            let native = sprite.native_color(frame, [r, g, b, 255])?;
            value[..native.len()].copy_from_slice(&native);
        } else if sprite.depth == Depth::Indexed {
            value[0] = sprite.transparent;
        }
        let left = rect.x.max(cel.x).max(0);
        let top = rect.y.max(cel.y).max(0);
        let right = (rect.x + i32::from(rect.w))
            .min(cel.x + i32::from(cel.w))
            .min(i32::from(sprite.width));
        let bottom = (rect.y + i32::from(rect.h))
            .min(cel.y + i32::from(cel.h))
            .min(i32::from(sprite.height));
        let pixels: Vec<_> = (top..bottom)
            .flat_map(|y| (left..right).map(move |x| ((x as u16, y as u16), value)))
            .collect();
        if pixels.is_empty() {
            return Ok(None);
        }
        let points: Vec<_> = pixels.iter().map(|(point, _)| *point).collect();
        self.session_mut().apply(|sprite| {
            let old_bounds = cel_bounds(sprite, frame, layer);
            Ok(Some(if sprite.paint_native(frame, layer, &pixels)? {
                paint_region(sprite, frame, layer, &points, old_bounds)
            } else {
                Region::Metadata
            }))
        })
    }
}

/// Discard Brush: drops the tool's custom brush, so its own brush settings
/// apply again, like `ContextBar::discardActiveBrush`. Returns whether there
/// was a custom brush, which LibreSprite requires to enable the command.
pub fn discard_brush(tool: &mut tools::Brush) -> bool {
    let enabled = tool.image_brush().is_some();
    tool.set_image_brush(None);
    enabled
}

/// A Change Brush step, with LibreSprite's command parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrushChange {
    IncrementSize,
    DecrementSize,
    IncrementAngle,
    DecrementAngle,
    /// Picks the brush in a slot, counted from 1.
    Custom(usize),
}

impl BrushChange {
    /// Reads the `change` and `slot` parameters of LibreSprite's Change
    /// Brush command. Unknown values give `None`, which does nothing there.
    pub fn from_params(change: &str, slot: Option<&str>) -> Option<Self> {
        Some(match change {
            "increment-size" => Self::IncrementSize,
            "decrement-size" => Self::DecrementSize,
            "increment-angle" => Self::IncrementAngle,
            "decrement-angle" => Self::DecrementAngle,
            "custom" => Self::Custom(slot.and_then(|slot| slot.parse().ok()).unwrap_or(0)),
            _ => return None,
        })
    }

    /// The command's name in menus and shortcut lists.
    pub fn friendly_name(self) -> String {
        match self {
            Self::IncrementSize => "Brush: Increment Size".into(),
            Self::DecrementSize => "Brush: Decrement Size".into(),
            Self::IncrementAngle => "Brush: Increment Angle".into(),
            Self::DecrementAngle => "Brush: Decrement Angle".into(),
            Self::Custom(slot) => format!("Brush: Custom Brush #{slot}"),
        }
    }
}

/// Change Brush, like `ChangeBrushCommand::onExecute`. Size steps stay in 1
/// to 256 and angle steps in 0 to 180. They change the tool's own brush
/// settings, so a custom brush stays in use, as in LibreSprite. A custom
/// slot locks the slot and puts its brush in use; an empty slot does
/// nothing, where LibreSprite opens the brush popup. Returns whether
/// anything changed.
pub fn change_brush(tool: &mut tools::Brush, slots: &mut BrushSlots, change: BrushChange) -> bool {
    let shape = tool.shape();
    let (kind, size, angle) = (shape.kind(), shape.size(), shape.angle());
    let settings = match change {
        BrushChange::IncrementSize if size < pixelee_core::brush::MAX_SIZE => (size + 1, angle),
        BrushChange::DecrementSize if size > pixelee_core::brush::MIN_SIZE => (size - 1, angle),
        BrushChange::IncrementAngle if angle < 180 => (size, angle + 1),
        BrushChange::DecrementAngle if angle > 0 => (size, angle - 1),
        BrushChange::Custom(slot) => {
            let Some(brush) = slots.get(slot).cloned() else {
                return false;
            };
            slots.lock(slot);
            if brush.kind() == BrushType::Image {
                tool.set_image_brush(Some(brush));
            } else {
                tool.set_shape(Shape::new(brush.kind(), brush.size(), brush.angle()));
                tool.set_image_brush(None);
            }
            return true;
        }
        _ => return false,
    };
    tool.set_shape(Shape::new(kind, settings.0, settings.1));
    true
}

/// Numbered brush slots, like LibreSprite's `AppBrushes`. Slots count from
/// 1. Only the brush of a slot is kept, which is all New Brush stores.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrushSlots {
    slots: Vec<Option<Slot>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Slot {
    brush: Shape,
    locked: bool,
}

impl BrushSlots {
    /// Puts `brush` in the first empty or unlocked slot, or a new slot at the
    /// end, and returns its number.
    pub fn add(&mut self, brush: Shape) -> usize {
        let slot = Slot {
            brush,
            locked: false,
        };
        let free = self
            .slots
            .iter()
            .position(|slot| slot.as_ref().is_none_or(|slot| !slot.locked));
        match free {
            Some(index) => {
                self.slots[index] = Some(slot);
                index + 1
            }
            None => {
                self.slots.push(Some(slot));
                self.slots.len()
            }
        }
    }

    /// The number of slots, empty ones included.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn get(&self, slot: usize) -> Option<&Shape> {
        self.slot(slot).map(|slot| &slot.brush)
    }

    /// Empties a slot and drops empty slots at the end.
    pub fn remove(&mut self, slot: usize) {
        if let Some(entry) = slot
            .checked_sub(1)
            .and_then(|index| self.slots.get_mut(index))
        {
            *entry = None;
            while self.slots.last().is_some_and(Option::is_none) {
                self.slots.pop();
            }
        }
    }

    pub fn remove_all(&mut self) {
        self.slots.clear();
    }

    /// Keeps a slot from being reused by [`BrushSlots::add`].
    pub fn lock(&mut self, slot: usize) {
        if let Some(slot) = self.slot_mut(slot) {
            slot.locked = true;
        }
    }

    pub fn unlock(&mut self, slot: usize) {
        if let Some(slot) = self.slot_mut(slot) {
            slot.locked = false;
        }
    }

    pub fn is_locked(&self, slot: usize) -> bool {
        self.slot(slot).is_some_and(|slot| slot.locked)
    }

    fn slot(&self, slot: usize) -> Option<&Slot> {
        self.slots.get(slot.checked_sub(1)?)?.as_ref()
    }

    fn slot_mut(&mut self, slot: usize) -> Option<&mut Slot> {
        self.slots.get_mut(slot.checked_sub(1)?)?.as_mut()
    }
}
