// SPDX-License-Identifier: GPL-2.0-only

//! The Model Studio project a sprite carries: the embedded GLB asset and the scene, in the
//! sprite's `aseprite2.easymetric.model` property map, plus configs and the studio re-sync.

mod base64;
mod json;
mod scene;

use std::sync::Arc;

use pixelee_core::{PropertyMap, PropertyValue, Sprite};

use crate::glb::issue::{self, ModelIssue, Result};
use crate::glb::{MAX_FILE_BYTES, Model, Settings};
use json::invalid;

pub use scene::{
    READ_FAILED, apply_config, config_dir, config_file_name, config_save_path, decode_settings,
    encode_config, encode_settings, paste_config, read_config,
};

/// The sprite property map that holds the project.
pub const GROUP: &str = "aseprite2.easymetric.model";
pub const ASSET: &str = "asset";
pub const SCENE: &str = "scene";
pub const VERSION: i32 = 1;
/// GLB bytes per stored chunk; the encoded chunk must fit a 16-bit length.
pub const BLOCK_SIZE: usize = 36 * 1024;
/// Longest scene or config text.
pub const SCENE_LIMIT: usize = 60_000;
/// Largest config file Load Config reads.
pub const CONFIG_FILE_LIMIT: usize = 64 * 1024;

fn group(sprite: &Sprite) -> Option<&PropertyMap> {
    let id = sprite.external_files().extension_id(GROUP)?;
    sprite.user_data.extension_properties(id)
}

pub fn has_embedded_model(sprite: &Sprite) -> bool {
    group(sprite).is_some_and(|group| group.contains_key(ASSET))
}

/// The stored asset map, if the sprite has one.
pub fn embedded_model(sprite: &Sprite) -> Result<Option<&PropertyMap>> {
    match group(sprite).and_then(|group| group.get(ASSET)) {
        None => Ok(None),
        Some(PropertyValue::Map(asset)) => Ok(Some(asset)),
        Some(_) => Err(invalid()),
    }
}

/// The stored scene text, or "" when there is none.
pub fn saved_scene(sprite: &Sprite) -> &str {
    match group(sprite).and_then(|group| group.get(SCENE)) {
        Some(PropertyValue::String(scene)) => scene,
        _ => "",
    }
}

/// An integer of any stored width, from 0 to the i32 maximum.
fn integer_property(asset: &PropertyMap, key: &str) -> Result<usize> {
    let value = match asset.get(key) {
        Some(PropertyValue::I8(v)) => i64::from(*v),
        Some(PropertyValue::U8(v)) => i64::from(*v),
        Some(PropertyValue::I16(v)) => i64::from(*v),
        Some(PropertyValue::U16(v)) => i64::from(*v),
        Some(PropertyValue::I32(v)) => i64::from(*v),
        Some(PropertyValue::U32(v)) => i64::from(*v),
        Some(PropertyValue::I64(v)) => *v,
        Some(PropertyValue::U64(v)) => i64::try_from(*v).unwrap_or(-1),
        _ => -1,
    };
    if (0..=i64::from(i32::MAX)).contains(&value) {
        Ok(value as usize)
    } else {
        Err(invalid())
    }
}

pub fn asset_id(asset: &PropertyMap) -> Result<[u8; 16]> {
    match asset.get("id") {
        Some(PropertyValue::Uuid(id)) => Ok(*id),
        _ => Err(invalid()),
    }
}

pub fn asset_name(asset: &PropertyMap) -> Result<&str> {
    match asset.get("name") {
        Some(PropertyValue::String(name)) => Ok(name),
        _ => Err(invalid()),
    }
}

