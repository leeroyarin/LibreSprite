// SPDX-License-Identifier: GPL-2.0-only

//! Easymetric objects: extra models stored as `Object: <name>` groups, each with its own Base,
//! Texture and Depth sheets in a band of the canvas below the root model's.

use pixelee_codecs::{Error, Result};
use pixelee_core::user_data::PropertyValue;
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerId, Rgba, Sprite};
use pixelee_model3d::{Face, FaceSizes, UvCoord};

use super::block::{BlockPlan, box_face_sizes, start_from_block};
use super::lookup::{
    BASE, DEPTH, OBJECT_PREFIX, OBJECT_PROPERTY, ROOT_KEY, ROOT_PROPERTY, TEXTURE, display_name,
    find_object_group, object_groups, object_layers, object_meta, object_slice_name,
};
use super::meta::{ObjectMeta, RootProps};
use super::sheets::{
    atlas_size, band_y, blank_canvas, floor_half, object_rects, object_sizes, rebuild_sheets,
};

/// Display name of the root object.
pub const ROOT_NAME: &str = "Object 1";
/// Default colour of a new object's block.
pub const NEW_OBJECT_COLOR: Rgba = [34, 32, 52, 255];
/// Alpha of the other objects' pixels drawn faded under the focused object.
pub const GHOST_ALPHA: u8 = 90;
/// A face pixel counts as drawn when its alpha is above this.
pub const DRAWN_ALPHA: u8 = 16;

/// The root object's settings, or the defaults.
pub fn root_props(sprite: &Sprite) -> RootProps {
    match sprite
        .user_data
        .user_properties()
        .and_then(|map| map.get(ROOT_PROPERTY))
    {
        Some(PropertyValue::String(text)) => RootProps::parse(text),
        _ => RootProps::default(),
    }
}

/// The root model's size: FRONT width and height, and RIGHT width.
pub fn model_box(sprite: &Sprite) -> [u32; 3] {
    let sizes = FaceSizes::from_sprite(sprite);
    let (front, right) = (sizes.get(Face::Front), sizes.get(Face::Right));
    [front.w, front.h, right.w]
}

/// An object's box from its faces: the largest side each axis shows.
fn object_box(sizes: &FaceSizes) -> [u32; 3] {
    let w = |face| sizes.get(face).w;
    let h = |face| sizes.get(face).h;
    [
        w(Face::Front)
            .max(w(Face::Back))
            .max(w(Face::Top))
            .max(w(Face::Down)),
        h(Face::Front)
            .max(h(Face::Back))
            .max(h(Face::Left))
            .max(h(Face::Right)),
        w(Face::Left)
            .max(w(Face::Right))
            .max(h(Face::Top))
            .max(h(Face::Down)),
    ]
}

/// A key for a new object named `name`: its ASCII letters, digits, `_` and `-`, or `Object`
/// when none are left. A key in use, or `root`, gets 2, 3, … appended.
pub fn unique_object_key(sprite: &Sprite, name: &str) -> String {
    let mut base: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();
    if base.is_empty() {
        base = "Object".to_owned();
    }
    let taken = |key: &str| key == "root" || find_object_group(sprite, key).is_some();
    let mut key = base.clone();
    let mut n = 2;
    while taken(&key) {
        key = format!("{base}{n}");
        n += 1;
    }
    key
}

/// The block a new object starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockSpec {
    /// Size on X, Y and Z, clamped to 1..=model size.
    pub size: [u32; 3],
    /// First voxel on X, Y (from the top) and Z (from the back), clamped into the model.
    pub origin: [i32; 3],
    /// Zero-based frame, clamped to the last frame.
    pub frame: u16,
    /// Made opaque.
    pub color: Rgba,
}

impl Default for BlockSpec {
    fn default() -> Self {
        Self {
            size: [8; 3],
            origin: [0; 3],
            frame: 0,
            color: NEW_OBJECT_COLOR,
        }
    }
}

/// What [`super::Session::new_surface_object`] creates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewObject {
    pub name: String,
    pub block: Option<BlockSpec>,
}

impl Default for NewObject {
    fn default() -> Self {
        Self {
            name: "Object".to_owned(),
            block: None,
        }
    }
}

