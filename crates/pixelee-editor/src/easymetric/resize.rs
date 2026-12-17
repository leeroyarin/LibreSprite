// SPDX-License-Identifier: GPL-2.0-only

//! Model size, linked dimensions, unifying legacy object sizes and fitting the canvas.

use std::collections::BTreeMap;

use pixelee_codecs::{Error, Result};
use pixelee_core::user_data::PropertyValue;
use pixelee_core::{Cel, CelData, Rect, Slice, SliceKey, Sprite};
use pixelee_model3d::{Face, FaceSizes, MODEL_SIZE_MAX};

use super::block::{BlockPlan, box_face_sizes};
use super::lookup::{
    DEPTH, OBJECT_PROPERTY, ROOT_KEY, face_slice, find_layer, legacy_face, object_groups,
    object_layers,
};
use super::objects::{model_box, object_box};
use super::sheets::{
    ResizeMode, atlas_size, band_y, bounds, object_sizes, rebuild_sheets, rebuild_with,
};

/// Whether objects from before the shared model size need unifying: one has an offset, or face
/// sizes that differ from the root's.
pub fn needs_unify(sprite: &Sprite) -> bool {
    let root = object_sizes(sprite, ROOT_KEY);
    object_groups(sprite)
        .iter()
        .any(|(_, meta)| meta.offset != [0; 3] || object_sizes(sprite, &meta.key) != root)
}

/// Gives every object the size of the union of their boxes, placed by their offsets, and resets
/// the offsets. Each object's drawing moves without scaling, so it keeps its place in the union.
/// Returns the new model size, or `None` when nothing needed unifying.
pub(crate) fn unify(sprite: &mut Sprite) -> Result<Option<[u32; 3]>> {
    if !needs_unify(sprite) {
        return Ok(None);
    }
    let root = object_box(&object_sizes(sprite, ROOT_KEY));
    let groups = object_groups(sprite);
    // Offsets have Y up; the root sits at 0.
    let mut boxes = vec![(ROOT_KEY.to_owned(), [0i64; 3], root.map(i64::from))];
    for (_, meta) in &groups {
        let size = object_box(&object_sizes(sprite, &meta.key)).map(i64::from);
        boxes.push((meta.key.clone(), meta.offset.map(i64::from), size));
    }
    let mut lo = [0i64; 3];
    let mut hi = root.map(i64::from);
    for (_, offset, size) in &boxes[1..] {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(offset[axis]);
            hi[axis] = hi[axis].max(offset[axis] + size[axis]);
        }
    }
    let model: [u32; 3] = std::array::from_fn(|axis| {
        (hi[axis] - lo[axis]).clamp(1, i64::from(MODEL_SIZE_MAX)) as u32
    });
    // Each old box's low corner in the new box, with Y down.
    let origins: BTreeMap<String, [i32; 3]> = boxes
        .iter()
        .map(|(key, offset, size)| {
            let origin = [
                offset[0] - lo[0],
                hi[1] - (offset[1] + size[1]),
                offset[2] - lo[2],
            ];
            (key.clone(), origin.map(|v| v.clamp(-65536, 65536) as i32))
        })
        .collect();
    rebuild_with(
        sprite,
        &box_face_sizes(model),
        ResizeMode::Keep,
        Some(&origins),
    )?;
    for (id, meta) in groups {
        let meta = super::meta::ObjectMeta {
            offset: [0; 3],
            ..meta
        };
        let mut data = sprite.layer(id).expect("listed group").user_data().clone();
        data.set_user_property(OBJECT_PROPERTY, PropertyValue::String(meta.to_string()))?;
        sprite.edit_layer(id, |layer| layer.set_user_data(data))?;
    }
    Ok(Some(model))
}

/// Whether every model already has `sizes` and the canvas fits them, with nothing to unify.
fn fits(sprite: &Sprite, sizes: &FaceSizes) -> bool {
    let canvas = (u32::from(sprite.width), u32::from(sprite.height));
    !needs_unify(sprite) && object_sizes(sprite, ROOT_KEY) == *sizes && canvas == atlas_size(sprite)
}

/// Resizes the shared model to `model` (each side clamped to 1..=256) in `mode`, on every frame of
/// every object. Objects are unified first when needed.
pub(crate) fn resize_model(sprite: &mut Sprite, model: [u32; 3], mode: ResizeMode) -> Result<()> {
    let sizes = box_face_sizes(model.map(|side| side.clamp(1, MODEL_SIZE_MAX)));
    if fits(sprite, &sizes) {
        return Ok(());
    }
    unify(sprite)?;
    rebuild_with(sprite, &sizes, mode, None)?;
    Ok(())
}

/// Whether [`link_dims`] for the object `key` takes the legacy per-face path: the root has no
/// sheets.
pub fn links_legacy_faces(sprite: &Sprite, key: &str) -> bool {
    let layers = object_layers(sprite, key);
    key == ROOT_KEY && layers.base.is_none() && layers.texture.is_none()
}

