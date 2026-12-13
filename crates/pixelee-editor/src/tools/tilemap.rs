// SPDX-License-Identifier: GPL-2.0-only

//! Tilemap editing helpers for Draw Tiles mode and tile picking.

use crate::tools::brush::paint;
use crate::{Button, Command, InkSource, Point, Position, TilemapMode, ToolContext};
use pixelee_core::{InkPaint, Layer, LayerId, Mask, Sprite, TileEntry};
use std::collections::VecDeque;

/// Whether the active tool context is in Draw Tiles mode on a tilemap layer.
pub fn is_draw_tiles(context: &ToolContext) -> bool {
    context.tilemap_mode == TilemapMode::Tiles
        && context
            .layer
            .and_then(|id| context.sprite.layer(id))
            .is_some_and(Layer::is_tilemap)
}

/// The tile entry written for the pressed pointer button.
pub fn tile_entry(context: &ToolContext, erase: bool) -> TileEntry {
    match (erase, context.button) {
        (true, Button::Primary) => TileEntry::EMPTY,
        (true, Button::Secondary) | (false, Button::Secondary) => context.bg_tile,
        (false, Button::Primary) => context.fg_tile,
    }
}

/// Emits either [`Command::PaintTiles`] in Draw Tiles mode or [`Command::Paint`] otherwise.
pub(crate) fn paint_for(
    context: &ToolContext,
    points: Vec<Point>,
    ink: InkPaint,
    source: InkSource,
    erase: bool,
) -> Vec<Command> {
    if is_draw_tiles(context) {
        paint_tiles(points, tile_entry(context, erase))
    } else {
        paint(points, ink, source)
    }
}

pub(crate) fn paint_tiles(points: Vec<Point>, entry: TileEntry) -> Vec<Command> {
    if points.is_empty() {
        return Vec::new();
    }
    vec![Command::PaintTiles { points, entry }]
}

/// Picks the tile entry under canvas `at` on a tilemap layer.
pub fn pick_tile(sprite: &Sprite, frame: u16, layer: LayerId, at: Point) -> Option<TileEntry> {
    if at.0 >= sprite.width || at.1 >= sprite.height {
        return None;
    }
    let layer_info = sprite.layer(layer)?;
    if !layer_info.is_tilemap() {
        return None;
    }
    let tileset = sprite.layer_tileset(layer_info)?;
    let cel = sprite.cel(frame, layer)?;
    let tilemap = sprite.tilemap(frame, layer)?;
    let tw = i32::from(tileset.tile_width());
    let th = i32::from(tileset.tile_height());
    let tx = u16::try_from((i32::from(at.0) - i32::from(cel.x)).div_euclid(tw)).ok()?;
    let ty = u16::try_from((i32::from(at.1) - i32::from(cel.y)).div_euclid(th)).ok()?;
    tilemap.get(tx, ty)
}

/// Returns canvas points for every tile cell matched by a flood fill starting at `at`.
pub(crate) fn flood_tiles(
    context: &ToolContext,
    at: Position,
    contiguous: bool,
    mask: Option<&Mask>,
) -> Vec<Point> {
    let sprite = context.sprite;
    if !(0..i32::from(sprite.width)).contains(&at.0)
        || !(0..i32::from(sprite.height)).contains(&at.1)
        || mask.is_some_and(|mask| !mask.contains(at.0, at.1))
    {
        return Vec::new();
    }
    let Some(layer) = context.layer else {
        return Vec::new();
    };
    let Some(layer_info) = sprite.layer(layer).filter(|layer| layer.is_tilemap()) else {
        return Vec::new();
    };
    let Some(tileset) = sprite.layer_tileset(layer_info) else {
        return Vec::new();
    };
    let tilemap_cel = sprite
        .cel(context.frame, layer)
        .zip(sprite.tilemap(context.frame, layer));

    let tw = i32::from(tileset.tile_width());
    let th = i32::from(tileset.tile_height());
    let (ox, oy) = match tilemap_cel {
        Some((cel, _)) => (i32::from(cel.x), i32::from(cel.y)),
        None if !sprite.grid().is_empty() => (sprite.grid().x(), sprite.grid().y()),
        None => (0, 0),
    };
    let min_tx = (-ox).div_euclid(tw);
    let min_ty = (-oy).div_euclid(th);
    let max_tx = (i32::from(sprite.width) - 1 - ox).div_euclid(tw);
    let max_ty = (i32::from(sprite.height) - 1 - oy).div_euclid(th);
    let seed_tx = (at.0 - ox).div_euclid(tw);
    let seed_ty = (at.1 - oy).div_euclid(th);
    if !(min_tx..=max_tx).contains(&seed_tx) || !(min_ty..=max_ty).contains(&seed_ty) {
        return Vec::new();
    }

    let entry_at = |tx: i32, ty: i32| -> TileEntry {
        tilemap_cel
            .and_then(|(_, tilemap)| {
                u16::try_from(tx)
                    .ok()
                    .zip(u16::try_from(ty).ok())
                    .and_then(|(ux, uy)| tilemap.get(ux, uy))
            })
            .unwrap_or(TileEntry::EMPTY)
    };
    let seed = entry_at(seed_tx, seed_ty);

    let cell_point = |tx: i32, ty: i32| -> Option<Point> {
        let x0 = (ox + tx * tw).max(0);
        let y0 = (oy + ty * th).max(0);
        let x1 = (ox + (tx + 1) * tw).min(i32::from(sprite.width));
        let y1 = (oy + (ty + 1) * th).min(i32::from(sprite.height));
        for y in y0..y1 {
            for x in x0..x1 {
                if mask.is_none_or(|mask| mask.contains(x, y)) {
                    return Some((x as u16, y as u16));
                }
            }
        }
        None
    };

    let mut points = Vec::new();
    if !contiguous {
        for ty in min_ty..=max_ty {
            for tx in min_tx..=max_tx {
                if entry_at(tx, ty) == seed
                    && let Some(point) = cell_point(tx, ty)
                {
                    points.push(point);
                }
            }
        }
        return points;
    }

    let grid_w = (max_tx - min_tx + 1) as usize;
    let grid_h = (max_ty - min_ty + 1) as usize;
    let mut visited = vec![false; grid_w * grid_h];
    let mut queue = VecDeque::new();
    let idx_of =
        |tx: i32, ty: i32| -> usize { (ty - min_ty) as usize * grid_w + (tx - min_tx) as usize };
    visited[idx_of(seed_tx, seed_ty)] = true;
    queue.push_back((seed_tx, seed_ty, (at.0 as u16, at.1 as u16)));
    while let Some((tx, ty, point)) = queue.pop_front() {
        points.push(point);
        for (nx, ny) in [
            (tx > min_tx).then(|| (tx - 1, ty)),
            (tx < max_tx).then(|| (tx + 1, ty)),
            (ty > min_ty).then(|| (tx, ty - 1)),
            (ty < max_ty).then(|| (tx, ty + 1)),
        ]
        .into_iter()
        .flatten()
        {
            let idx = idx_of(nx, ny);
            if !visited[idx] && entry_at(nx, ny) == seed {
                visited[idx] = true;
                if let Some(next_point) = cell_point(nx, ny) {
                    queue.push_back((nx, ny, next_point));
                }
            }
        }
    }
    points
}