/// Adds an object group with blank sheets on every frame, lays every model out in bands at the
/// root model's size and paints the optional block. Returns the new key.
pub(crate) fn new_object(sprite: &mut Sprite, spec: &NewObject) -> Result<String> {
    if object_layers(sprite, ROOT_KEY).base.is_none() {
        return Err(Error::Invalid(
            "the document has no Surface_Base (Object 1) to add objects to",
        ));
    }
    if sprite.depth != Depth::Rgba {
        return Err(Error::Invalid("Six Surface objects need an RGB sprite"));
    }
    let key = unique_object_key(sprite, &spec.name);
    let order = object_groups(sprite)
        .iter()
        .map(|(_, meta)| meta.order.saturating_add(1))
        .fold(1, i32::max);
    // Slices left by a group removed outside Delete Object would shadow the new ones.
    remove_object_slices(sprite, &key)?;

    let model = model_box(sprite);
    let meta = ObjectMeta {
        key: key.clone(),
        order,
        ..ObjectMeta::default()
    };
    let mut group = Layer::group(format!("{OBJECT_PREFIX}{}", spec.name));
    let mut data = group.user_data().clone();
    data.set_user_property(OBJECT_PROPERTY, PropertyValue::String(meta.to_string()))?;
    group.set_user_data(data);
    let tree = vec![
        (group, 0),
        (Layer::image(DEPTH), 1),
        (Layer::image(BASE), 1),
        (Layer::image(TEXTURE), 1),
    ];
    let ids = sprite.insert_layer_tree_after(tree, None)?;
    for frame in 0..sprite.frames().len() as u16 {
        for &layer in &ids[1..] {
            sprite.set_cel(frame, layer, Cel::image(blank_canvas(sprite)?))?;
        }
    }
    rebuild_sheets(sprite, &box_face_sizes(model))?;

    if let Some(block) = &spec.block {
        let plan = BlockPlan::at(block.size, block.origin, model);
        let last = sprite.frames().len().saturating_sub(1) as u16;
        start_from_block(sprite, &key, block.frame.min(last), &plan, block.color)?;
    }
    Ok(key)
}

/// Removes every `<key>:<FACE>` slice.
fn remove_object_slices(sprite: &mut Sprite, key: &str) -> Result<()> {
    let names = Face::ALL.map(|face| object_slice_name(key, face));
    for index in (0..sprite.slices().len()).rev() {
        if names
            .iter()
            .any(|name| name == sprite.slices()[index].name())
        {
            sprite.remove_slice(index)?;
        }
    }
    Ok(())
}

/// Removes an object's group, sheets and slices on every frame and closes its band.
pub(crate) fn delete_object(sprite: &mut Sprite, key: &str) -> Result<()> {
    if key == ROOT_KEY {
        return Err(Error::Invalid("Object 1 cannot be deleted"));
    }
    let Some(group) = find_object_group(sprite, key) else {
        return Err(Error::Invalid("no such object"));
    };
    remove_object_slices(sprite, key)?;
    sprite.remove_layer(group)?;
    let sizes = FaceSizes::from_sprite(sprite);
    rebuild_sheets(sprite, &sizes)?;
    Ok(())
}

/// Changes to one object's settings. `None` keeps a setting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObjectEdit {
    /// A manual rank when 0 or more, automatic when negative.
    pub rank: Option<i32>,
    pub visible: Option<bool>,
    /// A new display name. Ignored for the root and when empty.
    pub name: Option<String>,
}

