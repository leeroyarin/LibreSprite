// SPDX-License-Identifier: GPL-2.0-only

//! Saving, listing, deleting and loading versions.

use std::path::Path;

use pixelee_codecs::{Error, Project, Result};
use pixelee_core::Sprite;

use crate::manifest::{MANIFEST_FILE, Manifest, VersionEntry};
use crate::storage::{FsStorage, VersionStorage, versions_dir};
use crate::thumbnail::thumbnail_png;

/// The snapshot format: a complete native document.
pub const SNAPSHOT_EXTENSION: &str = "aseprite";
/// The thumbnail format.
pub const THUMBNAIL_EXTENSION: &str = "png";
/// The author of a save that names none.
pub const DEFAULT_AUTHOR: &str = "user";
/// The author of an entry rebuilt from its snapshot file.
pub const RECOVERED_AUTHOR: &str = "recovered";

/// A local time to the second, given by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Stamp {
    /// `YYYYMMDD-HHMMSS`, as in snapshot names.
    pub fn file_part(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// `YYYY-MM-DDTHH:MM:SS`, as in `created`.
    pub fn iso(&self) -> String {
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }

    /// The stamp in a `YYYYMMDD-HHMMSS` name part.
    pub fn parse_file_part(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 15
            || bytes[8] != b'-'
            || !bytes
                .iter()
                .enumerate()
                .all(|(i, b)| i == 8 || b.is_ascii_digit())
        {
            return None;
        }
        let num = |range: std::ops::Range<usize>| text[range].parse::<u16>().ok();
        let stamp = Self {
            year: num(0..4)?,
            month: num(4..6)? as u8,
            day: num(6..8)? as u8,
            hour: num(9..11)? as u8,
            minute: num(11..13)? as u8,
            second: num(13..15)? as u8,
        };
        let valid = (1..=12).contains(&stamp.month)
            && (1..=31).contains(&stamp.day)
            && stamp.hour < 24
            && stamp.minute < 60
            && stamp.second < 61;
        valid.then_some(stamp)
    }
}

/// The name of a version's files without the extension: `vNNNN_YYYYMMDD-HHMMSS`, the id
/// padded to four digits.
pub fn snapshot_base(id: i64, at: Stamp) -> String {
    format!("v{id:04}_{}", at.file_part())
}

/// The id and stamp of a snapshot file name, `vNNNN_YYYYMMDD-HHMMSS.aseprite`.
fn parse_snapshot_name(name: &str) -> Option<(i64, Stamp)> {
    let stem = name
        .strip_suffix(SNAPSHOT_EXTENSION)?
        .strip_suffix('.')?
        .strip_prefix('v')?;
    let (digits, stamp) = stem.split_once('_')?;
    if digits.len() < 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id: i64 = digits.parse().ok()?;
    (id > 0).then_some(())?;
    Some((id, Stamp::parse_file_part(stamp)?))
}

fn io_error(error: std::io::Error) -> Error {
    Error::Io(error)
}

/// The versions of one document over a storage.
#[derive(Clone, Debug)]
pub struct VersionStore<S> {
    storage: S,
    document: String,
}

impl VersionStore<FsStorage> {
    /// The store in the `.versions` folder next to the document at `path`.
    pub fn for_document(path: &Path) -> Self {
        let document = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self::new(FsStorage::new(versions_dir(path)), document)
    }
}

