// SPDX-License-Identifier: GPL-2.0-only

//! Selection commands, ported from LibreSprite's `cmd_mask_all.cpp`,
//! `cmd_deselect_mask.cpp`, `cmd_reselect_mask.cpp`, `cmd_invert_mask.cpp`,
//! `cmd_mask_by_color.cpp`, `cmd_mask_content.cpp` and
//! `cmd_modify_selection.cpp`.

use pixelee_codecs::Result;
use pixelee_core::{
    BrushType, Depth, Image, LayerId, Mask, Modification, Rect, Rgba, Selection, SelectionMode,
    Sprite,
};

use crate::{Edit, Region, Session};

/// A change to the selection. Each one is an undo step that does not mark
/// the document as changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SelectCommand {
    /// Shows `mask` as the selection; selection tools and loaded mask files
    /// use this.
    Set(Mask),
    All,
    /// Hides the selection, which Reselect can show again.
    Deselect,
    Reselect,
    /// Selects the rest of the canvas, or everything without a selection.
    Invert,
    /// Selects the pixels of a cel within `tolerance` of `color`, combined
    /// with the shown selection by `mode`.
    ByColor {
        frame: u16,
        layer: LayerId,
        color: Rgba,
        tolerance: u8,
        mode: SelectionMode,
    },
    /// Selects the rectangle around a cel's content.
    Content {
        frame: u16,
        layer: LayerId,
    },
    /// Borders, expands or contracts the selection by `radius` pixels.
    Modify {
        modification: Modification,
        radius: u16,
        brush: BrushType,
    },
}

impl Session {
    /// Runs a selection command. Commands that would not change the
    /// selection, such as reselecting a shown one, return `None`.
    pub fn select(&mut self, command: SelectCommand) -> Result<Option<Edit>> {
        self.apply_selection(|sprite| {
            let Some(selection) = next_selection(sprite, command)? else {
                return Ok(None);
            };
            if *sprite.selection() == selection {
                return Ok(None);
            }
            sprite.set_selection(selection);
            Ok(Some(Region::Metadata))
        })
    }
}

fn shown(mask: Mask) -> Selection {
    Selection {
        mask,
        visible: true,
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

fn next_selection(sprite: &Sprite, command: SelectCommand) -> Result<Option<Selection>> {
    let current = sprite.selection();
    Ok(Some(match command {
        SelectCommand::Set(mask) => shown(mask),
        SelectCommand::All => shown(Mask::from_rect(canvas(sprite))),
        SelectCommand::Deselect if current.active().is_some() => Selection {
            mask: current.mask.clone(),
            visible: false,
        },
        SelectCommand::Reselect if !current.visible && !current.mask.is_empty() => {
            shown(current.mask.clone())
        }
        SelectCommand::Deselect | SelectCommand::Reselect => return Ok(None),
        SelectCommand::Invert => match current.active() {
            Some(mask) => shown(mask.invert(canvas(sprite))),
            None => shown(Mask::from_rect(canvas(sprite))),
        },
        SelectCommand::ByColor {
            frame,
            layer,
            color,
            tolerance,
            mode,
        } => {
            let (Some(cel), Some(image)) = (sprite.cel(frame, layer), sprite.image(frame, layer))
            else {
                return Ok(None);
            };
            let native = sprite.native_color(frame, color)?;
            let mut mask = Mask::by_color(image, &native, tolerance);
            mask.offset(cel.x.into(), cel.y.into());
            // Like the selection tools, a hidden selection counts as empty.
            let start = current.active().cloned().unwrap_or_default();
            shown(start.combine(&mask, mode))
        }
        SelectCommand::Content { frame, layer } => {
            let (Some(cel), Some(image)) = (sprite.cel(frame, layer), sprite.image(frame, layer))
            else {
                return Ok(None);
            };
            let background = sprite.layer(layer).is_some_and(|layer| layer.background());
            let reference = if background {
                let rendered = sprite.render(frame, None, false)?;
                let corner: Rgba = rendered
                    .pixel(0, 0)
                    .and_then(|pixel| pixel.try_into().ok())
                    .unwrap_or([0; 4]);
                sprite.native_color(frame, corner)?
            } else {
                match sprite.depth {
                    Depth::Indexed => vec![sprite.transparent],
                    depth => vec![0; depth.channels()],
                }
            };
            let cel_bounds = Rect {
                x: cel.x.into(),
                y: cel.y.into(),
                w: image.width(),
                h: image.height(),
            };
            let area = content_bounds(image, &reference).map_or(cel_bounds, |area| Rect {
                x: area.x + cel_bounds.x,
                y: area.y + cel_bounds.y,
                ..area
            });
            shown(Mask::from_rect(area))
        }
        SelectCommand::Modify {
            modification,
            radius,
            brush,
        } => match current.active() {
            Some(mask) => shown(mask.modify(modification, radius, brush, canvas(sprite))),
            None => return Ok(None),
        },
    }))
}

/// The rectangle around the pixels that differ from `reference`, like
/// LibreSprite's `shrink_bounds`. Transparent RGBA and grayscale pixels all
/// count as the same.
fn content_bounds(image: &Image, reference: &[u8]) -> Option<Rect> {
    let depth = image.depth();
    let same = |pixel: &[u8]| match depth {
        Depth::Indexed => pixel == reference,
        _ => pixel == reference || (pixel.last() == Some(&0) && reference.last() == Some(&0)),
    };
    let (mut left, mut top, mut right, mut bottom) = (u16::MAX, u16::MAX, 0, 0);
    let mut found = false;
    for y in 0..image.height() {
        for x in 0..image.width() {
            if image.pixel(x, y).is_some_and(|pixel| !same(pixel)) {
                found = true;
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
            }
        }
    }
    found.then(|| Rect {
        x: left.into(),
        y: top.into(),
        w: right - left + 1,
        h: bottom - top + 1,
    })
}