pub(crate) fn set_object(sprite: &mut Sprite, key: &str, edit: &ObjectEdit) -> Result<()> {
    if key == ROOT_KEY {
        let mut props = root_props(sprite);
        if let Some(rank) = edit.rank {
            props.rank = rank;
        }
        if let Some(visible) = edit.visible {
            props.hidden = !visible;
        }
        let mut data = sprite.user_data.clone();
        data.set_user_property(ROOT_PROPERTY, PropertyValue::String(props.to_string()))?;
        sprite.user_data = data;
        return Ok(());
    }
    let Some(group) = find_object_group(sprite, key) else {
        return Err(Error::Invalid("no such object"));
    };
    let layer = sprite.layer(group).expect("found group");
    let mut meta = object_meta(layer).expect("object group");
    if let Some(rank) = edit.rank {
        meta.rank = rank;
    }
    let mut data = layer.user_data().clone();
    data.set_user_property(OBJECT_PROPERTY, PropertyValue::String(meta.to_string()))?;
    let name = edit
        .name
        .as_deref()
        .filter(|name| !name.is_empty())
        .map(|name| format!("{OBJECT_PREFIX}{name}"));
    sprite.edit_layer(group, |layer| {
        layer.set_user_data(data);
        if let Some(name) = name {
            layer.set_name(name);
        }
        if let Some(visible) = edit.visible {
            layer.set_visible(visible);
        }
    })?;
    Ok(())
}

/// The drawn extent of an object on one frame, in model voxels: X right, Y down from the top and
/// Z forward from the back. `hi` is exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaintedBox {
    pub lo: [i32; 3],
    pub hi: [i32; 3],
}

impl PaintedBox {
    pub fn volume(&self) -> u64 {
        (0..3)
            .map(|axis| (i64::from(self.hi[axis]) - i64::from(self.lo[axis])).max(0) as u64)
            .product()
    }
}

/// The box around what is drawn on the object's Base faces on `frame`. Each drawn face gives the
/// two axes it shows; an axis no drawn face shows spans the whole model. `None` when nothing is
/// drawn, or when there is no RGBA Base cel on `frame`.
pub fn painted_box(sprite: &Sprite, key: &str, frame: u16) -> Option<PaintedBox> {
    let base = object_layers(sprite, key).base?;
    let cel = sprite.cel(frame, base)?;
    let CelData::Pixels(image) = &cel.data else {
        return None;
    };
    if image.depth() != Depth::Rgba {
        return None;
    }
    let rects = object_rects(sprite, key);
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for face in Face::ALL {
        let rect = rects[face.index()];
        let mut range: Option<[i32; 4]> = None;
        for v in 0..i32::from(rect.h) {
            for u in 0..i32::from(rect.w) {
                let x = rect.x + u - i32::from(cel.x);
                let y = rect.y + v - i32::from(cel.y);
                let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                    continue;
                };
                if image.pixel(x, y).is_none_or(|pixel| pixel[3] == 0) {
                    continue;
                }
                let r = range.get_or_insert([u, u + 1, v, v + 1]);
                *r = [r[0].min(u), r[1].max(u + 1), r[2].min(v), r[3].max(v + 1)];
            }
        }
        let Some([u0, u1, v0, v1]) = range else {
            continue;
        };
        for map in face.axes() {
            let (a0, a1, len) = match map.along {
                UvCoord::U => (u0, u1, i32::from(rect.w)),
                UvCoord::V => (v0, v1, i32::from(rect.h)),
            };
            let (a0, a1) = if map.flipped {
                (len - a1, len - a0)
            } else {
                (a0, a1)
            };
            let axis = map.axis as usize;
            lo[axis] = lo[axis].min(a0);
            hi[axis] = hi[axis].max(a1);
        }
    }
    if lo == [i32::MAX; 3] {
        return None;
    }
    let sizes = object_sizes(sprite, key);
    let (front, right) = (sizes.get(Face::Front), sizes.get(Face::Right));
    let model = [front.w, front.h, right.w];
    for axis in 0..3 {
        if lo[axis] == i32::MAX {
            lo[axis] = 0;
            hi[axis] = model[axis] as i32;
        }
    }
    Some(PaintedBox { lo, hi })
}

/// Where a new object's block goes next to a reference object.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// Centred in the reference.
    #[default]
    Center,
    Above,
    Below,
    Right,
    Left,
    Front,
    Back,
}

impl Place {
    /// `above` or `top`, `below` or `bottom`, `right`, `left`, `front` and `back`; any other text
    /// is [`Place::Center`].
    pub fn from_name(name: &str) -> Self {
        match name {
            "above" | "top" => Place::Above,
            "below" | "bottom" => Place::Below,
            "right" => Place::Right,
            "left" => Place::Left,
            "front" => Place::Front,
            "back" => Place::Back,
            _ => Place::Center,
        }
    }
}