/// Sets `face` of the object `key` to `w` × `h` (each clamped to 1..=256) and every other face to
/// match: the face sets its two model sides and the rest keep theirs. Every object follows,
/// keeping its pixels (Keep). A root without sheets resizes its legacy per-face layers instead.
pub(crate) fn link_dims(sprite: &mut Sprite, key: &str, face: Face, w: u32, h: u32) -> Result<()> {
    if links_legacy_faces(sprite, key) {
        return link_legacy(sprite, face, w, h);
    }
    let layers = object_layers(sprite, key);
    if layers.base.is_none() && layers.texture.is_none() {
        return Err(Error::Invalid("no such object"));
    }
    let mut sizes = object_sizes(sprite, key);
    sizes.link(face, w, h);
    if fits(sprite, &sizes) {
        return Ok(());
    }
    unify(sprite)?;
    rebuild_with(sprite, &sizes, ResizeMode::Keep, None)?;
    Ok(())
}

/// The legacy per-face path of [`link_dims`]: face slices are resized in place, the canvas only
/// grows, and each face's Base and Texture cels (and `Surface_DEPTH`) are padded or cropped at
/// their top-left corner.
fn link_legacy(sprite: &mut Sprite, face: Face, w: u32, h: u32) -> Result<()> {
    let mut sizes = FaceSizes::from_sprite(sprite);
    for f in Face::ALL {
        if face_slice(sprite, ROOT_KEY, f).is_none() {
            let legacy = legacy_face(sprite, f);
            let image = [legacy.base, legacy.texture]
                .into_iter()
                .flatten()
                .find_map(|layer| match &sprite.cel(0, layer)?.data {
                    CelData::Pixels(image) => Some((image.width(), image.height())),
                    _ => None,
                });
            let (iw, ih) = image.unwrap_or((sprite.width, sprite.height));
            sizes.set(f, u32::from(iw), u32::from(ih));
        }
    }
    sizes.link(face, w, h);
    let size = |f: Face| {
        let size = sizes.get(f);
        // Linked sides are at most 256.
        (size.w as u16, size.h as u16)
    };

    // The canvas grows to hold every slice key at its new size, and never shrinks.
    let (mut max_w, mut max_h) = (i64::from(sprite.width), i64::from(sprite.height));
    for f in Face::ALL {
        let (fw, fh) = size(f);
        if let Some(index) = face_slice(sprite, ROOT_KEY, f) {
            for key in sprite.slices()[index].keys() {
                max_w = max_w.max(i64::from(key.bounds().x()) + i64::from(fw));
                max_h = max_h.max(i64::from(key.bounds().y()) + i64::from(fh));
            }
        }
        max_w = max_w.max(i64::from(fw));
        max_h = max_h.max(i64::from(fh));
    }
    let too_big = || Error::Invalid("the faces do not fit on one canvas");
    sprite.width = u16::try_from(max_w).map_err(|_| too_big())?;
    sprite.height = u16::try_from(max_h).map_err(|_| too_big())?;

    for f in Face::ALL {
        let (fw, fh) = size(f);
        match face_slice(sprite, ROOT_KEY, f) {
            None => {
                let rect = Rect {
                    x: 0,
                    y: 0,
                    w: fw,
                    h: fh,
                };
                let mut slice =
                    Slice::with_keys(f.slice_name(), vec![SliceKey::new(0, bounds(rect))]);
                slice.set_color(Some(f.color()));
                sprite.add_slice(slice);
            }
            Some(index) => {
                let keys: Vec<SliceKey> = sprite.slices()[index].keys().to_vec();
                sprite.edit_slice(index, |slice| {
                    if keys.is_empty() {
                        let rect = Rect {
                            x: 0,
                            y: 0,
                            w: fw,
                            h: fh,
                        };
                        slice.set_key(SliceKey::new(0, bounds(rect)));
                    }
                    for mut key in keys {
                        let old = key.bounds();
                        key.set_bounds(bounds(Rect {
                            x: old.x(),
                            y: old.y(),
                            w: fw,
                            h: fh,
                        }));
                        slice.set_key(key);
                    }
                })?;
            }
        }
        let legacy = legacy_face(sprite, f);
        for layer in [legacy.base, legacy.texture].into_iter().flatten() {
            resize_cels(sprite, layer, fw, fh)?;
        }
    }
    if let Some(depth) = find_layer(sprite, DEPTH) {
        let side = |faces: [Face; 3], pick: fn((u16, u16)) -> u16| {
            faces.into_iter().map(|f| pick(size(f))).max().unwrap_or(1)
        };
        let faces = [Face::Top, Face::Front, Face::Right];
        resize_cels(sprite, depth, side(faces, |s| s.0), side(faces, |s| s.1))?;
    }
    Ok(())
}

