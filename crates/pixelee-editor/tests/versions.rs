// SPDX-License-Identifier: GPL-2.0-only

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use pixelee_codecs::{Error, Project};
use pixelee_core::{Depth, Image, Rgba, Sprite};
use pixelee_editor::Document;
use pixelee_editor::commands::versions::{
    AUTO_AUTHOR, DELETE_VERSION, NOTE_LIMIT, OPEN_COPY_FAILED, OPEN_VERSION, RESTORE_FAILED,
    RESTORE_VERSION, SAVE_FAILED, SAVE_FIRST, SAVE_VERSION, SaveVersionParams, VERSION_COMMANDS,
    VERSION_HISTORY, backup_note, copy_path, delete_version, document_versions, open_version_copy,
    restore_label, restore_version, save_version, saved_message, version_commands_enabled,
    version_history,
};
use pixelee_versions::{
    FsStorage, MemoryStorage, Stamp, VersionStorage, VersionStore, snapshot_base, versions_dir,
};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const GREEN: Rgba = [0, 255, 0, 255];

/// A folder of its own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("pixelee-v03-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn at(second: u8) -> Stamp {
    Stamp {
        year: 2026,
        month: 12,
        day: 28,
        hour: 10,
        minute: 0,
        second,
    }
}

fn filled(color: Rgba) -> Sprite {
    let mut image = Image::blank(4, 3, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&color);
    Sprite::from_image(image).unwrap()
}

/// A document saved at `<dir>/name`, showing `color`.
fn saved(dir: &Path, name: &str, color: Rgba) -> (PathBuf, Document) {
    let path = dir.join(name);
    let project = Project::new(filled(color));
    project.save(&path).unwrap();
    (path.clone(), Document::new(Project::open(&path).unwrap()))
}

fn color_of(sprite: &Sprite) -> Rgba {
    sprite
        .render(0, None, false)
        .unwrap()
        .pixel(0, 0)
        .unwrap()
        .try_into()
        .unwrap()
}

fn paint(document: &mut Document, color: Rgba) {
    document.replace_sprite(filled(color)).unwrap().unwrap();
}

fn store(path: &Path) -> VersionStore<FsStorage> {
    document_versions(Some(path)).unwrap()
}

fn params(note: &str) -> SaveVersionParams {
    SaveVersionParams::new(Some(note), None, Some("false"))
}