/// A block placed in the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub block: [u32; 3],
    pub origin: [i32; 3],
    /// False when the block was cut or moved to stay inside the model.
    pub fits: bool,
}

/// Places a `block` next to what is drawn in the object `reference` on `frame`, or next to the
/// whole model when nothing is drawn. It is centred on every axis, then moved to the `place` side
/// on one, then cut and moved to stay inside the model.
pub fn place_block(
    sprite: &Sprite,
    reference: &str,
    frame: u16,
    block: [u32; 3],
    place: Place,
) -> Placement {
    let model = model_box(sprite);
    let found = painted_box(sprite, reference, frame).unwrap_or(PaintedBox {
        lo: [0; 3],
        hi: model.map(|side| side as i32),
    });
    let (lo, hi) = (found.lo, found.hi);
    let size = block.map(|side| side.min(i32::MAX as u32) as i32);
    let mut origin: [i32; 3] =
        std::array::from_fn(|axis| lo[axis] + floor_half(hi[axis] - lo[axis] - size[axis]));
    match place {
        Place::Center => {}
        Place::Above => origin[1] = lo[1] - size[1],
        Place::Below => origin[1] = hi[1],
        Place::Right => origin[0] = hi[0],
        Place::Left => origin[0] = lo[0] - size[0],
        Place::Front => origin[2] = hi[2],
        Place::Back => origin[2] = lo[2] - size[2],
    }
    let mut placed = Placement {
        block,
        origin,
        fits: true,
    };
    for (axis, &side) in model.iter().enumerate() {
        if placed.block[axis] > side {
            placed.block[axis] = side;
            placed.fits = false;
        }
        let free = (side - placed.block[axis]) as i32;
        let clamped = placed.origin[axis].clamp(0, free);
        if clamped != placed.origin[axis] {
            placed.origin[axis] = clamped;
            placed.fits = false;
        }
    }
    placed
}

/// One object as the studio lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectInfo {
    /// Empty for the root.
    pub key: String,
    /// `Object 1` for the root, else the group's display name.
    pub name: String,
    pub group: Option<LayerId>,
    /// The root's has only its rank set.
    pub meta: ObjectMeta,
    pub visible: bool,
    pub band_y: i32,
    /// The object's box from its faces.
    pub size: [u32; 3],
    /// Volume of what is drawn on frame 0, or of the whole box when nothing is.
    pub volume: u64,
    /// Place in the draw order: a higher priority is in front.
    pub priority: usize,
}

/// Whether `a` is behind `b`: automatic ranks are behind manual ones, then a lower manual rank,
/// then a larger drawn volume, then an earlier creation order.
fn behind(a: &ObjectInfo, b: &ObjectInfo) -> bool {
    let (manual_a, manual_b) = (a.meta.rank >= 0, b.meta.rank >= 0);
    if manual_a != manual_b {
        return manual_b;
    }
    if manual_a && a.meta.rank != b.meta.rank {
        return a.meta.rank < b.meta.rank;
    }
    if a.volume != b.volume {
        return a.volume > b.volume;
    }
    a.meta.order < b.meta.order
}

/// The root, then the objects in creation order, each with its priority.
pub fn resolve_objects(sprite: &Sprite) -> Vec<ObjectInfo> {
    let props = root_props(sprite);
    let mut objects = vec![ObjectInfo {
        key: ROOT_KEY.to_owned(),
        name: ROOT_NAME.to_owned(),
        group: None,
        meta: ObjectMeta {
            rank: props.rank,
            ..ObjectMeta::default()
        },
        visible: !props.hidden,
        band_y: 0,
        size: [0; 3],
        volume: 0,
        priority: 0,
    }];
    for (id, meta) in object_groups(sprite) {
        let layer = sprite.layer(id).expect("listed group");
        objects.push(ObjectInfo {
            key: meta.key.clone(),
            name: display_name(layer).to_owned(),
            group: Some(id),
            band_y: band_y(sprite, &meta.key),
            visible: layer.visible(),
            meta,
            size: [0; 3],
            volume: 0,
            priority: 0,
        });
    }
    for object in &mut objects {
        object.size = object_box(&object_sizes(sprite, &object.key));
        object.volume = painted_box(sprite, &object.key, 0).map_or_else(
            || object.size.iter().map(|&side| u64::from(side)).product(),
            |found| found.volume(),
        );
    }
    // A stable insertion sort that only asks whether one object is behind another.
    let mut order: Vec<usize> = (0..objects.len()).collect();
    for next in 1..order.len() {
        let mut at = next;
        while at > 0 && behind(&objects[order[at]], &objects[order[at - 1]]) {
            order.swap(at, at - 1);
            at -= 1;
        }
    }
    for (priority, index) in order.into_iter().enumerate() {
        objects[index].priority = priority;
    }
    objects
}

