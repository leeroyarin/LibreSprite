// SPDX-License-Identifier: GPL-2.0-only

//! Laying out a box-shaped block across the six faces.

use pixelee_codecs::{Error, Result};
use pixelee_core::{Cel, CelData, Rect, Rgba, Sprite};
use pixelee_model3d::{Face, FaceSizes, MODEL_SIZE_MAX, UvCoord};

use super::lookup::object_layers;
use super::setup::{Seed, setup};
use super::sheets::{atlas_size, band_y, blank_canvas, object_sizes, rebuild_sheets};

/// A block centred in a model cell, per model axis X, Y and Z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockPlan {
    pub cell: [u32; 3],
    pub block: [u32; 3],
    pub origin: [u32; 3],
}

impl BlockPlan {
    /// Centres a `block` in a `cell`. Both are clamped to 1..=256, and the cell is at least as
    /// large as the block. An odd margin leaves the extra pixel after the block.
    pub fn new(block: [u32; 3], cell: [u32; 3]) -> Self {
        let mut plan = BlockPlan {
            cell: [1; 3],
            block: [1; 3],
            origin: [0; 3],
        };
        for axis in 0..3 {
            let size = block[axis].max(1);
            let room = cell[axis].max(size).clamp(1, MODEL_SIZE_MAX);
            plan.cell[axis] = room;
            plan.block[axis] = size.min(room);
            plan.origin[axis] = (room - plan.block[axis]) / 2;
        }
        plan
    }

    /// A `block` at `origin` in a `cell` of the model size. The cell is at least 1 on each axis,
    /// the block is clamped to 1..=cell and the origin to 0..=cell-block.
    pub fn at(block: [u32; 3], origin: [i32; 3], cell: [u32; 3]) -> Self {
        let mut plan = BlockPlan {
            cell: [1; 3],
            block: [1; 3],
            origin: [0; 3],
        };
        for axis in 0..3 {
            let room = cell[axis].max(1);
            plan.cell[axis] = room;
            plan.block[axis] = block[axis].clamp(1, room);
            let free = i64::from(room - plan.block[axis]);
            plan.origin[axis] = i64::from(origin[axis]).clamp(0, free) as u32;
        }
        plan
    }

    /// Face sizes that hold the cell: each face shows the cell's two axes it maps.
    pub fn face_sizes(&self) -> FaceSizes {
        box_face_sizes(self.cell)
    }

    /// First pixel and length of the block along one face coordinate.
    fn range(&self, face: Face, along: UvCoord) -> (u32, u32) {
        face.axes()
            .into_iter()
            .find(|map| map.along == along)
            .map_or((0, 0), |map| {
                let axis = map.axis as usize;
                let len = self.block[axis];
                let first = if map.flipped {
                    self.cell[axis] - self.origin[axis] - len
                } else {
                    self.origin[axis]
                };
                (first, len)
            })
    }
}

/// Face sizes of a model box X, Y, Z: TOP and DOWN are X×Z, FRONT and BACK X×Y, RIGHT and
/// LEFT Z×Y.
pub fn box_face_sizes(model: [u32; 3]) -> FaceSizes {
    let mut sizes = FaceSizes::uniform(1, 1);
    for face in Face::ALL {
        let [u, v] = face.axes().map(|map| model[map.axis as usize]);
        sizes.set(face, u, v);
    }
    sizes
}

/// Replaces the content of every face on `frame` with the block: Base gets the block in `color`,
/// Texture is cleared and Depth is flat grey, in the object `key`. The faces of every model are
/// resized to the cell first (Keep). Pixels outside the object's faces stay. Without sheets,
/// the root is set up first, unseeded.
pub(crate) fn start_from_block(
    sprite: &mut Sprite,
    key: &str,
    frame: u16,
    plan: &BlockPlan,
    color: Rgba,
) -> Result<()> {
    if usize::from(frame) >= sprite.frames().len() {
        return Err(Error::Invalid("missing frame"));
    }
    let mut shared = object_layers(sprite, key);
    if shared.base.is_none() && shared.texture.is_none() {
        setup(sprite, Seed::None)?;
        shared = object_layers(sprite, key);
    }
    let Some(base) = shared.base else {
        return Err(Error::Invalid("no Surface_Base layer"));
    };
    let sizes = plan.face_sizes();
    if object_sizes(sprite, key) != sizes
        || (u32::from(sprite.width), u32::from(sprite.height)) != atlas_size(sprite)
    {
        rebuild_sheets(sprite, &sizes)?;
    }
    let layout = sizes.layout();
    let band = band_y(sprite, key);
    let color = [color[0], color[1], color[2], 255];
    for (layer, block, fill) in [
        (Some(base), true, [0; 4]),
        (shared.texture, false, [0; 4]),
        (shared.depth, false, [128, 128, 128, 255]),
    ] {
        let Some(layer) = layer else {
            continue;
        };
        let mut image = blank_canvas(sprite)?;
        let old = sprite.cel(frame, layer).cloned();
        if let Some(Cel {
            x,
            y,
            data: CelData::Pixels(drawn),
            ..
        }) = &old
            && drawn.depth() == image.depth()
        {
            image.blit(drawn, i32::from(*x), i32::from(*y))?;
        }
        for face in Face::ALL {
            let rect = layout.face_rect(face);
            let rect = Rect {
                y: rect.y + band,
                ..rect
            };
            let (u0, ul) = plan.range(face, UvCoord::U);
            let (v0, vl) = plan.range(face, UvCoord::V);
            for v in 0..u32::from(rect.h) {
                for u in 0..u32::from(rect.w) {
                    let inside = (u0..u0 + ul).contains(&u) && (v0..v0 + vl).contains(&v);
                    let pixel = if block && inside { color } else { fill };
                    // Face rects lie inside the canvas.
                    image.set_pixel(
                        (rect.x as u32 + u) as u16,
                        (rect.y as u32 + v) as u16,
                        &pixel,
                    );
                }
            }
        }
        let cel = match old {
            Some(old) => Cel {
                x: 0,
                y: 0,
                data: CelData::Pixels(image),
                ..old
            },
            None => Cel::image(image),
        };
        sprite.set_cel(frame, layer, cel)?;
    }
    Ok(())
}
