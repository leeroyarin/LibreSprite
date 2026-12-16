// SPDX-License-Identifier: GPL-2.0-only

//! Face slices and the Keep resize of the shared sheets.

use pixelee_codecs::Result;
use pixelee_core::{Cel, CelData, Depth, Image, Rect, Slice, SliceBounds, SliceKey, Sprite};
use pixelee_model3d::{Face, FaceSizes, Layout, UvCoord};

use super::lookup::shared_layers;

pub(crate) fn bounds(rect: Rect) -> SliceBounds {
    SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h))
}

/// Sets each face slice's frame-zero key to its rect in `layout`. A missing face slice is created
/// with the face's slice name and colour. Keys on other frames are kept.
pub(crate) fn write_slices(sprite: &mut Sprite, layout: &Layout) -> Result<()> {
    for face in Face::ALL {
        let key = SliceKey::new(0, bounds(layout.face_rect(face)));
        let index = sprite
            .slices()
            .iter()
            .position(|slice| Face::from_name(slice.name()) == Some(face));
        match index {
            Some(index) => sprite.edit_slice(index, |slice| slice.set_key(key))?,
            None => {
                let mut slice = Slice::with_keys(face.slice_name(), vec![key]);
                slice.set_color(Some(face.color()));
                sprite.add_slice(slice);
            }
        }
    }
    Ok(())
}

/// Sets the canvas to the sheet size of `layout`. Cels keep their positions.
pub(crate) fn set_canvas(sprite: &mut Sprite, layout: &Layout) {
    let sheet = layout.sheet_size();
    // Faces are at most 1024 pixels, so a sheet is at most 3072 × 2048.
    sprite.width = sheet.w as u16;
    sprite.height = sheet.h as u16;
}

/// Each face's current rect: its frame-zero slice key, or its cell in the exact layout of the
/// fallback sizes when it has no slice.
fn current_rects(sprite: &Sprite) -> [Rect; 6] {
    let layout = FaceSizes::from_sprite(sprite).layout();
    Face::ALL.map(|face| {
        sprite
            .slices()
            .iter()
            .find(|slice| Face::from_name(slice.name()) == Some(face))
            .and_then(|slice| slice.key_at(0))
            .map(|key| key.bounds())
            .filter(|bounds| !bounds.is_empty())
            .map_or(layout.face_rect(face), |b| Rect {
                x: b.x(),
                y: b.y(),
                w: b.width().min(u32::from(u16::MAX)) as u16,
                h: b.height().min(u32::from(u16::MAX)) as u16,
            })
    })
}

/// Rounds half of `v` toward negative infinity.
fn floor_half(v: i32) -> i32 {
    v.div_euclid(2)
}

/// Copies one face from `from` in `source` to `to` in `target` without scaling. The face stays
/// centred on each model axis: a flipped axis keeps its centre from the far side, so the same 3D
/// point stays in place on every face. Pixels that leave `to` are cropped.
pub(crate) fn copy_face_keep(target: &mut Image, to: Rect, source: &Image, from: Rect, face: Face) {
    let mut shift = [0i32; 2];
    for map in face.axes() {
        let (old, new, slot) = match map.along {
            UvCoord::U => (i32::from(from.w), i32::from(to.w), 0),
            UvCoord::V => (i32::from(from.h), i32::from(to.h), 1),
        };
        let offset = floor_half(new - old);
        shift[slot] = if map.flipped {
            new - offset - old
        } else {
            offset
        };
    }
    for v in 0..i32::from(from.h) {
        let dv = shift[1] + v;
        if dv < 0 || dv >= i32::from(to.h) {
            continue;
        }
        for u in 0..i32::from(from.w) {
            let du = shift[0] + u;
            if du < 0 || du >= i32::from(to.w) {
                continue;
            }
            let (Ok(sx), Ok(sy)) = (u16::try_from(from.x + u), u16::try_from(from.y + v)) else {
                continue;
            };
            let Some(pixel) = source.pixel(sx, sy) else {
                continue;
            };
            let pixel = pixel.to_vec();
            target.set_pixel((to.x + du) as u16, (to.y + dv) as u16, &pixel);
        }
    }
}

/// Resizes the faces to `sizes`, keeping each face's pixels centred on the model axes (Keep).
/// Every pixel cel of Base, Texture and Depth is rebuilt on every frame, the canvas becomes the
/// new sheet size and the face slices move to the new rects. Returns false, changing nothing,
/// when the sprite has neither Base nor Texture.
pub(crate) fn rebuild_sheets(sprite: &mut Sprite, sizes: &FaceSizes) -> Result<bool> {
    let shared = shared_layers(sprite);
    if shared.base.is_none() && shared.texture.is_none() {
        return Ok(false);
    }
    let old = current_rects(sprite);
    let layout = sizes.layout();
    let sheet = layout.sheet_size();
    for layer in [shared.base, shared.texture, shared.depth]
        .into_iter()
        .flatten()
    {
        for frame in 0..sprite.frames().len() as u16 {
            let Some(cel) = sprite.cel(frame, layer) else {
                continue;
            };
            let CelData::Pixels(image) = &cel.data else {
                continue;
            };
            let mut rebuilt = Image::blank(sheet.w as u16, sheet.h as u16, image.depth(), 0)?;
            for face in Face::ALL {
                // Old rects are canvas coordinates; read them through the cel offset.
                let from = Rect {
                    x: old[face.index()].x - i32::from(cel.x),
                    y: old[face.index()].y - i32::from(cel.y),
                    ..old[face.index()]
                };
                copy_face_keep(&mut rebuilt, layout.face_rect(face), image, from, face);
            }
            let cel = Cel {
                x: 0,
                y: 0,
                data: CelData::Pixels(rebuilt),
                ..cel.clone()
            };
            sprite.set_cel(frame, layer, cel)?;
        }
    }
    set_canvas(sprite, &layout);
    write_slices(sprite, &layout)?;
    Ok(true)
}

/// A blank RGBA image the size of the canvas.
pub(crate) fn blank_canvas(sprite: &Sprite) -> Result<Image> {
    Ok(Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?)
}