/// Pads or crops every pixel cel of `layer` to `w` × `h` at its top-left corner.
fn resize_cels(sprite: &mut Sprite, layer: pixelee_core::LayerId, w: u16, h: u16) -> Result<()> {
    for frame in 0..sprite.frames().len() as u16 {
        let Some(cel) = sprite.cel(frame, layer) else {
            continue;
        };
        let CelData::Pixels(image) = &cel.data else {
            continue;
        };
        let resized = image.crop(Rect { x: 0, y: 0, w, h }, 0)?;
        let cel = Cel {
            data: CelData::Pixels(resized),
            ..cel.clone()
        };
        sprite.set_cel(frame, layer, cel)?;
    }
    Ok(())
}

/// Indices of the `<key>:<FACE>` slices whose object no longer exists.
fn orphan_slices(sprite: &Sprite) -> Vec<usize> {
    let keys: Vec<String> = object_groups(sprite)
        .into_iter()
        .map(|(_, meta)| meta.key)
        .collect();
    sprite
        .slices()
        .iter()
        .enumerate()
        .filter(|(_, slice)| {
            slice.name().rsplit_once(':').is_some_and(|(key, face)| {
                Face::ALL.iter().any(|f| f.slice_name() == face)
                    && !keys.iter().any(|listed| listed == key)
            })
        })
        .map(|(index, _)| index)
        .collect()
}

/// Whether the canvas reconcile works on objects: objects exist, or slices of removed ones remain.
pub fn reconciles_objects(sprite: &Sprite) -> bool {
    !object_groups(sprite).is_empty() || !orphan_slices(sprite).is_empty()
}

/// Fits the canvas to the models after it was resized or objects were removed some other way.
///
/// With objects, or slices left by removed ones, those slices go, objects are unified if needed,
/// and the canvas and bands go back to the exact atlas at the root's sizes, closing any gap.
/// Otherwise a canvas resized by hand rescales the model: X and Z by the width ratio, Y by the
/// height ratio (rounded, 1..=256), and each face keeps its pixels centred.
pub(crate) fn reconcile(sprite: &mut Sprite) -> Result<()> {
    if reconciles_objects(sprite) {
        for index in orphan_slices(sprite).into_iter().rev() {
            sprite.remove_slice(index)?;
        }
        unify(sprite)?;
        let sizes = FaceSizes::from_sprite(sprite);
        let sheet_h = sizes.layout().sheet_size().h as i32;
        let gap = object_groups(sprite)
            .iter()
            .enumerate()
            .any(|(index, (_, meta))| band_y(sprite, &meta.key) != (index as i32 + 1) * sheet_h);
        let canvas = (u32::from(sprite.width), u32::from(sprite.height));
        if gap || canvas != atlas_size(sprite) {
            rebuild_sheets(sprite, &sizes)?;
        }
        return Ok(());
    }
    // Without sheets the rebuild changes nothing.
    let (exact_w, exact_h) = atlas_size(sprite);
    let canvas = (u32::from(sprite.width), u32::from(sprite.height));
    if canvas == (exact_w, exact_h) {
        return Ok(());
    }
    let sx = f64::from(canvas.0) / f64::from(exact_w);
    let sy = f64::from(canvas.1) / f64::from(exact_h);
    let [x, y, z] = model_box(sprite);
    let scale = |side: u32, by: f64| {
        (f64::from(side) * by)
            .round()
            .clamp(1.0, f64::from(MODEL_SIZE_MAX)) as u32
    };
    rebuild_sheets(
        sprite,
        &box_face_sizes([scale(x, sx), scale(y, sy), scale(z, sx)]),
    )?;
    Ok(())
}

/// The lines asking to resize the model from `old` to `new`, with `objects` counting the root.
pub fn model_size_prompt(objects: usize, new: [u32; 3], old: [u32; 3]) -> [String; 3] {
    let what = if objects > 1 {
        format!("all {objects} objects")
    } else {
        "the model".to_owned()
    };
    let [w, h, d] = new;
    let [ow, oh, od] = old;
    [
        format!("Resize {what} to {w} x {h} x {d} (was {ow} x {oh} x {od})?"),
        "Stretch: every view's drawing is scaled to the new size.".to_owned(),
        "Keep pixels: drawings stay their size, centred; the rest is empty.".to_owned(),
    ]
}

/// The tip after resizing the model.
pub fn model_size_tip(model: [u32; 3], mode: ResizeMode) -> String {
    let [w, h, d] = model;
    let how = match mode {
        ResizeMode::Stretch => "stretched",
        ResizeMode::Keep => "pixels kept",
    };
    format!("Model size {w} x {h} x {d} ({how})")
}

/// The tip after objects were unified to `model`.
pub fn unify_tip(model: [u32; 3]) -> String {
    let [x, y, z] = model;
    format!("Objects now share one {x} x {y} x {z} model space (undo to revert)")
}

/// The tip after a block layout.
pub fn block_tip(plan: &BlockPlan) -> String {
    let [bx, by, bz] = plan.block;
    let [cx, cy, cz] = plan.cell;
    format!("Block {bx}x{by}x{bz} in cells {cx}x{cy}x{cz}")
}
