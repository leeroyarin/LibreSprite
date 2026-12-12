// SPDX-License-Identifier: GPL-2.0-only

use super::cache::refusal;
use super::{SourceCache, SourceFiles, disk_stamp, normalize, resolve_source_path};
use crate::{Document, Edit, Region, Session};
use pixelee_codecs::{Error, Result};
use pixelee_core::smart_object::SourceStamp;
use pixelee_core::{Layer, LayerId, SmartObject, Sprite};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where a host document finds its Smart Object sources.
pub struct Sources<'a> {
    pub cache: &'a mut SourceCache,
    pub files: &'a dyn SourceFiles,
    /// The folder of the host document's file, if it has been saved.
    pub host_folder: Option<&'a Path>,
}

/// An open host document, for choosing what a refresh covers.
#[derive(Clone, Copy)]
pub struct HostRef<'a> {
    pub sprite: &'a Sprite,
    pub folder: Option<&'a Path>,
}

/// The options of Refresh Smart Object.
#[derive(Clone, Copy, Debug, Default)]
pub struct RefreshRequest<'a> {
    /// Reload even when the file has not changed.
    pub force: bool,
    /// Cover every Smart Object in every open document.
    pub all: bool,
    /// Only layers linked to this file.
    pub filename: Option<&'a Path>,
}

/// The outcome of a refresh.
#[derive(Debug)]
pub struct Refreshed {
    /// The undo step, if anything changed.
    pub edit: Option<Edit>,
    /// The layers left unchanged, with the reason.
    pub failures: Vec<(LayerId, Error)>,
}

/// Whether any open document has a Smart Object to refresh.
pub fn refresh_available(hosts: &[HostRef]) -> bool {
    hosts
        .iter()
        .any(|host| host.sprite.layers().iter().any(Layer::is_smart_object))
}

/// The Smart Object layers a refresh covers, by host index. Without `all`,
/// that is the active layer if it is a Smart Object, otherwise every Smart
/// Object of the active document; with no active document, every document.
/// A filename matches when it names the same file as a layer's resolved
/// source path.
pub fn refresh_targets(
    hosts: &[HostRef],
    active: Option<(usize, Option<LayerId>)>,
    request: &RefreshRequest,
    files: &dyn SourceFiles,
) -> Vec<(usize, Vec<LayerId>)> {
    let documents: Vec<usize> = match active {
        Some((document, _)) if !request.all => vec![document],
        _ => (0..hosts.len()).collect(),
    };
    let mut targets = Vec::new();
    for index in documents {
        let Some(host) = hosts.get(index) else {
            continue;
        };
        let active_layer = match active {
            Some((document, Some(layer))) if document == index && !request.all => host
                .sprite
                .layer(layer)
                .filter(|layer| layer.is_smart_object())
                .map(Layer::id),
            _ => None,
        };
        let mut layers: Vec<LayerId> = match active_layer {
            Some(layer) => vec![layer],
            None => host
                .sprite
                .layers()
                .iter()
                .filter(|layer| layer.is_smart_object())
                .map(Layer::id)
                .collect(),
        };
        if let Some(filename) = request.filename {
            let wanted = match host.folder {
                Some(folder) if filename.is_relative() => normalize(&folder.join(filename)),
                _ => normalize(filename),
            };
            layers.retain(|&layer| {
                smart_object(host.sprite, layer)
                    .is_ok_and(|object| resolve_source_path(object, host.folder, files) == wanted)
            });
        }
        if !layers.is_empty() {
            targets.push((index, layers));
        }
    }
    targets
}

fn smart_object(sprite: &Sprite, layer: LayerId) -> Result<&SmartObject> {
    sprite
        .layer(layer)
        .and_then(Layer::smart_object_data)
        .ok_or(Error::Invalid("Layer is not a smart object"))
}

impl Session {
    /// Reloads the linked files of `layers` that changed on disk, or all of
    /// them with `force`, and renders their cels again as one undo step.
    /// Cleared cels stay cleared. A layer that cannot refresh is returned
    /// with the reason and left unchanged.
    pub fn refresh_smart_objects(
        &mut self,
        layers: &[LayerId],
        sources: Sources,
        force: bool,
    ) -> Result<Refreshed> {
        let mut read: HashMap<PathBuf, (Arc<Sprite>, SourceStamp)> = HashMap::new();
        let mut loaded = Vec::new();
        let mut failures = Vec::new();
        for &layer in layers {
            let found = smart_object(self.sprite(), layer).and_then(|object| {
                let path = resolve_source_path(object, sources.host_folder, sources.files);
                let disk = disk_stamp(&path, sources.files).map_err(refusal)?;
                if !force && !object.source_stamp().is_outdated_by(disk) {
                    return Err(Error::Invalid("No changes detected on disk"));
                }
                if let Some(source) = read.get(&path) {
                    return Ok(source.clone());
                }
                let source = sources.cache.reload(&path, sources.files)?;
                sources.cache.alias(Path::new(object.filepath()), &path);
                read.insert(path, source.clone());
                Ok(source)
            });
            match found {
                Ok(source) => loaded.push((layer, source)),
                Err(error) => failures.push((layer, error)),
            }
        }
        if loaded.is_empty() {
            return Ok(Refreshed {
                edit: None,
                failures,
            });
        }
        let edit = self.apply(|sprite| {
            let mut changed = false;
            for (layer, (source, stamp)) in &loaded {
                changed |= sprite.sync_smart_object_timeline(*layer, source)?;
                sprite.edit_layer(*layer, |layer| {
                    if let Some(object) = layer.smart_object_data_mut()
                        && object.source_stamp() != *stamp
                    {
                        object.set_source_stamp(*stamp);
                        changed = true;
                    }
                })?;
            }
            Ok(changed.then_some(Region::Document))
        })?;
        Ok(Refreshed { edit, failures })
    }

    /// Edits a Smart Object's properties as one undo step and renders the
    /// frames the edit changes from its source, loading it if needed.
    /// Without a loadable source only moves are possible: they shift the
    /// baked cels, and any other edit is refused.
    pub fn edit_smart_object(
        &mut self,
        layer: LayerId,
        sources: Sources,
        update: impl FnOnce(&mut SmartObject) -> pixelee_core::Result<()>,
    ) -> Result<Option<Edit>> {
        let object = smart_object(self.sprite(), layer)?;
        let path = resolve_source_path(object, sources.host_folder, sources.files);
        let source = sources.cache.source(&path, sources.files).ok();
        self.apply(|sprite| {
            let changed = match &source {
                Some((source, _)) => sprite.update_smart_object_timeline(layer, source, update)?,
                None => sprite.translate_smart_object_timeline(layer, update)?,
            };
            Ok(changed.then_some(Region::Document))
        })
    }
}

impl Document {
    /// See [`Session::refresh_smart_objects`].
    pub fn refresh_smart_objects(
        &mut self,
        layers: &[LayerId],
        sources: Sources,
        force: bool,
    ) -> Result<Refreshed> {
        self.finish();
        self.session_mut()
            .refresh_smart_objects(layers, sources, force)
    }

    /// See [`Session::edit_smart_object`].
    pub fn edit_smart_object(
        &mut self,
        layer: LayerId,
        sources: Sources,
        update: impl FnOnce(&mut SmartObject) -> pixelee_core::Result<()>,
    ) -> Result<Option<Edit>> {
        self.finish();
        self.session_mut().edit_smart_object(layer, sources, update)
    }
}
