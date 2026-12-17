// SPDX-License-Identifier: GPL-2.0-only

//! Finding the Six Surface sheets and the legacy per-face layers.

use pixelee_core::user_data::PropertyValue;
use pixelee_core::{Layer, LayerId, Sprite};
use pixelee_model3d::Face;

use super::meta::ObjectMeta;

pub const BASE: &str = "Surface_Base";
pub const TEXTURE: &str = "Surface_Texture";
pub const DEPTH: &str = "Surface_DEPTH";

/// User property that marks a group as an Easymetric object.
pub const OBJECT_PROPERTY: &str = "easymetric";
/// Sprite user property holding the root object's settings.
pub const ROOT_PROPERTY: &str = "easymetric_root";
/// Name prefix of object groups.
pub const OBJECT_PREFIX: &str = "Object: ";
/// Key of the root object, "Object 1", which has no group.
pub const ROOT_KEY: &str = "";

/// The shared sheets of the root model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SharedLayers {
    pub base: Option<LayerId>,
    pub texture: Option<LayerId>,
    pub depth: Option<LayerId>,
}

/// A layer that can hold a sheet: not a group and not a tilemap.
fn is_image(layer: &Layer) -> bool {
    !layer.is_group() && !layer.is_tilemap()
}

/// The object text of a group, whatever it holds.
fn object_text(layer: &Layer) -> Option<&str> {
    if !layer.is_group() {
        return None;
    }
    match layer
        .user_data()
        .user_properties()
        .and_then(|map| map.get(OBJECT_PROPERTY))
    {
        Some(PropertyValue::String(text)) => Some(text),
        _ => None,
    }
}

/// A group with the object property, even one without a key.
fn is_object_group(layer: &Layer) -> bool {
    object_text(layer).is_some()
}

/// The settings of a top-level object group with a non-empty key.
pub fn object_meta(layer: &Layer) -> Option<ObjectMeta> {
    if layer.level() != 0 {
        return None;
    }
    Some(ObjectMeta::parse(object_text(layer)?)).filter(ObjectMeta::is_valid)
}

/// The object groups in creation order: by `order`, then bottom to top.
pub fn object_groups(sprite: &Sprite) -> Vec<(LayerId, ObjectMeta)> {
    let mut groups: Vec<_> = sprite
        .layers()
        .iter()
        .filter_map(|layer| Some((layer.id(), object_meta(layer)?)))
        .collect();
    groups.sort_by_key(|(_, meta)| meta.order);
    groups
}

/// The first object group in creation order with `key`. The root key finds none, since an
/// object's key is never empty.
pub fn find_object_group(sprite: &Sprite, key: &str) -> Option<LayerId> {
    object_groups(sprite)
        .into_iter()
        .find(|(_, meta)| meta.key == key)
        .map(|(id, _)| id)
}

/// A group's name without the `Object: ` prefix, or its whole name without one.
pub fn display_name(group: &Layer) -> &str {
    group
        .name()
        .strip_prefix(OBJECT_PREFIX)
        .unwrap_or(group.name())
}

/// Name of an object's face slice, such as `Head:TOP`; the root's are the bare face names.
pub fn object_slice_name(key: &str, face: Face) -> String {
    if key == ROOT_KEY {
        face.slice_name().to_owned()
    } else {
        format!("{key}:{}", face.slice_name())
    }
}

/// Index of the first slice of `face` in the object `key`.
pub(crate) fn face_slice(sprite: &Sprite, key: &str, face: Face) -> Option<usize> {
    if key == ROOT_KEY {
        return sprite
            .slices()
            .iter()
            .position(|slice| Face::from_name(slice.name()) == Some(face));
    }
    let name = object_slice_name(key, face);
    sprite
        .slices()
        .iter()
        .position(|slice| slice.name() == name)
}

/// The sheets of the object `key`: the root's by [`shared_layers`], or the image layers named
/// `Surface_Base`, `Surface_Texture` and `Surface_DEPTH` directly in the object's group.
pub fn object_layers(sprite: &Sprite, key: &str) -> SharedLayers {
    if key == ROOT_KEY {
        return shared_layers(sprite);
    }
    let mut found = SharedLayers::default();
    let Some(group) = find_object_group(sprite, key) else {
        return found;
    };
    let layers = sprite.layers();
    let Some(index) = layers.iter().position(|layer| layer.id() == group) else {
        return found;
    };
    for child in layers[index + 1..]
        .iter()
        .take_while(|layer| layer.level() > 0)
        .filter(|layer| layer.level() == 1 && is_image(layer))
    {
        let slot = match child.name() {
            BASE => &mut found.base,
            TEXTURE => &mut found.texture,
            DEPTH => &mut found.depth,
            _ => continue,
        };
        slot.get_or_insert(child.id());
    }
    found
}

