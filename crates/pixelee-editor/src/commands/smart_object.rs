// SPDX-License-Identifier: GPL-2.0-only

//! Place Linked (Smart Object) and Convert To: Smart Object, Separate Smart
//! Objects and Group. Frontends show the file dialogs and pass the chosen
//! paths; these commands supply the defaults.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pixelee_codecs::{Error, Project, Result};
use pixelee_core::smart_object::{SourceStamp, protected_layer as protected};
use pixelee_core::{Layer, LayerFlag, LayerId, SmartObject, Sprite};

use crate::smart_object::{Sources, normalize, resolve_source_path};
use crate::{Document, Edit, Region, Session};

/// The extensions the Place dialog lists.
pub const SOURCE_EXTENSIONS: [&str; 2] = ["ase", "aseprite"];

/// The extension a converted source gets when its name has none.
pub const SOURCE_EXTENSION: &str = "aseprite";

/// Where Place, Convert and Separate open their dialogs: the host's folder.
pub fn dialog_folder(host_path: Option<&Path>) -> Option<PathBuf> {
    host_path?
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// The options of Place Linked (Smart Object).
#[derive(Clone, Debug, Default)]
pub struct Place<'a> {
    /// The file as given; tried as a full path first, then as written.
    pub filename: &'a str,
    /// The layer name; the file title by default.
    pub name: Option<String>,
    /// The top-left corner; centred by default.
    pub position: Option<(i32, i32)>,
    /// The active layer, which the new layer goes above.
    pub above: Option<LayerId>,
    /// The host document's file, to refuse placing it into itself.
    pub host_path: Option<&'a Path>,
}

/// The result of a command that adds Smart Object layers.
#[derive(Debug)]
pub struct Placed {
    pub edit: Option<Edit>,
    /// The new layers with their source files, bottom to top. Frontends make
    /// the last one active and watch the files.
    pub layers: Vec<(LayerId, PathBuf)>,
}

/// A Convert To target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConvertTarget {
    SmartObject,
    SeparateSmartObjects,
    Group,
}

impl ConvertTarget {
    /// The target named by a `to` parameter.
    pub fn parse(to: &str) -> Option<Self> {
        match to {
            "smartobject" | "smart_object" => Some(Self::SmartObject),
            "separatesmartobjects" | "separate_smart_objects" => Some(Self::SeparateSmartObjects),
            "group" => Some(Self::Group),
            _ => None,
        }
    }

    /// Whether the command is enabled for the selected `layers`.
    pub fn available(self, sprite: &Sprite, layers: &[LayerId]) -> bool {
        let selected = selected(sprite, layers);
        match (self, selected.as_slice()) {
            (_, []) => false,
            (Self::SmartObject, [layer]) => {
                !layer.is_smart_object() && !layer.flags().contains(LayerFlag::Reference)
            }
            (Self::SmartObject, _) => true,
            (Self::SeparateSmartObjects, layers) => layers.len() > 1,
            (Self::Group, [layer]) => layer.is_smart_object(),
            (Self::Group, _) => true,
        }
    }
}

