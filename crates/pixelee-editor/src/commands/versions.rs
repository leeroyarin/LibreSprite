// SPDX-License-Identifier: GPL-2.0-only

//! The version commands: Save Version, Version History, Restore Version, Open Version as Copy
//! and Delete Version, over a document and its version store. Frontends bind them to menus,
//! keys and dialogs and give the local time.

use std::path::{Path, PathBuf};

use pixelee_codecs::{Error, Project, Result};
use pixelee_versions::{
    DEFAULT_AUTHOR, FsStorage, SNAPSHOT_EXTENSION, Stamp, VersionEntry, VersionStorage,
    VersionStore,
};

use crate::{Document, Edit};

pub const SAVE_VERSION: &str = "SaveVersion";
pub const VERSION_HISTORY: &str = "VersionHistory";
pub const RESTORE_VERSION: &str = "RestoreVersion";
pub const OPEN_VERSION: &str = "OpenVersion";
pub const DELETE_VERSION: &str = "DeleteVersion";
/// The five command ids.
pub const VERSION_COMMANDS: [&str; 5] = [
    SAVE_VERSION,
    VERSION_HISTORY,
    RESTORE_VERSION,
    OPEN_VERSION,
    DELETE_VERSION,
];

/// The longest note the Save Version dialog keeps, in characters.
pub const NOTE_LIMIT: usize = 256;
/// The author of the backup saved before a restore.
pub const AUTO_AUTHOR: &str = "auto";

pub const SAVE_FAILED: &str = "Failed to save project version.";
pub const SAVE_FIRST: &str = "Please save this document before viewing version history.";
pub const RESTORE_FAILED: &str = "Failed to restore version.";
pub const OPEN_COPY_FAILED: &str = "Failed to open version as copy.";

/// Whether the version commands can run: they need an open document.
pub fn version_commands_enabled(document: Option<&Document>) -> bool {
    document.is_some()
}

/// The version store of the document saved at `path`. An untitled document has none and must
/// be saved first.
pub fn document_versions(path: Option<&Path>) -> Option<VersionStore<FsStorage>> {
    path.map(VersionStore::for_document)
}

/// Save Version's parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveVersionParams {
    pub note: String,
    pub author: String,
    /// Whether a frontend with a UI asks for the note first.
    pub ui: bool,
}

impl SaveVersionParams {
    /// The parameters as given: `note` defaults to empty, `author` to `user` (also when
    /// empty), and `ui` is true unless it is given and is neither `true` nor `1`.
    pub fn new(note: Option<&str>, author: Option<&str>, ui: Option<&str>) -> Self {
        Self {
            note: note.unwrap_or_default().to_owned(),
            author: match author {
                Some(author) if !author.is_empty() => author.to_owned(),
                _ => DEFAULT_AUTHOR.to_owned(),
            },
            ui: ui.is_none_or(|ui| ui == "true" || ui == "1"),
        }
    }

    /// The text the dialog starts with: the `note` parameter.
    pub fn dialog_text(&self) -> &str {
        &self.note
    }

    /// Takes the dialog's text as the note, cut to [`NOTE_LIMIT`] characters.
    pub fn confirm_dialog(&mut self, text: &str) {
        self.note = text.chars().take(NOTE_LIMIT).collect();
    }
}

impl Default for SaveVersionParams {
    fn default() -> Self {
        Self::new(None, None, None)
    }
}

/// The status after a save: "Version #NNNN saved".
pub fn saved_message(id: i64) -> String {
    format!("Version #{id:04} saved")
}

/// Saves the document's current content, unsaved edits included, as a new version.
pub fn save_version<S: VersionStorage>(
    store: &mut VersionStore<S>,
    document: &Document,
    params: &SaveVersionParams,
    at: Stamp,
) -> Result<VersionEntry> {
    let snapshot = document.session().to_bytes(SNAPSHOT_EXTENSION)?.primary;
    store.save_encoded(
        &snapshot,
        document.sprite(),
        &params.note,
        &params.author,
        at,
    )
}