/// The GLB bytes of a stored asset, after checking its version, size and every chunk.
pub fn decode_asset(asset: &PropertyMap) -> Result<Vec<u8>> {
    if integer_property(asset, "version")? != VERSION as usize {
        return Err(ModelIssue::new(issue::ASSET_VERSION));
    }
    let size = integer_property(asset, "size")?;
    let Some(PropertyValue::Vector(chunks)) = asset.get("glb") else {
        return Err(invalid());
    };
    if !(20..=MAX_FILE_BYTES).contains(&size) || chunks.len() != size.div_ceil(BLOCK_SIZE) {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(size);
    for chunk in chunks {
        let expected = BLOCK_SIZE.min(size - out.len());
        let PropertyValue::String(encoded) = chunk else {
            return Err(invalid());
        };
        match base64::decode(encoded) {
            Some(bytes) if bytes.len() == expected => out.extend_from_slice(&bytes),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

/// The asset map for GLB `bytes` named `name`, with the import's `id`.
pub fn encode_asset(name: &str, bytes: &[u8], id: [u8; 16]) -> PropertyMap {
    let chunks = bytes
        .chunks(BLOCK_SIZE)
        .map(|chunk| PropertyValue::String(base64::encode(chunk)))
        .collect();
    PropertyMap::from([
        ("version".into(), PropertyValue::I32(VERSION)),
        ("id".into(), PropertyValue::Uuid(id)),
        ("name".into(), PropertyValue::String(name.into())),
        ("size".into(), PropertyValue::I32(bytes.len() as i32)),
        ("glb".into(), PropertyValue::Vector(chunks)),
    ])
}

fn set(sprite: &mut Sprite, key: &str, value: PropertyValue) -> pixelee_core::Result<()> {
    let id = sprite.external_files_mut().ensure_extension(GROUP)?;
    sprite.user_data.set_extension_property(id, key, value)
}

pub fn set_asset(sprite: &mut Sprite, asset: PropertyMap) -> pixelee_core::Result<()> {
    set(sprite, ASSET, PropertyValue::Map(asset))
}

pub fn set_scene(sprite: &mut Sprite, scene: String) -> pixelee_core::Result<()> {
    set(sprite, SCENE, PropertyValue::String(scene))
}

/// Copies the whole project to `output`, as a baked sprite gets it.
pub fn copy_project(source: &Sprite, output: &mut Sprite) -> pixelee_core::Result<()> {
    let Some(map) = group(source) else {
        return Ok(());
    };
    let id = output.external_files_mut().ensure_extension(GROUP)?;
    output.user_data.set_property_map(id, map.clone())
}

/// What a sync changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synced {
    Unchanged,
    Settings,
    /// The model was loaded again, or removed.
    Model,
}

/// The project as a Model Studio shows it, kept in step with the sprite's history.
#[derive(Clone, Default)]
pub struct ProjectState {
    seen: Option<u64>,
    asset_id: Option<[u8; 16]>,
    serialized: String,
    model: Option<Arc<Model>>,
    name: String,
    pub settings: Settings,
}

impl ProjectState {
    pub fn model(&self) -> Option<&Arc<Model>> {
        self.model.as_ref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn asset_id(&self) -> Option<[u8; 16]> {
        self.asset_id
    }

    /// The scene text last read or stored.
    pub fn serialized(&self) -> &str {
        &self.serialized
    }

    /// Reads the project again when the sprite's `revision` is new, or always with `force`.
    /// The model is reloaded only when the asset id changes. On an error the studio is reset to
    /// no model and default settings, and the error is returned.
    pub fn sync(&mut self, sprite: &Sprite, revision: u64, force: bool) -> Result<Synced> {
        if !force && self.seen == Some(revision) {
            return Ok(Synced::Unchanged);
        }
        self.seen = Some(revision);
        self.read(sprite, force).inspect_err(|_| {
            self.model = None;
            self.asset_id = None;
            self.name.clear();
            self.settings = Settings::default();
        })
    }

    fn read(&mut self, sprite: &Sprite, force: bool) -> Result<Synced> {
        let asset = embedded_model(sprite)?;
        let id = asset.map(asset_id).transpose()?;
        let serialized = saved_scene(sprite);
        if !force && id == self.asset_id && serialized == self.serialized {
            return Ok(Synced::Unchanged);
        }
        let mut change = Synced::Settings;
        if id != self.asset_id {
            self.model = match asset {
                Some(asset) => Some(Arc::new(Model::load(&decode_asset(asset)?)?)),
                None => None,
            };
            self.name = asset.map(asset_name).transpose()?.unwrap_or("").into();
            self.asset_id = id;
            change = Synced::Model;
        }
        self.settings = match asset {
            Some(_) => decode_settings(serialized)?,
            None => Settings::default(),
        };
        if let Some(model) = &self.model {
            model.validate(&self.settings)?;
        }
        self.serialized = serialized.into();
        Ok(change)
    }

    /// The scene to store for the current settings, or `None` when there is no model or the
    /// scene is unchanged. Store it, then call [`ProjectState::stored`].
    pub fn commit(&self) -> Result<Option<String>> {
        let Some(model) = &self.model else {
            return Ok(None);
        };
        model.validate(&self.settings)?;
        let scene = encode_settings(&self.settings)?;
        Ok((scene != self.serialized).then_some(scene))
    }

    /// Takes `next` when the model accepts it and returns the scene to store. On an error the
    /// settings stay as they were.
    pub fn apply(&mut self, next: Settings) -> Result<Option<String>> {
        if self.model.is_none() {
            return Ok(None);
        }
        let previous = std::mem::replace(&mut self.settings, next);
        self.commit().inspect_err(|_| self.settings = previous)
    }

    /// Records that `scene` was stored, so the next sync finds it unchanged.
    pub fn stored(&mut self, scene: String) {
        self.serialized = scene;
    }

    /// Takes a model that was just imported or swapped in, with the asset and scene that were
    /// stored for it.
    pub fn adopt(&mut self, import: Import) {
        self.model = Some(import.model);
        self.asset_id = asset_id(&import.asset).ok();
        self.name = import.name;
        self.settings = import.settings;
        self.stored(import.scene);
    }
}

/// A GLB prepared for import: the loaded model, fitted settings, and the asset and scene to
/// store in one step.
pub struct Import {
    pub model: Arc<Model>,
    pub name: String,
    pub settings: Settings,
    pub asset: PropertyMap,
    pub scene: String,
}

impl Import {
    /// Loads `bytes`, fits the rest pose into default settings and encodes the project. `id`
    /// must be new for every import.
    pub fn new(name: &str, bytes: &[u8], id: [u8; 16]) -> Result<Self> {
        Self::new_cancellable(name, bytes, id, &|| false)
    }

    pub fn new_cancellable(
        name: &str,
        bytes: &[u8],
        id: [u8; 16],
        canceled: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let model = Model::load_cancellable(bytes, canceled)?;
        let mut settings = Settings::default();
        model.fit_cancellable(&mut settings, false, canceled)?;
        let scene = encode_settings(&settings)?;
        Ok(Self {
            asset: encode_asset(name, model.bytes(), id),
            model: Arc::new(model),
            name: name.into(),
            settings,
            scene,
        })
    }
}