/// `name` made safe as a file name: each of `/ \ : * ? " < > |` becomes
/// `_`, and an empty name becomes `layer`.
pub fn sanitize_file_name(name: &str) -> String {
    if name.is_empty() {
        return "layer".to_owned();
    }
    name.chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// The file name the Convert to Smart Object dialog suggests: the layer's
/// name for one layer, otherwise `SmartObject`.
pub fn suggested_source_name(sprite: &Sprite, layers: &[LayerId]) -> String {
    match selected(sprite, layers).as_slice() {
        [layer] => format!("{}.{SOURCE_EXTENSION}", sanitize_file_name(layer.name())),
        _ => format!("SmartObject.{SOURCE_EXTENSION}"),
    }
}

/// The file Convert to Smart Object writes without a dialog:
/// `<temp>/<name>_<ticks>.aseprite`, where the name is the layer's for one
/// layer and `smart_object` for several.
pub fn headless_source_path(
    temp: &Path,
    sprite: &Sprite,
    layers: &[LayerId],
    ticks: u128,
) -> PathBuf {
    let name = match selected(sprite, layers).as_slice() {
        [layer] => sanitize_file_name(layer.name()),
        _ => "smart_object".to_owned(),
    };
    temp.join(format!("{name}_{ticks}.{SOURCE_EXTENSION}"))
}

/// `path` with `.aseprite` added when it has no extension.
pub fn source_file_path(path: &Path) -> PathBuf {
    if path.extension().is_some() {
        path.to_path_buf()
    } else {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{SOURCE_EXTENSION}"));
        PathBuf::from(name)
    }
}

/// The folder Separate Smart Objects writes to: the `folder` parameter, the
/// dialog's choice, the host's folder, or else `temp`.
pub fn separate_folder(
    folder: Option<&Path>,
    chosen: Option<&Path>,
    host_path: Option<&Path>,
    temp: &Path,
) -> PathBuf {
    folder
        .or(chosen)
        .map(Path::to_path_buf)
        .or_else(|| dialog_folder(host_path))
        .unwrap_or_else(|| temp.to_path_buf())
}

/// Whether Flatten is disabled: the sprite has a Smart Object, whose
/// pixels only Convert to Group may turn into plain layers.
pub fn flatten_blocked(sprite: &Sprite) -> bool {
    sprite.layers().iter().any(Layer::is_smart_object)
}

/// Whether Merge Down is disabled for `layer`: it or the layer below is a
/// Smart Object or reference layer.
pub fn merge_down_blocked(sprite: &Sprite, layer: LayerId) -> bool {
    let layers = sprite.layers();
    let Some(at) = layers.iter().position(|item| item.id() == layer) else {
        return false;
    };
    let level = layers[at].level();
    let below = layers[..at]
        .iter()
        .rev()
        .take_while(|item| item.level() >= level)
        .find(|item| item.level() == level);
    protected(&layers[at]) || below.is_some_and(protected)
}

/// Whether the background conversions are disabled for `layer`: it is a
/// Smart Object or reference layer.
pub fn background_blocked(sprite: &Sprite, layer: LayerId) -> bool {
    sprite.layer(layer).is_some_and(protected)
}

impl Session {
    /// Places the file as a new Smart Object above the active layer, with a
    /// cel for every host frame, as one undo step.
    pub fn place_smart_object(&mut self, place: Place, sources: Sources) -> Result<Placed> {
        let raw = PathBuf::from(place.filename);
        let full = match sources.host_folder {
            Some(folder) if raw.is_relative() => normalize(&folder.join(&raw)),
            _ => normalize(&raw),
        };
        let path = [full, raw]
            .into_iter()
            .find(|path| sources.files.info(path).is_some_and(|info| info.is_file))
            .ok_or_else(|| {
                failure(format!(
                    "PlaceSmartObject: File not found: {}",
                    place.filename
                ))
            })?;
        if place.host_path.is_some_and(|host| same_file(host, &path)) {
            return Err(Error::Invalid(
                "PlaceSmartObject: Cannot place document into itself",
            ));
        }
        let (source, stamp) = sources.cache.source(&path, sources.files).map_err(|_| {
            failure(format!(
                "PlaceSmartObject: Failed to load file: {}",
                path.display()
            ))
        })?;
        let name = place.name.unwrap_or_else(|| file_title(&path));
        let sprite = self.sprite();
        let (x, y) = place.position.unwrap_or((
            i32::from(sprite.width) / 2 - i32::from(source.width) / 2,
            i32::from(sprite.height) / 2 - i32::from(source.height) / 2,
        ));
        let mut object = SmartObject::new(path.to_string_lossy());
        let mut transform = object.transform();
        transform.frame.position = (f64::from(x), f64::from(y));
        object.set_transform(transform)?;
        object.set_source_stamp(stamp);
        let layer = Layer::smart_object(name, object);
        let mut placed = None;
        let edit = self.apply(|sprite| {
            let id = sprite.insert_layer_after(layer, place.above)?;
            sprite.sync_smart_object_timeline(id, &source)?;
            placed = Some(id);
            Ok(Some(Region::Document))
        })?;
        Ok(Placed {
            edit,
            layers: vec![(placed.expect("placed layer"), path)],
        })
    }

    /// Saves `layers` to a new source at `path` (with `.aseprite` added when
    /// it has no extension), then replaces them with one Smart Object at the
    /// origin above the top one, as one undo step. The file is written
    /// before the document changes, so undo keeps it.
    pub fn convert_to_smart_object(
        &mut self,
        layers: &[LayerId],
        path: &Path,
        mut sources: Sources,
    ) -> Result<Placed> {
        if !ConvertTarget::SmartObject.available(self.sprite(), layers) {
            return Err(Error::Invalid("Cannot convert to smart object"));
        }
        let roots = self.sprite().layer_roots(layers)?;
        let path = source_file_path(path);
        let (source, stamp) = save_source(self.sprite(), &roots, &path, &mut sources)?;
        let name = match selected(self.sprite(), layers).as_slice() {
            [layer] => layer.name().to_owned(),
            _ => file_title(&path),
        };
        let top = *roots.last().expect("convertible layers");
        let mut placed = None;
        let edit = self.apply(|sprite| {
            let id = sprite.insert_layer_after(smart_layer(name, &path, stamp), Some(top))?;
            for &root in &roots {
                sprite.remove_layer(root)?;
            }
            sprite.sync_smart_object_timeline(id, &source)?;
            placed = Some(id);
            Ok(Some(Region::Document))
        })?;
        Ok(Placed {
            edit,
            layers: vec![(placed.expect("converted layer"), path)],
        })
    }

    /// Saves each selected layer, with its descendants, to its own source
    /// in `folder` and replaces it with a Smart Object, as one undo step.
    /// Existing files are never replaced: a taken name gets `_2`, `_3` and
    /// so on. Layers that are already Smart Objects are skipped.
    pub fn separate_smart_objects(
        &mut self,
        layers: &[LayerId],
        folder: &Path,
        mut sources: Sources,
    ) -> Result<Placed> {
        if !ConvertTarget::SeparateSmartObjects.available(self.sprite(), layers) {
            return Err(Error::Invalid("Cannot convert to separate smart objects"));
        }
        let sprite = self.sprite();
        let mut saved = Vec::new();
        for root in sprite.layer_roots(layers)? {
            let layer = sprite.layer(root).expect("selected layer");
            if layer.is_smart_object() {
                continue;
            }
            let base = sanitize_file_name(layer.name());
            // Each file is written before the next name is chosen, so two
            // layers with the same name get different files.
            let path = (1u32..)
                .map(|count| {
                    let name = if count == 1 {
                        base.clone()
                    } else {
                        format!("{base}_{count}")
                    };
                    folder.join(format!("{name}.{SOURCE_EXTENSION}"))
                })
                .find(|path| sources.files.info(path).is_none())
                .expect("a free file name");
            let (source, stamp) = save_source(sprite, &[root], &path, &mut sources)?;
            saved.push((root, layer.name().to_owned(), path, source, stamp));
        }
        let mut placed = Vec::new();
        let edit = self.apply(|sprite| {
            if saved.is_empty() {
                return Ok(None);
            }
            for (root, name, path, source, stamp) in &saved {
                let id = sprite
                    .insert_layer_after(smart_layer(name.clone(), path, *stamp), Some(*root))?;
                sprite.remove_layer(*root)?;
                sprite.sync_smart_object_timeline(id, source)?;
                placed.push((id, path.clone()));
            }
            Ok(Some(Region::Document))
        })?;
        Ok(Placed {
            edit,
            layers: placed,
        })
    }

    /// Convert to Group: unpacks one Smart Object into a group of its
    /// source's layers, or puts two or more layers into a new group named
    /// "Group". One undo step; returns the group.
    pub fn convert_to_group(
        &mut self,
        layers: &[LayerId],
        mut sources: Sources,
    ) -> Result<(Option<Edit>, LayerId)> {
        if !ConvertTarget::Group.available(self.sprite(), layers) {
            return Err(Error::Invalid("Cannot convert to group"));
        }
        let roots = self.sprite().layer_roots(layers)?;
        let unpack = match selected(self.sprite(), layers).as_slice() {
            [layer] => layer
                .smart_object_data()
                .map(|object| (layer.id(), object.clone())),
            _ => None,
        };
        if let Some((id, object)) = unpack {
            let source = load_for_unpack(&object, &mut sources)?;
            let mut group = None;
            let edit = self.apply(|sprite| {
                group = Some(sprite.unpack_smart_object(id, &source)?);
                Ok(Some(Region::Document))
            })?;
            return Ok((edit, group.expect("unpacked group")));
        }
        let top = *roots.last().expect("grouped layers");
        let mut group = None;
        let edit = self.apply(|sprite| {
            let id = sprite.insert_layer_after(Layer::group("Group"), Some(top))?;
            for &root in &roots {
                sprite.restack_layer(root, Some(id), None)?;
            }
            group = Some(id);
            Ok(Some(Region::Document))
        })?;
        Ok((edit, group.expect("new group")))
    }
}

impl Document {
    /// See [`Session::place_smart_object`].
    pub fn place_smart_object(&mut self, place: Place, sources: Sources) -> Result<Placed> {
        self.finish();
        self.session_mut().place_smart_object(place, sources)
    }

    /// See [`Session::convert_to_smart_object`].
    pub fn convert_to_smart_object(
        &mut self,
        layers: &[LayerId],
        path: &Path,
        sources: Sources,
    ) -> Result<Placed> {
        self.finish();
        self.session_mut()
            .convert_to_smart_object(layers, path, sources)
    }

    /// See [`Session::separate_smart_objects`].
    pub fn separate_smart_objects(
        &mut self,
        layers: &[LayerId],
        folder: &Path,
        sources: Sources,
    ) -> Result<Placed> {
        self.finish();
        self.session_mut()
            .separate_smart_objects(layers, folder, sources)
    }

    /// See [`Session::convert_to_group`].
    pub fn convert_to_group(
        &mut self,
        layers: &[LayerId],
        sources: Sources,
    ) -> Result<(Option<Edit>, LayerId)> {
        self.finish();
        self.session_mut().convert_to_group(layers, sources)
    }
}

/// The distinct layers of `layers` that exist, bottom to top.
fn selected<'a>(sprite: &'a Sprite, layers: &[LayerId]) -> Vec<&'a Layer> {
    sprite
        .layers()
        .iter()
        .filter(|layer| layers.contains(&layer.id()))
        .collect()
}

