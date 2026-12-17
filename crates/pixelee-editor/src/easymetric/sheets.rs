// SPDX-License-Identifier: GPL-2.0-only

//! Face slices and the Keep resize of the shared sheets.

use std::collections::BTreeMap;

use pixelee_codecs::{Error, Result};
use pixelee_core::{Cel, CelData, Depth, Image, Rect, Slice, SliceBounds, SliceKey, Sprite};
use pixelee_model3d::{Face, FaceSizes, Layout, UvCoord};

use super::lookup::{
    ROOT_KEY, face_slice, object_groups, object_layers, object_slice_name, shared_layers,
};

pub(crate) fn bounds(rect: Rect) -> SliceBounds {
    SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h))
}

/// Sets the frame-zero key of each face slice of the object `key` to its rect in `layout`, moved
/// down by `band_y`. A missing slice is created with the object's slice name and the face colour.
/// Keys on other frames are kept.
pub(crate) fn write_slices(
    sprite: &mut Sprite,
    key: &str,
    layout: &Layout,
    band_y: i32,
) -> Result<()> {
    for face in Face::ALL {
        let rect = layout.face_rect(face);
        let bounds = bounds(Rect {
            y: rect.y + band_y,
            ..rect
        });
        let slice_key = SliceKey::new(0, bounds);
        match face_slice(sprite, key, face) {
            Some(index) => sprite.edit_slice(index, |slice| slice.set_key(slice_key))?,
            None => {
                let mut slice = Slice::with_keys(object_slice_name(key, face), vec![slice_key]);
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

/// The frame-zero key of the object's slice for `face`, if it is not empty.
fn slice_rect(sprite: &Sprite, key: &str, face: Face) -> Option<Rect> {
    let index = face_slice(sprite, key, face)?;
    let bounds = sprite.slices()[index].key_at(0)?.bounds();
    (!bounds.is_empty()).then(|| Rect {
        x: bounds.x(),
        y: bounds.y(),
        w: bounds.width().min(u32::from(u16::MAX)) as u16,
        h: bounds.height().min(u32::from(u16::MAX)) as u16,
    })
}

/// The face sizes of the object `key`, from its slices. The root falls back like
/// [`FaceSizes::from_sprite`]; an object falls back to the root's sizes.
pub fn object_sizes(sprite: &Sprite, key: &str) -> FaceSizes {
    let mut sizes = FaceSizes::from_sprite(sprite);
    if key != ROOT_KEY {
        for face in Face::ALL {
            if let Some(rect) = slice_rect(sprite, key, face) {
                sizes.set(face, u32::from(rect.w), u32::from(rect.h));
            }
        }
    }
    sizes
}

/// Top of the object's band on the canvas: the frame-zero `y` of its TOP slice. The root's band,
/// and that of an object without a TOP slice, is at 0.
pub fn band_y(sprite: &Sprite, key: &str) -> i32 {
    if key == ROOT_KEY {
        return 0;
    }
    face_slice(sprite, key, Face::Top)
        .and_then(|index| sprite.slices()[index].key_at(0))
        .map_or(0, |slice_key| slice_key.bounds().y())
}

/// Each face's current rect in the object `key`: its frame-zero slice key, or its cell in the
/// exact layout of the object's sizes, in its band, when it has no slice.
pub fn object_rects(sprite: &Sprite, key: &str) -> [Rect; 6] {
    let layout = object_sizes(sprite, key).layout();
    let band = band_y(sprite, key);
    Face::ALL.map(|face| {
        slice_rect(sprite, key, face).unwrap_or_else(|| {
            let rect = layout.face_rect(face);
            Rect {
                y: rect.y + band,
                ..rect
            }
        })
    })
}

/// The canvas size the root and every object's band need, from the current slices.
pub fn atlas_size(sprite: &Sprite) -> (u32, u32) {
    let sheet = object_sizes(sprite, ROOT_KEY).layout().sheet_size();
    let (mut w, mut h) = (sheet.w, sheet.h);
    for (_, meta) in object_groups(sprite) {
        let band = object_sizes(sprite, &meta.key).layout().sheet_size();
        w = w.max(band.w);
        let bottom = i64::from(band_y(sprite, &meta.key)) + i64::from(band.h);
        h = h.max(bottom.clamp(0, i64::from(u32::MAX)) as u32);
    }
    (w, h)
}

/// Rounds half of `v` toward negative infinity.
pub(crate) fn floor_half(v: i32) -> i32 {
    v.div_euclid(2)
}

/// How a face's drawing follows a size change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResizeMode {
    /// Pixels keep their size, centred on each model axis; the rest is empty or cropped.
    #[default]
    Keep,
    /// Pixels are scaled to the new size with nearest-neighbour sampling in model space.
    Stretch,
}

/// The source index for destination index `i` of `n`, from a source `len` long. Pixel centres are
/// sampled in model space, so a face and its flipped opposite pick the same model pixels.
fn stretch_index(i: i32, n: i32, len: i32, flipped: bool) -> i32 {
    let m = if flipped { n - 1 - i } else { i };
    let sm = ((2 * i64::from(m) + 1) * i64::from(len) / (2 * i64::from(n))) as i32;
    if flipped { len - 1 - sm } else { sm }
}

/// Copies one face from `from` in `source` to `to` in `target`.
///
/// Keep copies without scaling. The old box's low corner lands at `origin` on each model axis, or
/// centred when no origin is given (an odd leftover goes to the high side); a flipped axis is
/// placed from the far side, so the same 3D point stays in place on every face. Pixels that
/// leave `to` are cropped. Stretch fills `to` by nearest-neighbour sampling of `from`.
pub(crate) fn copy_face(
    target: &mut Image,
    to: Rect,
    source: &Image,
    from: Rect,
    face: Face,
    mode: ResizeMode,
    origin: Option<[i32; 3]>,
) {
    let axes = face.axes();
    let along = |coord: UvCoord| {
        axes.into_iter()
            .find(|map| map.along == coord)
            .expect("each face maps u and v")
    };
    let (map_u, map_v) = (along(UvCoord::U), along(UvCoord::V));
    let mut put = |du: i32, dv: i32, su: i32, sv: i32| {
        let (Ok(sx), Ok(sy)) = (u16::try_from(from.x + su), u16::try_from(from.y + sv)) else {
            return;
        };
        let Some(pixel) = source.pixel(sx, sy) else {
            return;
        };
        let pixel = pixel.to_vec();
        target.set_pixel((to.x + du) as u16, (to.y + dv) as u16, &pixel);
    };
    let (old_w, old_h) = (i32::from(from.w), i32::from(from.h));
    let (new_w, new_h) = (i32::from(to.w), i32::from(to.h));
    if mode == ResizeMode::Stretch {
        for dv in 0..new_h {
            let sv = stretch_index(dv, new_h, old_h, map_v.flipped);
            for du in 0..new_w {
                put(du, dv, stretch_index(du, new_w, old_w, map_u.flipped), sv);
            }
        }
        return;
    }
    let shift = |map: pixelee_model3d::FaceAxis, old: i32, new: i32| {
        let low = origin.map_or_else(|| floor_half(new - old), |origin| origin[map.axis as usize]);
        if map.flipped { new - low - old } else { low }
    };
    let (shift_u, shift_v) = (shift(map_u, old_w, new_w), shift(map_v, old_h, new_h));
    for v in 0..old_h {
        let dv = shift_v + v;
        if dv < 0 || dv >= new_h {
            continue;
        }
        for u in 0..old_w {
            let du = shift_u + u;
            if du >= 0 && du < new_w {
                put(du, dv, u, v);
            }
        }
    }
}

/// Resizes the faces of the root and of every object to `sizes`, keeping each face's pixels
/// centred on the model axes (Keep), and lays the models out in bands: the root at the top, then
/// the objects in creation order, each one sheet high. Every pixel cel of each model's Base,
/// Texture and Depth is rebuilt on every frame and keeps only its own faces; the canvas becomes
/// the atlas size and the face slices move to the new rects. Returns false, changing nothing,
/// when there are no objects and the root has neither Base nor Texture.
pub(crate) fn rebuild_sheets(sprite: &mut Sprite, sizes: &FaceSizes) -> Result<bool> {
    rebuild_with(sprite, sizes, ResizeMode::Keep, None)
}

/// [`rebuild_sheets`] in `mode`. With `origins`, Keep places each listed object's old box at its
/// origin in the new box instead of centring it.
pub(crate) fn rebuild_with(
    sprite: &mut Sprite,
    sizes: &FaceSizes,
    mode: ResizeMode,
    origins: Option<&BTreeMap<String, [i32; 3]>>,
) -> Result<bool> {
    let mut keys = vec![ROOT_KEY.to_owned()];
    keys.extend(object_groups(sprite).into_iter().map(|(_, meta)| meta.key));
    let root = shared_layers(sprite);
    if keys.len() == 1 && root.base.is_none() && root.texture.is_none() {
        return Ok(false);
    }
    let layout = sizes.layout();
    let sheet = layout.sheet_size();
    let atlas_h = u16::try_from(u64::from(sheet.h) * keys.len() as u64)
        .map_err(|_| Error::Invalid("the objects do not fit on one canvas"))?;
    let items: Vec<_> = keys
        .iter()
        .enumerate()
        .map(|(band, key)| {
            (
                key.as_str(),
                (band as u32 * sheet.h) as i32,
                object_layers(sprite, key),
                object_rects(sprite, key),
            )
        })
        .collect();
    for &(key, band, layers, old) in &items {
        let origin = origins.and_then(|origins| origins.get(key)).copied();
        for layer in [layers.base, layers.texture, layers.depth]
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
                let mut rebuilt = Image::blank(sheet.w as u16, atlas_h, image.depth(), 0)?;
                for face in Face::ALL {
                    // Old rects are canvas coordinates; read them through the cel offset.
                    let from = Rect {
                        x: old[face.index()].x - i32::from(cel.x),
                        y: old[face.index()].y - i32::from(cel.y),
                        ..old[face.index()]
                    };
                    let to = layout.face_rect(face);
                    let to = Rect {
                        y: to.y + band,
                        ..to
                    };
                    copy_face(&mut rebuilt, to, image, from, face, mode, origin);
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
    }
    sprite.width = sheet.w as u16;
    sprite.height = atlas_h;
    for &(key, band, _, _) in &items {
        write_slices(sprite, key, &layout, band)?;
    }
    Ok(true)
}

/// A blank RGBA image the size of the canvas.
pub(crate) fn blank_canvas(sprite: &Sprite) -> Result<Image> {
    Ok(Image::blank(sprite.width, sprite.height, Depth::Rgba, 0)?)
}
