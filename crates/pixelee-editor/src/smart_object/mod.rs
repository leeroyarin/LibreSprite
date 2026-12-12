// SPDX-License-Identifier: GPL-2.0-only

//! Smart Object sources: finding the linked file, its link status, a cache
//! shared by every host document, and refreshing layers from it.

mod cache;
mod files;
mod refresh;

pub use cache::SourceCache;
pub use files::{FileInfo, NativeFiles, SourceFiles};
pub use refresh::{
    HostRef, RefreshRequest, Refreshed, Sources, refresh_available, refresh_targets,
};

use pixelee_core::smart_object::{SourceStamp, lockout_status};
use pixelee_core::{LayerId, SmartObject, Sprite};
use std::path::{Component, Path, PathBuf};

/// The status tip for a tool that would change `layer`'s pixels, when it
/// is a Smart Object; frontends show it instead of drawing.
pub fn lockout_tip(sprite: &Sprite, layer: LayerId) -> Option<String> {
    sprite
        .layer(layer)
        .filter(|info| info.is_smart_object())
        .map(|info| lockout_status(info.name()))
}

/// Refuses a direct pixel edit of a Smart Object layer with its status tip.
pub(crate) fn refuse_pixels(sprite: &Sprite, layer: LayerId) -> pixelee_codecs::Result<()> {
    match lockout_tip(sprite, layer) {
        Some(tip) => Err(pixelee_codecs::Error::Unsupported(tip)),
        None => Ok(()),
    }
}

/// How a Smart Object's linked file looks on disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkStatus {
    /// The file is loaded and unchanged.
    Linked,
    /// The file changed since it was loaded, or was never loaded.
    Outdated,
    /// The file is absent, not a file, or has no readable time.
    Missing,
    /// The path is empty or the file has no bytes.
    Broken,
}

/// The linked file's path. Tries, in order, the stored absolute path, the
/// stored relative path in the host's folder, the same file name in the
/// host's folder, and finally the stored path as written.
pub fn resolve_source_path(
    object: &SmartObject,
    host_folder: Option<&Path>,
    files: &dyn SourceFiles,
) -> PathBuf {
    let stored = Path::new(object.filepath());
    let is_file = |path: &Path| files.info(path).is_some_and(|info| info.is_file);
    if stored.is_absolute() && is_file(&normalize(stored)) {
        return normalize(stored);
    }
    if let Some(folder) = host_folder {
        if !object.relative_path().is_empty() {
            let candidate = normalize(&folder.join(object.relative_path()));
            if is_file(&candidate) {
                return candidate;
            }
        }
        if let Some(name) = file_name(object.filepath()) {
            let candidate = normalize(&folder.join(name));
            if is_file(&candidate) {
                return candidate;
            }
        }
    }
    normalize(stored)
}

/// The link status of `object`, from the disk alone. A non-empty corrupt
/// file still reports Linked or Outdated; only loading it shows the damage.
pub fn link_status(
    object: &SmartObject,
    host_folder: Option<&Path>,
    files: &dyn SourceFiles,
) -> LinkStatus {
    if object.filepath().is_empty() {
        return LinkStatus::Broken;
    }
    let path = resolve_source_path(object, host_folder, files);
    match disk_stamp(&path, files) {
        Err(LinkStatus::Broken) => LinkStatus::Broken,
        Err(_) => LinkStatus::Missing,
        Ok(stamp) if object.source_stamp().is_outdated_by(stamp) => LinkStatus::Outdated,
        Ok(_) => LinkStatus::Linked,
    }
}

/// The stamp of the file at `path`, or the status that prevents loading it.
fn disk_stamp(path: &Path, files: &dyn SourceFiles) -> Result<SourceStamp, LinkStatus> {
    let info = files
        .info(path)
        .filter(|info| info.is_file)
        .ok_or(LinkStatus::Missing)?;
    if info.length == 0 {
        return Err(LinkStatus::Broken);
    }
    let (seconds, nanos) = info.modified.ok_or(LinkStatus::Missing)?;
    Ok(SourceStamp {
        seconds,
        nanos,
        length: info.length,
    })
}

/// The last component of a stored path, whichever separator it uses.
fn file_name(path: &str) -> Option<&str> {
    path.rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty() && *name != "." && *name != "..")
}

/// `path` without `.` components and with `..` applied where possible.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut parts: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if matches!(parts.last(), Some(Component::Normal(_))) => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.iter().collect()
}
