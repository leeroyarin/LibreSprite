// SPDX-License-Identifier: GPL-2.0-only

//! Panels are draw-only: a press goes to its face, the face rect becomes the mask without an
//! undo step, and Move only moves a user sub-selection.

use pixelee_core::{Depth, LayerId, Mask, Rect, Sprite};
use pixelee_editor::Point;
use pixelee_editor::easymetric::{object_layers, object_rects};
use pixelee_editor::tools::{Rotation, Symmetry};
use pixelee_model3d::Face;

/// The rect of `face` of object `key` on the sheets.
pub fn face_rect(sprite: &Sprite, key: &str, face: Face) -> Rect {
    object_rects(sprite, key)[face.index()]
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + i32::from(inner.w) <= outer.x + i32::from(outer.w)
        && inner.y + i32::from(inner.h) <= outer.y + i32::from(outer.h)
}

/// The mask a panel sets when it becomes active, or `None` to keep the shown mask because
/// it already lies inside the face.
pub fn face_mask(shown: Option<Rect>, face: Rect) -> Option<Rect> {
    match shown {
        Some(mask) if inside(mask, face) => None,
        _ => Some(face),
    }
}

/// The layer the panels show: the sheet the user chose, otherwise the layer they already
/// show, otherwise Texture, Base, and the legacy `Surface_<FACE>` layer.
pub fn panel_layer(
    sprite: &Sprite,
    key: &str,
    face: Face,
    chosen: Option<LayerId>,
    current: Option<LayerId>,
) -> Option<LayerId> {
    let sheets = object_layers(sprite, key);
    if let Some(chosen) = chosen
        && [sheets.base, sheets.texture, sheets.depth].contains(&Some(chosen))
    {
        return Some(chosen);
    }
    if let Some(current) = current
        && sprite.layer(current).is_some()
    {
        return Some(current);
    }
    sheets.texture.or(sheets.base).or_else(|| {
        let name = format!("Surface_{}", face.slice_name());
        sprite
            .layers()
            .iter()
            .find(|layer| layer.name() == name)
            .map(|layer| layer.id())
    })
}

/// What a Move press in a panel does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelMove {
    /// Moves the pixels of the user's sub-selection.
    Pixels,
    /// Nothing: a panel never moves the whole sheet.
    Nothing,
}

/// A Move press at `at`: only a shown user sub-selection under the press moves. The studio's
/// own face mask is not a sub-selection.
pub fn panel_move(mask: Option<&Mask>, face: Rect, at: Point) -> PanelMove {
    match mask {
        Some(mask)
            if mask.bounds() != Some(face) && mask.contains(i32::from(at.0), i32::from(at.1)) =>
        {
            PanelMove::Pixels
        }
        _ => PanelMove::Nothing,
    }
}

/// The layer Move auto-select picks at `at`: the topmost opaque pixel of a visible, unlocked
/// layer.
pub fn auto_select_layer(sprite: &Sprite, frame: u16, at: Point) -> Option<LayerId> {
    sprite.layer_states().into_iter().rev().find_map(|state| {
        if !state.visible || !state.editable {
            return None;
        }
        let id = state.layer.id();
        let cel = sprite.cel(frame, id)?;
        let image = sprite.image(frame, id)?;
        let x = u16::try_from(i32::from(at.0) - i32::from(cel.x)).ok()?;
        let y = u16::try_from(i32::from(at.1) - i32::from(cel.y)).ok()?;
        let pixel = image.pixel(x, y)?;
        let opaque = match image.depth() {
            Depth::Rgba => pixel[3] >= 128,
            Depth::Grayscale => pixel[1] >= 128,
            Depth::Indexed => pixel[0] != sprite.transparent,
        };
        opaque.then_some(id)
    })
}

/// The symmetry of an active panel: its own X and Y flags, with the axes at the face centre.
pub fn face_symmetry((x, y): (bool, bool), face: Rect) -> Symmetry {
    Symmetry {
        horizontal: x,
        vertical: y,
        diagonal_45: false,
        diagonal_135: false,
        rotation: Rotation::None,
        x: face.x + i32::from(face.w) / 2,
        y: face.y + i32::from(face.h) / 2,
    }
}