/// The key of the object named by `text`: `""`, `Object 1` and `root` are the root; otherwise
/// the first object in creation order whose key, group name or display name is `text`.
pub fn resolve_object_key(sprite: &Sprite, text: &str) -> Option<String> {
    if matches!(text, "" | ROOT_NAME | "root") {
        return Some(ROOT_KEY.to_owned());
    }
    object_groups(sprite).into_iter().find_map(|(id, meta)| {
        let layer = sprite.layer(id)?;
        (meta.key == text || layer.name() == text || display_name(layer) == text)
            .then_some(meta.key)
    })
}

/// The display name of the object `key`, if it exists.
pub fn object_name(sprite: &Sprite, key: &str) -> Option<String> {
    if key == ROOT_KEY {
        return Some(ROOT_NAME.to_owned());
    }
    let group = find_object_group(sprite, key)?;
    Some(display_name(sprite.layer(group)?).to_owned())
}

/// The object to fall back on when `key` goes: walking back from `key` in `listed` (the keys as
/// last shown, root first), the first that is the root or still exists. A key not in the list
/// walks back from the end.
pub fn previous_object_key(sprite: &Sprite, listed: &[String], key: &str) -> String {
    let end = listed
        .iter()
        .position(|listed| listed == key)
        .unwrap_or(listed.len());
    listed[..end]
        .iter()
        .rev()
        .find(|listed| listed.as_str() == ROOT_KEY || find_object_group(sprite, listed).is_some())
        .cloned()
        .unwrap_or_default()
}

/// The focus to use now: `focus` while it exists, else [`previous_object_key`].
pub fn focus_after(sprite: &Sprite, listed: &[String], focus: &str) -> String {
    if focus == ROOT_KEY || find_object_group(sprite, focus).is_some() {
        focus.to_owned()
    } else {
        previous_object_key(sprite, listed, focus)
    }
}

/// The two lines asking to delete `name`, landing on `previous` afterwards.
pub fn delete_prompt(name: &str, previous: &str) -> [String; 2] {
    [
        format!("Delete \"{name}\" and everything drawn in it (all frames)?"),
        format!("You will be on \"{previous}\" afterwards. Undo (Ctrl+Z) brings it back."),
    ]
}

/// The tip shown after deleting `name`.
pub fn deleted_tip(name: &str, previous: &str) -> String {
    format!("Deleted \"{name}\"; now on \"{previous}\" (undo to restore)")
}

/// Removes the slices of objects whose group is gone and closes the gaps their bands left.
pub(crate) fn reconcile(sprite: &mut Sprite) -> Result<()> {
    let keys: Vec<String> = object_groups(sprite)
        .into_iter()
        .map(|(_, meta)| meta.key)
        .collect();
    for index in (0..sprite.slices().len()).rev() {
        let orphan = sprite.slices()[index]
            .name()
            .rsplit_once(':')
            .is_some_and(|(key, face)| {
                Face::ALL.iter().any(|f| f.slice_name() == face)
                    && !keys.iter().any(|listed| listed == key)
            });
        if orphan {
            sprite.remove_slice(index)?;
        }
    }
    let sizes = FaceSizes::from_sprite(sprite);
    let sheet_h = sizes.layout().sheet_size().h as i32;
    let gap = keys
        .iter()
        .enumerate()
        .any(|(index, key)| band_y(sprite, key) != (index as i32 + 1) * sheet_h);
    let canvas = (u32::from(sprite.width), u32::from(sprite.height));
    if gap || canvas != atlas_size(sprite) {
        rebuild_sheets(sprite, &sizes)?;
    }
    Ok(())
}