impl<S: VersionStorage> VersionStore<S> {
    /// The store of the document named `document` (its file name) over `storage`.
    pub fn new(storage: S, document: impl Into<String>) -> Self {
        Self {
            storage,
            document: document.into(),
        }
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    /// The manifest as stored. When it is missing or invalid, the entries are rebuilt from
    /// the snapshot files, or the manifest starts empty when there are none.
    pub fn manifest(&self) -> Result<Manifest> {
        if let Some(bytes) = self.storage.read(MANIFEST_FILE).map_err(io_error)?
            && let Some(manifest) = Manifest::parse(&bytes)
        {
            return Ok(manifest);
        }
        self.rebuild()
    }

    /// The manifest rebuilt from the snapshot files: ids and times from their names, sizes
    /// from their contents.
    fn rebuild(&self) -> Result<Manifest> {
        let names = self.storage.list().map_err(io_error)?;
        let mut manifest = Manifest::new(self.document.clone());
        for name in &names {
            let Some((id, at)) = parse_snapshot_name(name) else {
                continue;
            };
            let Some(bytes) = self.storage.read(name).map_err(io_error)? else {
                continue;
            };
            let thumbnail = format!(
                "{}.{THUMBNAIL_EXTENSION}",
                &name[..name.len() - SNAPSHOT_EXTENSION.len() - 1]
            );
            let mut entry = VersionEntry {
                id,
                file: name.clone(),
                thumbnail: if names.contains(&thumbnail) {
                    thumbnail
                } else {
                    String::new()
                },
                created: at.iso(),
                author: RECOVERED_AUTHOR.to_owned(),
                bytes: bytes.len() as u64,
                ..VersionEntry::default()
            };
            if let Ok(project) = Project::from_bytes(SNAPSHOT_EXTENSION, bytes) {
                let sprite = &project.sprite;
                entry.width = i64::from(sprite.width);
                entry.height = i64::from(sprite.height);
                entry.frames = sprite.frames().len() as i64;
                entry.layers = sprite.layers().len() as i64;
            }
            manifest.next_id = manifest.next_id.max(id + 1);
            manifest.versions.push(entry);
        }
        manifest.versions.sort_by_key(|entry| entry.id);
        Ok(manifest)
    }

    /// Every version, ascending by id.
    pub fn list(&self) -> Result<Vec<VersionEntry>> {
        Ok(self.manifest()?.versions)
    }

    /// The version with `id`.
    pub fn entry(&self, id: i64) -> Result<VersionEntry> {
        self.manifest()?
            .entry(id)
            .cloned()
            .ok_or(Error::Invalid("no such version"))
    }

    fn write_manifest(&mut self, manifest: &Manifest) -> Result<()> {
        self.storage
            .replace(MANIFEST_FILE, manifest.to_json().as_bytes())
            .map_err(io_error)
    }

    /// Saves `project` as a new version created `at`. The id is the manifest's next id, and is
    /// not used up when the save fails. A thumbnail failure is ignored.
    pub fn save(
        &mut self,
        project: &Project,
        note: &str,
        author: &str,
        at: Stamp,
    ) -> Result<VersionEntry> {
        let snapshot = project.to_bytes(SNAPSHOT_EXTENSION)?.primary;
        self.save_encoded(&snapshot, &project.sprite, note, author, at)
    }

    /// [`Self::save`] with the snapshot already encoded as `.aseprite` bytes of `sprite`, as an
    /// editor session encodes its current state.
    pub fn save_encoded(
        &mut self,
        snapshot: &[u8],
        sprite: &Sprite,
        note: &str,
        author: &str,
        at: Stamp,
    ) -> Result<VersionEntry> {
        let mut manifest = self.manifest()?;
        let id = manifest.next_id;
        let base = snapshot_base(id, at);
        let file = format!("{base}.{SNAPSHOT_EXTENSION}");
        let thumbnail = format!("{base}.{THUMBNAIL_EXTENSION}");
        // `replace` leaves no partial snapshot.
        self.storage.replace(&file, snapshot).map_err(io_error)?;
        if let Ok(png) = thumbnail_png(sprite) {
            let _ = self.storage.replace(&thumbnail, &png);
        }
        let entry = VersionEntry {
            id,
            file: file.clone(),
            thumbnail: thumbnail.clone(),
            created: at.iso(),
            note: note.to_owned(),
            author: if author.is_empty() {
                DEFAULT_AUTHOR.to_owned()
            } else {
                author.to_owned()
            },
            width: i64::from(sprite.width),
            height: i64::from(sprite.height),
            frames: sprite.frames().len() as i64,
            layers: sprite.layers().len() as i64,
            bytes: snapshot.len() as u64,
        };
        manifest.versions.push(entry.clone());
        manifest.next_id = id + 1;
        if let Err(error) = self.write_manifest(&manifest) {
            let _ = self.storage.remove(&file);
            let _ = self.storage.remove(&thumbnail);
            return Err(error);
        }
        Ok(entry)
    }

    /// Removes the version with `id`: its snapshot, its thumbnail and its entry. Next id is
    /// kept. An id of 0 or less, or one not listed, is an error and changes nothing.
    pub fn delete(&mut self, id: i64) -> Result<()> {
        if id <= 0 {
            return Err(Error::Invalid("version ids start at 1"));
        }
        let mut manifest = self.manifest()?;
        let index = manifest
            .versions
            .iter()
            .position(|entry| entry.id == id)
            .ok_or(Error::Invalid("no such version"))?;
        let entry = manifest.versions.remove(index);
        self.storage.remove(&entry.file).map_err(io_error)?;
        if !entry.thumbnail.is_empty() {
            self.storage.remove(&entry.thumbnail).map_err(io_error)?;
        }
        self.write_manifest(&manifest)
    }

    /// The snapshot of the version with `id`, loaded.
    pub fn load_snapshot(&self, id: i64) -> Result<Project> {
        let entry = self.entry(id)?;
        let bytes = self
            .storage
            .read(&entry.file)
            .map_err(io_error)?
            .ok_or(Error::Invalid("the version's snapshot is missing"))?;
        Project::from_bytes(SNAPSHOT_EXTENSION, bytes)
    }
}