/// Whether any ancestor of the layer at `index` is an object group.
fn inside_object_group(layers: &[Layer], index: usize) -> bool {
    let mut level = layers[index].level();
    for layer in layers[..index].iter().rev() {
        if level == 0 {
            break;
        }
        if layer.level() < level {
            if is_object_group(layer) {
                return true;
            }
            level = layer.level();
        }
    }
    false
}

/// Root-model image layers, bottom to top.
fn root_images(sprite: &Sprite) -> impl Iterator<Item = &Layer> {
    let layers = sprite.layers();
    layers
        .iter()
        .enumerate()
        .filter(move |&(index, layer)| is_image(layer) && !inside_object_group(layers, index))
        .map(|(_, layer)| layer)
}

/// The lowest root-model image layer named exactly `name`.
pub(crate) fn find_layer(sprite: &Sprite, name: &str) -> Option<LayerId> {
    root_images(sprite)
        .find(|layer| layer.name() == name)
        .map(Layer::id)
}

/// Whether `name` is a legacy per-face layer name, such as `Surface_FRONT_Base`.
fn is_legacy_face_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Surface_") else {
        return false;
    };
    let face = rest
        .strip_suffix("_Base")
        .or_else(|| rest.strip_suffix("_Texture"))
        .unwrap_or(rest);
    Face::ALL.iter().any(|f| f.slice_name() == face) || face == "BOTTOM" || face == "Bottom"
}

/// Finds the sheets by name. Without Base and Texture, Base falls back to a layer named `Base`
/// or `base`, then to the only image layer unless that is a legacy per-face layer.
pub fn shared_layers(sprite: &Sprite) -> SharedLayers {
    let mut shared = SharedLayers {
        base: find_layer(sprite, BASE),
        texture: find_layer(sprite, TEXTURE),
        depth: find_layer(sprite, DEPTH),
    };
    if shared.base.is_none() && shared.texture.is_none() {
        shared.base = find_layer(sprite, "Base").or_else(|| find_layer(sprite, "base"));
        if shared.base.is_none() {
            let mut images = root_images(sprite);
            if let (Some(only), None) = (images.next(), images.next())
                && !is_legacy_face_name(only.name())
            {
                shared.base = Some(only.id());
            }
        }
    }
    shared
}

/// Spellings of a face in legacy layer names: the slice name, plus `BOTTOM` and `Bottom` for Down.
fn spellings(face: Face) -> &'static [&'static str] {
    match face {
        Face::Top => &["TOP"],
        Face::Down => &["DOWN", "BOTTOM", "Bottom"],
        Face::Front => &["FRONT"],
        Face::Back => &["BACK"],
        Face::Right => &["RIGHT"],
        Face::Left => &["LEFT"],
    }
}

/// A face's legacy layers: its Base and Texture images and the legacy groups holding them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LegacyFace {
    pub base: Option<LayerId>,
    pub texture: Option<LayerId>,
    pub groups: Vec<LayerId>,
}

pub(crate) fn legacy_face(sprite: &Sprite, face: Face) -> LegacyFace {
    let canonical = face.slice_name();
    let mut group_names = Vec::new();
    for spelling in spellings(face) {
        group_names.push(format!("Surface_{spelling}"));
        group_names.push(format!("Surface_{spelling}_Group"));
    }
    // An unpacked Smart Object Texture.
    group_names.push(format!("Surface_{canonical}_Texture"));
    let texture_child = format!("Surface_{canonical}_Texture");

    let mut found = LegacyFace::default();
    let layers = sprite.layers();
    for (index, group) in layers.iter().enumerate() {
        if !group.is_group()
            || inside_object_group(layers, index)
            || !group_names.iter().any(|name| name == group.name())
        {
            continue;
        }
        found.groups.push(group.id());
        let child_level = group.level() + 1;
        for child in layers[index + 1..]
            .iter()
            .take_while(|layer| layer.level() > group.level())
            .filter(|layer| layer.level() == child_level && is_image(layer))
        {
            let texture = child.is_smart_object()
                || matches!(child.name(), "Texture" | "texture")
                || child.name() == texture_child;
            let slot = if texture {
                &mut found.texture
            } else {
                &mut found.base
            };
            slot.get_or_insert(child.id());
        }
    }
    let flat = |suffix: &str| {
        spellings(face)
            .iter()
            .find_map(|spelling| find_layer(sprite, &format!("Surface_{spelling}{suffix}")))
    };
    if found.base.is_none() {
        found.base = flat("_Base");
    }
    if found.texture.is_none() {
        found.texture = flat("_Texture");
    }
    if found.base.is_none() {
        found.base = flat("");
    }
    found
}