/// One face of an object on `frame`: Base with Texture drawn over it. `None` without a Base or
/// Texture cel.
pub fn face_image(sprite: &Sprite, key: &str, frame: u16, face: Face) -> Option<Image> {
    let layers = object_layers(sprite, key);
    let rect = object_rects(sprite, key)[face.index()];
    let mut out = Image::blank(rect.w, rect.h, Depth::Rgba, 0).ok()?;
    let mut any = false;
    for layer in [layers.base, layers.texture].into_iter().flatten() {
        let Some(cel) = sprite.cel(frame, layer) else {
            continue;
        };
        let CelData::Pixels(image) = &cel.data else {
            continue;
        };
        if image.depth() != Depth::Rgba {
            continue;
        }
        any = true;
        for v in 0..rect.h {
            for u in 0..rect.w {
                let x = rect.x + i32::from(u) - i32::from(cel.x);
                let y = rect.y + i32::from(v) - i32::from(cel.y);
                let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                    continue;
                };
                let Some(src) = image.pixel(x, y) else {
                    continue;
                };
                let dst = out.pixel(u, v).expect("inside").to_vec();
                out.set_pixel(u, v, &over(&dst, src));
            }
        }
    }
    any.then_some(out)
}

/// `src` drawn over `dst`, both straight RGBA.
fn over(dst: &[u8], src: &[u8]) -> [u8; 4] {
    let (sa, da) = (u32::from(src[3]), u32::from(dst[3]));
    let a = sa + da * (255 - sa) / 255;
    if a == 0 {
        return [0; 4];
    }
    let mix = |s: u8, d: u8| {
        ((u32::from(s) * sa * 255 + u32::from(d) * da * (255 - sa) + a * 255 / 2) / (a * 255)) as u8
    };
    [
        mix(src[0], dst[0]),
        mix(src[1], dst[1]),
        mix(src[2], dst[2]),
        a as u8,
    ]
}

/// Whether any face of the object has a pixel drawn above [`DRAWN_ALPHA`] on `frame`.
pub fn is_drawn(sprite: &Sprite, key: &str, frame: u16) -> bool {
    Face::ALL.into_iter().any(|face| {
        face_image(sprite, key, frame, face).is_some_and(|image| {
            (0..image.height()).any(|v| {
                (0..image.width()).any(|u| image.pixel(u, v).is_some_and(|p| p[3] > DRAWN_ALPHA))
            })
        })
    })
}

/// The objects drawn in the 3D composite on `frame`, in [`resolve_objects`] order: the shown ones
/// with something drawn. Without object groups the root is always drawn.
pub fn composited_objects(sprite: &Sprite, frame: u16) -> Vec<ObjectInfo> {
    let objects = resolve_objects(sprite);
    if objects.len() == 1 {
        return objects;
    }
    objects
        .into_iter()
        .filter(|object| object.visible && is_drawn(sprite, &object.key, frame))
        .collect()
}

/// The faded view of other objects under one face of the focused object. `others` are the same
/// face of the other composited objects, highest priority first. Where the focused face is not
/// drawn, the first other face drawn at the same pixel shows with alpha [`GHOST_ALPHA`].
pub fn ghost_overlay(focused: &Image, others: &[Image]) -> Image {
    let (w, h) = (focused.width(), focused.height());
    let mut overlay = Image::blank(w, h, Depth::Rgba, 0).expect("face size");
    for v in 0..h {
        for u in 0..w {
            if focused.pixel(u, v).is_some_and(|p| p[3] > DRAWN_ALPHA) {
                continue;
            }
            let sample = others
                .iter()
                .filter_map(|other| other.pixel(u, v))
                .find(|p| p[3] > DRAWN_ALPHA);
            if let Some(p) = sample {
                overlay.set_pixel(u, v, &[p[0], p[1], p[2], GHOST_ALPHA]);
            }
        }
    }
    overlay
}