/// The versions in `store`, ascending by id. An untitled document has no store and gets
/// [`SAVE_FIRST`].
pub fn version_history<S: VersionStorage>(
    store: Option<&VersionStore<S>>,
) -> Result<Vec<VersionEntry>> {
    store.ok_or(Error::Invalid(SAVE_FIRST))?.list()
}

/// The undo label of restoring version `id`.
pub fn restore_label(id: i64) -> String {
    format!("Restore v{id:04}")
}

/// The note of the backup saved before restoring version `id`.
pub fn backup_note(id: i64) -> String {
    format!("Auto-backup before restoring v{id:04}")
}

/// A finished restore.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored {
    pub id: i64,
    /// The backup version, or `None` when it could not be saved.
    pub backup: Option<i64>,
    /// The undo step, or `None` when the version equals the current content.
    pub edit: Option<Edit>,
}

impl Restored {
    /// The status after the restore.
    pub fn message(&self) -> String {
        match self.backup {
            Some(backup) => format!("Restored v{:04} (backup v{backup:04} created)", self.id),
            None => format!("Restored v{:04} (no backup could be saved)", self.id),
        }
    }
}

/// Restores version `id` into `document` as one undo step, after saving the current content
/// as an `auto` backup version. An id of 0 or less is ignored.
///
/// A missing entry or snapshot fails before anything is written. A failed backup does not
/// stop the restore. A snapshot that cannot be read fails after the backup and leaves the
/// document unchanged.
pub fn restore_version<S: VersionStorage>(
    store: &mut VersionStore<S>,
    document: &mut Document,
    id: i64,
    at: Stamp,
) -> Result<Option<Restored>> {
    if id <= 0 {
        return Ok(None);
    }
    let entry = store.entry(id)?;
    let bytes = store
        .storage()
        .read(&entry.file)
        .map_err(Error::Io)?
        .ok_or(Error::Invalid("the version's snapshot is missing"))?;
    let backup = SaveVersionParams {
        note: backup_note(id),
        author: AUTO_AUTHOR.to_owned(),
        ui: false,
    };
    let backup = save_version(store, document, &backup, at)
        .ok()
        .map(|entry| entry.id);
    let project = Project::from_bytes(SNAPSHOT_EXTENSION, bytes)?;
    let edit = document.replace_sprite_named(&restore_label(id), project.sprite)?;
    Ok(Some(Restored { id, backup, edit }))
}

/// The path of a copy of version `id` of the document at `document`:
/// `<folder>/<title> (vNNNN).<ext>`, with ` 2`, ` 3`… before the extension while `exists`
/// says the path is taken.
pub fn copy_path(document: &Path, id: i64, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let folder = document.parent().unwrap_or(Path::new(""));
    let title = document
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extension = document
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    let base = format!("{title} (v{id:04})");
    let mut path = folder.join(format!("{base}{extension}"));
    let mut n = 2;
    while exists(&path) {
        path = folder.join(format!("{base} {n}{extension}"));
        n += 1;
    }
    path
}

/// A version opened as a new document.
pub struct VersionCopy {
    /// Where the copy saves: a path that did not exist.
    pub path: PathBuf,
    /// The copy, with unsaved changes because its file does not exist yet.
    pub document: Document,
}

/// Opens version `id` of the document at `document_path` as a new document. The current
/// document is untouched. An id of 0 or less is ignored.
pub fn open_version_copy<S: VersionStorage>(
    store: &VersionStore<S>,
    document_path: &Path,
    id: i64,
) -> Result<Option<VersionCopy>> {
    if id <= 0 {
        return Ok(None);
    }
    let project = store.load_snapshot(id)?;
    let path = copy_path(document_path, id, Path::exists);
    let mut document = Document::new(project);
    document.session_mut().mark_unsaved();
    Ok(Some(VersionCopy { path, document }))
}

/// Deletes version `id`. Returns `false` for an id of 0 or less, which is ignored.
pub fn delete_version<S: VersionStorage>(store: &mut VersionStore<S>, id: i64) -> Result<bool> {
    if id <= 0 {
        return Ok(false);
    }
    store.delete(id)?;
    Ok(true)
}
