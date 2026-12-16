// SPDX-License-Identifier: GPL-2.0-only

//! Selection commands, ported from LibreSprite's `cmd_mask_all.cpp`,
//! `cmd_deselect_mask.cpp`, `cmd_reselect_mask.cpp`, `cmd_invert_mask.cpp`,
//! `cmd_mask_by_color.cpp`, `cmd_mask_content.cpp` and
//! `cmd_modify_selection.cpp`. Fill and Stroke follow Aseprite's public
//! documentation.

use std::collections::BTreeSet;

use pixelee_codecs::Result;
use pixelee_core::{
    Brush, BrushType, Depth, Image, Ink, InkPaint, LayerId, Mask, Modification, Rect, Rgba,
    Selection, SelectionMode, Sprite, TiledMode,
};

use crate::session::{cel_bounds, paint_region};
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
    /// Paints the shown selection on a cel with `color`, like Aseprite's
    /// Edit > Fill, or with `stroke`, like Edit > Stroke, stamps that brush
    /// centred on each selected pixel that touches an unselected one or the
    /// canvas edge. A brush of size 1 paints the selection's inner edge;
    /// larger brushes also reach outside it. Pixels are replaced as by the
    /// Copy ink, so background layers stay opaque. One undo step. Returns
    /// `None` without a shown selection, when nothing changes, or when the
    /// layer is not a shown, editable image layer.
    pub fn paint_selection(
        &mut self,
        frame: u16,
        layer: LayerId,
        color: Rgba,
        stroke: Option<&Brush>,
    ) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        if usize::from(frame) >= sprite.frames().len()
            || sprite.layer(layer).is_none_or(|info| {
                info.is_group()
                    || info.is_tilemap()
                    || info.is_reference()
                    || info.is_smart_object()
                    || !sprite.layer_effectively_visible(layer)
                    || !sprite.layer_effectively_editable(layer)
            })
        {
            return Ok(None);
        }
        let Some(mask) = sprite.selection().active() else {
            return Ok(None);
        };
        let (width, height) = (i32::from(sprite.width), i32::from(sprite.height));
        let mask = mask.intersect_rect(Rect {
            x: 0,
            y: 0,
            w: sprite.width,
            h: sprite.height,
        });
        let selected = mask
            .spans()
            .into_iter()
            .flat_map(|(left, y, right)| (left..=right).map(move |x| (x, y)));
        let points: Vec<(u16, u16)> = match stroke {
            None => selected.map(|(x, y)| (x as u16, y as u16)).collect(),
            Some(brush) => {
                let mut points = BTreeSet::new();
                for (x, y) in selected.filter(|&(x, y)| on_edge(&mask, x, y)) {
                    brush.stamp(x, y, |left, y, right| {
                        if (0..height).contains(&y) {
                            for x in left.max(0)..=right.min(width - 1) {
                                points.insert((y as u16, x as u16));
                            }
                        }
                    });
                }
                points.into_iter().map(|(y, x)| (x, y)).collect()
            }
        };
        let ink = InkPaint {
            ink: Ink::Copy,
            primary: color,
            secondary: color,
            opacity: 255,
            tiled: TiledMode::default(),
        };
        self.named(
            if stroke.is_some() { "Stroke" } else { "Fill" },
            |session| {
                session.apply(|sprite| {
                    let pixels = sprite.ink_pixels(frame, layer, &points, &ink);
                    let old_bounds = cel_bounds(sprite, frame, layer);
                    Ok(sprite
                        .paint_native(frame, layer, &pixels)?
                        .then(|| paint_region(sprite, frame, layer, &points, old_bounds)))
                })
            },
        )
    }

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

/// Whether a selected pixel touches an unselected one or the canvas edge,
/// counting only its four sides.
fn on_edge(mask: &Mask, x: i32, y: i32) -> bool {
    [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .any(|(dx, dy)| !mask.contains(x + dx, y + dy))
}