fn failure(message: String) -> Error {
    Error::Io(io::Error::other(message))
}

fn file_title(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn same_file(a: &Path, b: &Path) -> bool {
    let (a, b) = (normalize(a), normalize(b));
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

fn smart_layer(name: String, path: &Path, stamp: SourceStamp) -> Layer {
    let mut object = SmartObject::new(path.to_string_lossy());
    object.set_source_stamp(stamp);
    Layer::smart_object(name, object)
}

/// Writes `roots` as a new source at `path` and loads it back.
fn save_source(
    sprite: &Sprite,
    roots: &[LayerId],
    path: &Path,
    sources: &mut Sources,
) -> Result<(Arc<Sprite>, SourceStamp)> {
    let saved = || -> Result<_> {
        let source = sprite.layers_as_source(roots)?;
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or(SOURCE_EXTENSION);
        let bytes = Project::new(source).to_bytes(extension)?.primary;
        sources.files.write(path, &bytes)?;
        Ok(())
    };
    saved().map_err(|error| failure(format!("Failed to save smart object: {error}")))?;
    sources
        .cache
        .reload(path, sources.files)
        .map_err(|error| failure(format!("Failed to save smart object: {error}")))
}

/// The loaded source of `object`, or else the one on disk.
fn load_for_unpack(object: &SmartObject, sources: &mut Sources) -> Result<Arc<Sprite>> {
    let path = resolve_source_path(object, sources.host_folder, sources.files);
    let cache = &mut *sources.cache;
    if let Some(source) = cache
        .cached(&path)
        .or_else(|| cache.cached(Path::new(object.filepath())))
    {
        return Ok(source);
    }
    cache
        .source(&path, sources.files)
        .map(|(source, _)| source)
        .map_err(|_| {
            failure(format!(
                "Cannot convert to group: linked file could not be loaded: {}",
                object.filepath()
            ))
        })
}
