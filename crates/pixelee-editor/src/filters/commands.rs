// SPDX-License-Identifier: GPL-2.0-only

//! The filter command, ported from `FilterManagerImpl` in
//! `src/app/commands/filters/filter_manager_impl.cpp` and the cel walk of
//! `ImagesCollector` in `src/doc/images_collector.cpp`.

use pixelee_codecs::{Error, Result};
use pixelee_core::ink::Pixel;
use pixelee_core::{CelData, Depth, LayerId, Mask, Rect, Sprite};

use super::{Channels, Filter, FilterSource};
use crate::session::{cel_bounds, paint_region};
use crate::{Document, Edit, Region, Session};

/// The cels a filter changes, like LibreSprite's `TARGET_ALL_FRAMES` and
/// `TARGET_ALL_LAYERS` flags. Only shown, editable image layers count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CelTarget {
    /// The cel of the current layer in the current frame.
    #[default]
    Current,
    /// The cels of the current layer in every frame.
    AllFrames,
    /// The cels of every layer in the current frame.
    AllLayers,
    /// Every cel.
    AllFramesAllLayers,
}

/// The channels and cels a filter changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterTarget {
    pub channels: Channels,
    pub cels: CelTarget,
}

impl Session {
    /// Applies `filter` to the target cels as one undo step. The shown
    /// selection limits the pixels; background layers keep their alpha.
    /// Indexed results use the palette of `frame`, as in LibreSprite.
    /// Linked cels are filtered once. Returns `None` when nothing changes.
    pub fn apply_filter(
        &mut self,
        frame: u16,
        layer: LayerId,
        filter: &Filter,
        target: FilterTarget,
    ) -> Result<Option<Edit>> {
        let sprite = self.sprite();
        if usize::from(frame) >= sprite.frames().len() {
            return Err(Error::Invalid("missing frame"));
        }
        if sprite.layer(layer).is_none() {
            return Err(Error::Invalid("missing layer"));
        }
        if !matches!(
            target.cels,
            CelTarget::AllLayers | CelTarget::AllFramesAllLayers
        ) {
            crate::smart_object::refuse_pixels(sprite, layer)?;
        }
        let area = canvas(sprite);
        let changes: Vec<_> = target_cels(sprite, frame, layer, target.cels)
            .into_iter()
            .map(|(at, cel_layer)| {
                let pixels = cel_pixels(
                    sprite,
                    frame,
                    (at, cel_layer),
                    filter,
                    target.channels,
                    area,
                );
                (at, cel_layer, pixels)
            })
            .filter(|(_, _, pixels)| !pixels.is_empty())
            .collect();
        if changes.is_empty() {
            return Ok(None);
        }
        self.apply(|sprite| {
            let mut region = None;
            for (at, layer, pixels) in &changes {
                let old_bounds = cel_bounds(sprite, *at, *layer);
                if sprite.paint_native(*at, *layer, pixels)? {
                    let points: Vec<_> = pixels.iter().map(|(point, _)| *point).collect();
                    let changed = paint_region(sprite, *at, *layer, &points, old_bounds);
                    region = Some(merge(region, changed));
                }
            }
            Ok(region)
        })
    }
}

/// The pixels `filter` would change in `area` of the current cel, for a
/// preview such as the visible part of the canvas. Like LibreSprite's
/// preview, it follows the selection and keeps the alpha of background
/// layers. Empty when the layer is not a shown, editable image layer with
/// a cel in `frame`.
pub fn filter_preview(
    sprite: &Sprite,
    frame: u16,
    layer: LayerId,
    filter: &Filter,
    channels: Channels,
    area: Rect,
) -> Vec<((u16, u16), Pixel)> {
    target_cels(sprite, frame, layer, CelTarget::Current)
        .into_iter()
        .next()
        .map_or_else(Vec::new, |cel| {
            cel_pixels(sprite, frame, cel, filter, channels, area)
        })
}

impl Document {
    /// Applies `filter` from the current frame and layer as one undo step.
    pub fn apply_filter(&mut self, filter: &Filter, target: FilterTarget) -> Result<Option<Edit>> {
        self.finish();
        let Some(layer) = self.layer() else {
            return Ok(None);
        };
        let frame = self.frame();
        self.session_mut()
            .apply_filter(frame, layer, filter, target)
    }

    /// The pixels `filter` would change in `area` of the current cel.
    pub fn filter_preview(
        &self,
        filter: &Filter,
        channels: Channels,
        area: Rect,
    ) -> Vec<((u16, u16), Pixel)> {
        self.layer().map_or_else(Vec::new, |layer| {
            filter_preview(self.sprite(), self.frame(), layer, filter, channels, area)
        })
    }
}

