// SPDX-License-Identifier: GPL-2.0-only

use super::{LinkStatus, SourceFiles, disk_stamp, normalize};
use pixelee_codecs::{Error, Project, Result};
use pixelee_core::Sprite;
use pixelee_core::smart_object::SourceStamp;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Loaded Smart Object sources by path, shared by every layer and host
/// document. Nothing loads until a render, edit or refresh needs it. A
/// newer load replaces an entry; callers holding the old source keep it.
#[derive(Clone, Debug, Default)]
pub struct SourceCache {
    entries: HashMap<PathBuf, Entry>,
}

#[derive(Clone, Debug)]
struct Entry {
    sprite: Arc<Sprite>,
    stamp: SourceStamp,
}

impl SourceCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The cached source at `path`, if one is loaded.
    pub fn cached(&self, path: &Path) -> Option<Arc<Sprite>> {
        self.entries
            .get(&normalize(path))
            .map(|entry| entry.sprite.clone())
    }

    /// The source at `path`, loading it when it is not cached or has
    /// changed on disk since it was cached.
    pub fn source(
        &mut self,
        path: &Path,
        files: &dyn SourceFiles,
    ) -> Result<(Arc<Sprite>, SourceStamp)> {
        let key = normalize(path);
        let stamp = disk_stamp(&key, files).map_err(refusal)?;
        if let Some(entry) = self.entries.get(&key)
            && !entry.stamp.is_outdated_by(stamp)
        {
            return Ok((entry.sprite.clone(), entry.stamp));
        }
        self.load(&key, stamp, files)
    }

    /// Reads the source at `path` again, whatever the cache holds.
    pub fn reload(
        &mut self,
        path: &Path,
        files: &dyn SourceFiles,
    ) -> Result<(Arc<Sprite>, SourceStamp)> {
        let key = normalize(path);
        let stamp = disk_stamp(&key, files).map_err(refusal)?;
        self.load(&key, stamp, files)
    }

    /// Makes `alias` find the entry cached for `path`.
    pub fn alias(&mut self, alias: &Path, path: &Path) {
        if let Some(entry) = self.entries.get(&normalize(path)).cloned() {
            self.entries.insert(normalize(alias), entry);
        }
    }

    /// Forgets every loaded source.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn load(
        &mut self,
        path: &Path,
        stamp: SourceStamp,
        files: &dyn SourceFiles,
    ) -> Result<(Arc<Sprite>, SourceStamp)> {
        let bytes = files.read(path)?;
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        let sprite = Project::from_bytes(extension, bytes)?.sprite;
        if sprite.frames().is_empty() || sprite.layers().is_empty() {
            return Err(Error::Invalid("Linked file has no sprite"));
        }
        let sprite = Arc::new(sprite);
        // Swapping the whole entry keeps the sprite and its stamp together.
        self.entries.insert(
            path.to_path_buf(),
            Entry {
                sprite: sprite.clone(),
                stamp,
            },
        );
        Ok((sprite, stamp))
    }
}

pub(super) fn refusal(status: LinkStatus) -> Error {
    match status {
        LinkStatus::Broken => Error::Invalid("Linked file is empty"),
        _ => Error::Invalid("Linked file missing on disk"),
    }
}