#[test]
fn save_version_command_stores_note_and_author() {
    assert_eq!(
        SaveVersionParams::default(),
        SaveVersionParams {
            note: String::new(),
            author: "user".into(),
            ui: true
        }
    );
    let given = SaveVersionParams::new(Some("before shading"), Some("agent"), None);
    assert_eq!(
        (given.note.as_str(), given.author.as_str(), given.ui),
        ("before shading", "agent", true)
    );
    assert_eq!(SaveVersionParams::new(None, Some(""), None).author, "user");
    for (ui, expected) in [
        ("true", true),
        ("1", true),
        ("false", false),
        ("0", false),
        ("yes", false),
        ("", false),
    ] {
        assert_eq!(
            SaveVersionParams::new(None, None, Some(ui)).ui,
            expected,
            "{ui:?}"
        );
    }

    // The dialog starts with the note, and its text replaces it, cut to 256 characters.
    let mut dialog = SaveVersionParams::new(Some("draft"), None, None);
    assert_eq!(dialog.dialog_text(), "draft");
    dialog.confirm_dialog("");
    assert_eq!(dialog.note, "");
    let long: String = "é".repeat(300);
    dialog.confirm_dialog(&long);
    assert_eq!(NOTE_LIMIT, 256);
    assert_eq!(dialog.note.chars().count(), 256);
    assert!(long.starts_with(&dialog.note));

    // Both are stored.
    let root = Scratch::new();
    let (path, document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    let entry = save_version(&mut versions, &document, &given, at(1)).unwrap();
    assert_eq!(
        (entry.note.as_str(), entry.author.as_str()),
        ("before shading", "agent")
    );
    // The entry and thumbnail describe the document.
    assert_eq!(
        (entry.width, entry.height, entry.frames, entry.layers),
        (4, 3, 1, 1)
    );
    let thumbnail = fs::read(versions_dir(&path).join(&entry.thumbnail)).unwrap();
    let thumbnail = Project::from_bytes("png", thumbnail).unwrap().sprite;
    assert_eq!((thumbnail.width, thumbnail.height), (4, 3));
    assert_eq!(color_of(&thumbnail), RED);
    let entry = save_version(&mut versions, &document, &dialog, at(2)).unwrap();
    assert_eq!(entry.note.chars().count(), 256);
    assert_eq!(entry.author, "user");
    assert_eq!(versions.list().unwrap().len(), 2);
}

#[test]
fn save_version_untitled_requires_save_as() {
    // An untitled document has no store, so nothing can be saved until Save As gives it a path.
    assert!(document_versions(None).is_none());
    let root = Scratch::new();
    let mut document = Document::new(Project::new(filled(RED)));
    paint(&mut document, BLUE);
    assert!(fs::read_dir(root.path()).unwrap().next().is_none());

    // After Save As the store sits next to the new file and saves the current content.
    let path = root.path().join("new.aseprite");
    document.session_mut().save_ase(&path).unwrap();
    let mut versions = store(&path);
    assert_eq!(versions.storage().dir(), versions_dir(&path));
    let entry = save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    assert_eq!(entry.id, 1);
    let snapshot = versions.load_snapshot(1).unwrap();
    assert_eq!(color_of(&snapshot.sprite), BLUE);
}

#[test]
fn save_version_reports_result() {
    assert_eq!(saved_message(1), "Version #0001 saved");
    assert_eq!(saved_message(12345), "Version #12345 saved");
    assert_eq!(SAVE_FAILED, "Failed to save project version.");

    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    let entry = save_version(&mut versions, &document, &params("one"), at(1)).unwrap();
    assert_eq!(saved_message(entry.id), "Version #0001 saved");

    // The snapshot cannot be written: the save fails and the document is not changed.
    paint(&mut document, BLUE);
    let blocked = versions_dir(&path).join(format!("{}.aseprite", snapshot_base(2, at(2))));
    fs::create_dir_all(&blocked).unwrap();
    assert!(save_version(&mut versions, &document, &params("two"), at(2)).is_err());
    assert!(document.session().dirty());
    assert_eq!(color_of(document.sprite()), BLUE);
    assert_eq!(versions.list().unwrap().len(), 1);
}

#[test]
fn version_commands_need_an_open_document() {
    assert_eq!(
        VERSION_COMMANDS,
        [
            "SaveVersion",
            "VersionHistory",
            "RestoreVersion",
            "OpenVersion",
            "DeleteVersion"
        ]
    );
    assert_eq!(
        [
            SAVE_VERSION,
            VERSION_HISTORY,
            RESTORE_VERSION,
            OPEN_VERSION,
            DELETE_VERSION
        ],
        VERSION_COMMANDS
    );
    assert!(!version_commands_enabled(None));
    let document = Document::new(Project::new(filled(RED)));
    assert!(version_commands_enabled(Some(&document)));
}

#[test]
fn version_history_untitled_shows_save_first() {
    assert_eq!(
        SAVE_FIRST,
        "Please save this document before viewing version history."
    );
    let none: Option<&VersionStore<MemoryStorage>> = None;
    assert!(matches!(
        version_history(none),
        Err(Error::Invalid(SAVE_FIRST))
    ));

    let root = Scratch::new();
    let (path, document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    assert!(version_history(Some(&versions)).unwrap().is_empty());
    save_version(&mut versions, &document, &params("a"), at(1)).unwrap();
    save_version(&mut versions, &document, &params("b"), at(2)).unwrap();
    let notes: Vec<String> = version_history(Some(&versions))
        .unwrap()
        .into_iter()
        .map(|entry| entry.note)
        .collect();
    assert_eq!(notes, ["a", "b"]);
}

#[test]
fn restore_version_missing_entry_or_file_fails() {
    assert_eq!(RESTORE_FAILED, "Failed to restore version.");
    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    let entry = save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    paint(&mut document, BLUE);
    let manifest = fs::read(versions_dir(&path).join("manifest.json")).unwrap();
    let revision = document.session().revision();

    // No such version: nothing changes and no backup is saved.
    assert!(restore_version(&mut versions, &mut document, 7, at(2)).is_err());
    // The snapshot file is gone: the same.
    fs::remove_file(versions_dir(&path).join(&entry.file)).unwrap();
    assert!(restore_version(&mut versions, &mut document, 1, at(3)).is_err());
    assert_eq!(
        fs::read(versions_dir(&path).join("manifest.json")).unwrap(),
        manifest
    );
    assert_eq!(document.session().revision(), revision);
    assert_eq!(color_of(document.sprite()), BLUE);
}

#[test]
fn restore_version_saves_auto_backup_first() {
    assert_eq!(AUTO_AUTHOR, "auto");
    assert_eq!(backup_note(1), "Auto-backup before restoring v0001");
    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    save_version(&mut versions, &document, &params("red"), at(1)).unwrap();
    // Unsaved edits are what the backup keeps.
    paint(&mut document, BLUE);
    let restored = restore_version(&mut versions, &mut document, 1, at(2))
        .unwrap()
        .unwrap();
    assert_eq!(restored.backup, Some(2));
    let backup = versions.entry(2).unwrap();
    assert_eq!(backup.author, "auto");
    assert_eq!(backup.note, "Auto-backup before restoring v0001");
    assert_eq!(backup.created, at(2).iso());
    assert_eq!(color_of(&versions.load_snapshot(2).unwrap().sprite), BLUE);
    assert_eq!(color_of(document.sprite()), RED);
}

#[test]
fn restore_version_backup_failure() {
    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    save_version(&mut versions, &document, &params("red"), at(1)).unwrap();
    paint(&mut document, BLUE);
    // The backup's snapshot cannot be written.
    let blocked = versions_dir(&path).join(format!("{}.aseprite", snapshot_base(2, at(2))));
    fs::create_dir_all(&blocked).unwrap();
    let restored = restore_version(&mut versions, &mut document, 1, at(2))
        .unwrap()
        .unwrap();
    // The restore goes on; undo brings the edits back.
    assert_eq!(restored.backup, None);
    assert_eq!(
        restored.message(),
        "Restored v0001 (no backup could be saved)"
    );
    assert_eq!(color_of(document.sprite()), RED);
    assert_eq!(versions.list().unwrap().len(), 1);
    document.undo().unwrap();
    assert_eq!(color_of(document.sprite()), BLUE);
}

#[test]
fn restore_version_load_failure_keeps_document_and_backup() {
    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    let entry = save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    paint(&mut document, BLUE);
    let revision = document.session().revision();
    fs::write(versions_dir(&path).join(&entry.file), b"not a document").unwrap();
    assert!(restore_version(&mut versions, &mut document, 1, at(2)).is_err());
    assert_eq!(document.session().revision(), revision);
    assert_eq!(color_of(document.sprite()), BLUE);
    let backup = versions.entry(2).unwrap();
    assert_eq!(backup.author, "auto");
    assert_eq!(color_of(&versions.load_snapshot(2).unwrap().sprite), BLUE);
}

#[test]
fn restore_version_replaces_content() {
    let root = Scratch::new();
    // A .png document keeps its .png path: the store stays next to it.
    let (path, mut document) = saved(root.path(), "art.png", RED);
    let mut versions = store(&path);
    save_version(&mut versions, &document, &params("red"), at(1)).unwrap();
    paint(&mut document, BLUE);
    paint(&mut document, GREEN);
    document.session_mut().mark_saved();
    assert!(!document.session().dirty());

    let restored = restore_version(&mut versions, &mut document, 1, at(2))
        .unwrap()
        .unwrap();
    assert!(restored.edit.is_some());
    assert_eq!(color_of(document.sprite()), RED);
    assert!(document.session().dirty());
    assert_eq!(document.session().undo_label(), Some("Restore v0001"));
    assert_eq!(restore_label(12), "Restore v0012");
    assert_eq!(versions.storage().dir(), versions_dir(&path));
    // The file on disk is not touched.
    assert_eq!(
        color_of(&Project::open(&path).unwrap().sprite),
        RED,
        "the saved file still holds its own content"
    );

    // One undo step: undo returns to green, then the older history is still there.
    document.undo().unwrap();
    assert_eq!(color_of(document.sprite()), GREEN);
    assert!(!document.session().dirty());
    document.undo().unwrap();
    assert_eq!(color_of(document.sprite()), BLUE);
    document.redo().unwrap();
    document.redo().unwrap();
    assert_eq!(color_of(document.sprite()), RED);

    // An open control gesture, such as a slider drag, is finished first, so the restore is
    // its own step.
    paint(&mut document, GREEN);
    document.begin_control();
    document.replace_sprite_in_control(filled(BLUE)).unwrap();
    restore_version(&mut versions, &mut document, 1, at(4))
        .unwrap()
        .unwrap();
    assert_eq!(color_of(document.sprite()), RED);
    document.undo().unwrap();
    assert_eq!(color_of(document.sprite()), BLUE);
    document.undo().unwrap();
    assert_eq!(color_of(document.sprite()), GREEN);
    document.redo().unwrap();
    document.redo().unwrap();

    // Restoring what is already shown makes no step.
    let revision = document.session().revision();
    let again = restore_version(&mut versions, &mut document, 1, at(3))
        .unwrap()
        .unwrap();
    assert_eq!(again.edit, None);
    assert_eq!(document.session().revision(), revision);
}

#[test]
fn restore_version_reports_backup_id() {
    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    save_version(&mut versions, &document, &params(""), at(2)).unwrap();
    paint(&mut document, BLUE);
    let restored = restore_version(&mut versions, &mut document, 1, at(3))
        .unwrap()
        .unwrap();
    assert_eq!(restored.message(), "Restored v0001 (backup v0003 created)");
}

#[test]
fn open_version_copy_creates_new_document() {
    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    paint(&mut document, BLUE);
    let revision = document.session().revision();

    let copy = open_version_copy(&versions, &path, 1).unwrap().unwrap();
    assert_eq!(copy.path, root.path().join("art (v0001).aseprite"));
    assert!(!copy.path.exists());
    assert_eq!(color_of(copy.document.sprite()), RED);
    assert!(
        copy.document.session().dirty(),
        "its file does not exist yet"
    );
    assert_eq!(document.session().revision(), revision);
    assert_eq!(color_of(document.sprite()), BLUE);

    // A taken name gets a number before the extension.
    fs::write(&copy.path, b"taken").unwrap();
    let second = open_version_copy(&versions, &path, 1).unwrap().unwrap();
    assert_eq!(second.path, root.path().join("art (v0001) 2.aseprite"));
    let taken = [
        root.path().join("art (v0012).png"),
        root.path().join("art (v0012) 2.png"),
    ];
    assert_eq!(
        copy_path(&root.path().join("art.png"), 12, |p| taken
            .iter()
            .any(|t| t == p)),
        root.path().join("art (v0012) 3.png")
    );
    assert_eq!(
        copy_path(Path::new("dir/notes"), 3, |_| false),
        Path::new("dir").join("notes (v0003)")
    );
}

#[test]
fn open_version_copy_read_only() {
    // The copy is an ordinary document: it can be edited and saved at its path.
    let root = Scratch::new();
    let (path, document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    let mut copy = open_version_copy(&versions, &path, 1).unwrap().unwrap();
    paint(&mut copy.document, GREEN);
    copy.document.session_mut().save_ase(&copy.path).unwrap();
    assert!(!copy.document.session().dirty());
    assert_eq!(color_of(&Project::open(&copy.path).unwrap().sprite), GREEN);
    assert_eq!(color_of(&Project::open(&path).unwrap().sprite), RED);
}

#[test]
fn open_version_copy_missing_fails() {
    assert_eq!(OPEN_COPY_FAILED, "Failed to open version as copy.");
    let root = Scratch::new();
    let (path, document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    let entry = save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    assert!(open_version_copy(&versions, &path, 2).is_err());
    fs::remove_file(versions_dir(&path).join(&entry.file)).unwrap();
    assert!(open_version_copy(&versions, &path, 1).is_err());
    assert!(!root.path().join("art (v0001).aseprite").exists());
}

#[test]
fn version_commands_ignore_non_positive_ids() {
    let root = Scratch::new();
    let (path, mut document) = saved(root.path(), "art.aseprite", RED);
    let mut versions = store(&path);
    save_version(&mut versions, &document, &params(""), at(1)).unwrap();
    // A stored entry with id 0 is still ignored.
    let dir = versions_dir(&path);
    let manifest = String::from_utf8(fs::read(dir.join("manifest.json")).unwrap()).unwrap();
    let with_zero = manifest.replace("\"id\":1,", "\"id\":0,");
    assert_ne!(with_zero, manifest);
    fs::write(dir.join("manifest.json"), &with_zero).unwrap();
    paint(&mut document, BLUE);
    let revision = document.session().revision();
    let before = versions.storage().list().unwrap();
    for id in [0, -1] {
        assert_eq!(
            restore_version(&mut versions, &mut document, id, at(2)).unwrap(),
            None
        );
        assert!(open_version_copy(&versions, &path, id).unwrap().is_none());
        assert!(!delete_version(&mut versions, id).unwrap());
    }
    assert_eq!(document.session().revision(), revision);
    assert_eq!(versions.storage().list().unwrap(), before);
    assert_eq!(
        fs::read_to_string(dir.join("manifest.json")).unwrap(),
        with_zero
    );

    // A positive id deletes.
    fs::write(dir.join("manifest.json"), &manifest).unwrap();
    assert!(delete_version(&mut versions, 1).unwrap());
    assert!(versions.list().unwrap().is_empty());
    assert!(delete_version(&mut versions, 1).is_err());
}