/// The new pixels of one cel, in canvas coordinates. `frame` picks the
/// palette; `cel` is the frame that holds the cel's own pixels.
fn cel_pixels(
    sprite: &Sprite,
    frame: u16,
    (at, layer): (u16, LayerId),
    filter: &Filter,
    channels: Channels,
    area: Rect,
) -> Vec<((u16, u16), Pixel)> {
    let (Some(cel), Some(image)) = (sprite.cel(at, layer), sprite.image(at, layer)) else {
        return Vec::new();
    };
    let background = sprite.layer(layer).is_some_and(|info| info.background());
    let channels = if background {
        channels.without(Channels::ALPHA)
    } else {
        channels
    };
    let has_background = sprite
        .layers()
        .first()
        .is_some_and(|info| info.background());
    let indexed = sprite.depth == Depth::Indexed;
    let source = FilterSource {
        image,
        x: cel.x.into(),
        y: cel.y.into(),
        width: sprite.width,
        height: sprite.height,
        palette: sprite.palette(frame),
        mask_index: (indexed && !has_background).then_some(sprite.transparent),
        fill: if indexed { sprite.transparent } else { 0 },
    };
    let mask: Option<&Mask> = sprite.selection().active();
    let area = match mask.and_then(Mask::bounds) {
        Some(bounds) => match intersect(area, bounds) {
            Some(area) => area,
            None => return Vec::new(),
        },
        None => area,
    };
    filter.apply(&source, channels, area, mask)
}

/// The (frame, layer) of each target cel's own pixels, once per image.
fn target_cels(
    sprite: &Sprite,
    frame: u16,
    layer: LayerId,
    cels: CelTarget,
) -> Vec<(u16, LayerId)> {
    let all_frames = matches!(cels, CelTarget::AllFrames | CelTarget::AllFramesAllLayers);
    let all_layers = matches!(cels, CelTarget::AllLayers | CelTarget::AllFramesAllLayers);
    let layers: Vec<LayerId> = if all_layers {
        // A layer counts when it and its groups are shown and editable.
        let mut groups: Vec<(u16, bool)> = Vec::new();
        let mut layers = Vec::new();
        for info in sprite.layers() {
            while groups
                .last()
                .is_some_and(|(level, _)| *level >= info.level())
            {
                groups.pop();
            }
            let open =
                groups.last().is_none_or(|(_, open)| *open) && info.visible() && info.editable();
            if info.is_group() {
                groups.push((info.level(), open));
            } else if open && !info.is_smart_object() && !info.is_reference() {
                layers.push(info.id());
            }
        }
        layers
    } else {
        sprite
            .layer(layer)
            .filter(|info| {
                !info.is_group()
                    && !info.is_smart_object()
                    && !info.is_reference()
                    && sprite.layer_effectively_visible(layer)
                    && sprite.layer_effectively_editable(layer)
            })
            .map(|info| vec![info.id()])
            .unwrap_or_default()
    };
    let frames: Vec<u16> = if all_frames {
        (0..sprite.frames().len() as u16).collect()
    } else {
        vec![frame]
    };
    let mut targets = Vec::new();
    for layer in layers {
        for &frame in &frames {
            if let Some(source) = own_frame(sprite, frame, layer)
                && !targets.contains(&(source, layer))
            {
                targets.push((source, layer));
            }
        }
    }
    targets
}

/// The frame whose cel holds the pixels that `frame` shows on `layer`.
fn own_frame(sprite: &Sprite, mut frame: u16, layer: LayerId) -> Option<u16> {
    loop {
        match &sprite.cel(frame, layer)?.data {
            CelData::Pixels(_) => return Some(frame),
            CelData::Tilemap(_) => return None,
            CelData::Link(previous) if *previous < frame => frame = *previous,
            CelData::Link(_) => return None,
        }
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

fn intersect(first: Rect, second: Rect) -> Option<Rect> {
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

fn union(first: Rect, second: Rect) -> Rect {
    let x = first.x.min(second.x);
    let y = first.y.min(second.y);
    let right = (first.x + i32::from(first.w)).max(second.x + i32::from(second.w));
    let bottom = (first.y + i32::from(first.h)).max(second.y + i32::from(second.h));
    Rect {
        x,
        y,
        w: (right - x) as u16,
        h: (bottom - y) as u16,
    }
}

/// Combines the regions of several cels like the session merges gesture
/// regions: one frame stays a frame, several frames become all frames.
fn merge(previous: Option<Region>, next: Region) -> Region {
    match (previous, next) {
        (None, region) => region,
        (
            Some(Region::Frame { frame, area }),
            Region::Frame {
                frame: other,
                area: other_area,
            },
        ) if frame == other => Region::Frame {
            frame,
            area: union(area, other_area),
        },
        (
            Some(Region::Frame { area, .. } | Region::AllFrames { area }),
            Region::Frame {
                area: other_area, ..
            }
            | Region::AllFrames { area: other_area },
        ) => Region::AllFrames {
            area: union(area, other_area),
        },
        _ => Region::Document,
    }
}
