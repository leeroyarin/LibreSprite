// SPDX-License-Identifier: GPL-2.0-only

use std::fs;
use std::path::{Path, PathBuf};

use pixelee_codecs::{Error, Project};
use pixelee_core::{Cel, Depth, Image, Layer, Rgba, Sprite};
use pixelee_versions::{
    FsStorage, MANIFEST_FILE, Manifest, MemoryStorage, RECOVERED_AUTHOR, Stamp, THUMBNAIL_SIZE,
    VersionEntry, VersionStorage, VersionStore, normalize_path, snapshot_base, thumbnail_png,
    thumbnail_size, versions_dir,
};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn at(second: u8) -> Stamp {
    Stamp {
        year: 2026,
        month: 12,
        day: 28,
        hour: 9,
        minute: 5,
        second,
    }
}

/// A `w` × `h` sprite with `frames` frames: a group holding one layer with `color` at its
/// corner, and a top layer filled with `color`.
fn sprite(w: u16, h: u16, frames: u16, color: Rgba) -> Sprite {
    let mut sprite = Sprite::empty(w, h, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let inner = sprite.add_layer(Layer::image("Inner"), 1).unwrap();
    let top = sprite.add_layer(Layer::image("Top"), 0).unwrap();
    for frame in 0..frames {
        let mut image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
        image.set_pixel(0, 0, &color);
        sprite.set_cel(frame, inner, Cel::image(image)).unwrap();
        let mut image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
        for y in 0..h {
            for x in 0..w {
                image.set_pixel(x, y, &color);
            }
        }
        sprite.set_cel(frame, top, Cel::image(image)).unwrap();
    }
    sprite
}

fn project(color: Rgba) -> Project {
    Project::new(sprite(8, 6, 2, color))
}

fn memory() -> VersionStore<MemoryStorage> {
    VersionStore::new(MemoryStorage::new(), "art.aseprite")
}

/// The flattened frames of `sprite`, to compare documents.
fn frames(sprite: &Sprite) -> Vec<Image> {
    (0..sprite.frames().len() as u16)
        .map(|frame| sprite.render(frame, None, false).unwrap())
        .collect()
}

fn same_document(a: &Sprite, b: &Sprite) -> bool {
    let names =
        |s: &Sprite| -> Vec<String> { s.layers().iter().map(|l| l.name().to_owned()).collect() };
    (a.width, a.height) == (b.width, b.height) && names(a) == names(b) && frames(a) == frames(b)
}

fn read_manifest(storage: &impl VersionStorage) -> Option<Vec<u8>> {
    storage.read(MANIFEST_FILE).unwrap()
}

fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn version_store_creates_folder_next_to_document() {
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("a").join("b").join("art.aseprite");
    let dir = versions_dir(&document);
    assert_eq!(dir, root.path().join("a/b/art.aseprite.versions"));
    // The path is normalized without touching the disk.
    let dotted = root.path().join("a/./c/../b/art.aseprite");
    assert_eq!(versions_dir(&dotted), dir);
    assert_eq!(
        normalize_path(Path::new("x/./y/../../z")),
        PathBuf::from("z")
    );
    assert_eq!(normalize_path(Path::new("../x/..")), PathBuf::from(".."));
    assert_eq!(normalize_path(Path::new("/../x")), PathBuf::from("/x"));
    assert_eq!(normalize_path(Path::new("./x/.")), PathBuf::from("x"));
    assert!(!dir.exists());

    // Listing creates nothing; the first save creates the folder with its parents.
    let mut store = VersionStore::for_document(&document);
    assert!(store.list().unwrap().is_empty());
    assert!(!root.path().join("a").exists());
    let entry = store.save(&project(RED), "", "", at(1)).unwrap();
    assert!(dir.is_dir());
    assert_eq!(store.storage().dir(), dir);
    assert_eq!(
        listing(&dir),
        [
            MANIFEST_FILE.to_owned(),
            entry.file.clone(),
            entry.thumbnail.clone()
        ]
    );
    assert_eq!(store.storage().list().unwrap(), listing(&dir), "sorted");
    let manifest = Manifest::parse(&fs::read(dir.join(MANIFEST_FILE)).unwrap()).unwrap();
    assert_eq!(manifest.document, "art.aseprite");
}

#[test]
fn version_manifest_missing_starts_fresh() {
    let store = memory();
    let manifest = store.manifest().unwrap();
    assert_eq!(manifest, Manifest::new("art.aseprite"));
    assert_eq!((manifest.format, manifest.next_id), (1, 1));
    assert!(manifest.versions.is_empty());
    assert!(store.storage().files().is_empty(), "reading writes nothing");
    let mut store = store;
    assert_eq!(store.save(&project(RED), "", "", at(0)).unwrap().id, 1);
}

#[test]
fn version_manifest_invalid_starts_fresh() {
    for text in [
        "",
        "{",
        "not json",
        "[1, 2]",
        "\"text\"",
        "null",
        r#"{"format":2,"document":"x","nextId":9,"versions":[]}"#,
        r#"{"document":"x","nextId":9,"versions":[]}"#,
    ] {
        assert!(Manifest::parse(text.as_bytes()).is_none(), "{text}");
        let mut store = memory();
        store
            .storage_mut()
            .write(MANIFEST_FILE, text.as_bytes())
            .unwrap();
        assert_eq!(
            store.manifest().unwrap(),
            Manifest::new("art.aseprite"),
            "{text}"
        );
        assert_eq!(store.save(&project(RED), "", "", at(0)).unwrap().id, 1);
        let written = Manifest::parse(&read_manifest(store.storage()).unwrap()).unwrap();
        assert_eq!(written.versions.len(), 1);
    }
    // Missing fields read as zero or empty, and a missing list is empty.
    let sparse = Manifest::parse(br#"{"format":1,"versions":[{"id":3}]}"#).unwrap();
    assert_eq!(sparse.document, "");
    assert_eq!(
        sparse.versions,
        [VersionEntry {
            id: 3,
            ..VersionEntry::default()
        }]
    );
    assert_eq!(sparse.next_id, 4);
    let wrong_types = Manifest::parse(
        br#"{"format":1.9,"document":5,"nextId":"7","versions":[{"id":"2","note":3,"bytes":12.7}]}"#,
    )
    .unwrap();
    assert_eq!(
        (wrong_types.document.as_str(), wrong_types.next_id),
        ("", 1)
    );
    assert_eq!(wrong_types.versions[0].id, 0);
    assert_eq!(wrong_types.versions[0].note, "");
    assert_eq!(wrong_types.versions[0].bytes, 12);
    assert!(
        Manifest::parse(br#"{"format":1,"versions":7}"#)
            .unwrap()
            .versions
            .is_empty()
    );
}

#[test]
fn version_manifest_next_id_never_reuses_an_id() {
    let parse = |text: &str| Manifest::parse(text.as_bytes()).unwrap().next_id;
    assert_eq!(
        parse(r#"{"format":1,"nextId":2,"versions":[{"id":7},{"id":3}]}"#),
        8
    );
    assert_eq!(
        parse(r#"{"format":1,"nextId":20,"versions":[{"id":7}]}"#),
        20
    );
    assert_eq!(parse(r#"{"format":1,"nextId":0,"versions":[]}"#), 1);
    assert_eq!(parse(r#"{"format":1,"nextId":-4,"versions":[]}"#), 1);

    let mut store = memory();
    store
        .storage_mut()
        .write(
            MANIFEST_FILE,
            br#"{"format":1,"document":"art.aseprite","nextId":1,"versions":[{"id":5,"file":"old.aseprite"}]}"#,
        )
        .unwrap();
    assert_eq!(store.save(&project(RED), "", "", at(0)).unwrap().id, 6);
}

#[test]
fn version_manifest_entry_round_trips_all_fields() {
    let entry = VersionEntry {
        id: 12,
        file: "v0012_20261228-090501.aseprite".into(),
        thumbnail: "v0012_20261228-090501.png".into(),
        created: "2026-12-28T09:05:01".into(),
        note: "Before \"shading\" \\ ünïcode".into(),
        author: "agent".into(),
        width: 640,
        height: 480,
        frames: 3,
        layers: 5,
        bytes: 123_456_789_012,
    };
    let manifest = Manifest {
        format: 1,
        document: "art.aseprite".into(),
        next_id: 13,
        versions: vec![entry.clone()],
    };
    let text = manifest.to_json();
    assert!(!text.contains('\n') && !text.contains(": "), "compact");
    assert!(text.starts_with(r#"{"document":"art.aseprite","format":1,"nextId":13,"versions":[{"author":"agent","bytes":123456789012,"created":"2026-12-28T09:05:01","file":"#));
    assert_eq!(Manifest::parse(text.as_bytes()).unwrap(), manifest);

    // A save fills every field from the document.
    let mut store = memory();
    let project = project(RED);
    let saved = store.save(&project, "first", "user", at(1)).unwrap();
    let encoded = project.to_bytes("aseprite").unwrap().primary;
    assert_eq!(
        saved,
        VersionEntry {
            id: 1,
            file: "v0001_20261228-090501.aseprite".into(),
            thumbnail: "v0001_20261228-090501.png".into(),
            created: "2026-12-28T09:05:01".into(),
            note: "first".into(),
            author: "user".into(),
            width: 8,
            height: 6,
            frames: 2,
            // Group, its child and the top layer.
            layers: 3,
            bytes: encoded.len() as u64,
        }
    );
    assert_eq!(store.list().unwrap(), std::slice::from_ref(&saved));
    // The stored next id moves on with each save.
    let stored: serde_json::Value =
        serde_json::from_slice(&read_manifest(store.storage()).unwrap()).unwrap();
    assert_eq!(stored["nextId"], 2);
    assert_eq!(
        store.storage().files()[&saved.file].len() as u64,
        saved.bytes
    );
}

#[test]
fn version_manifest_keeps_any_author() {
    let mut store = memory();
    for (second, author) in ["user", "agent", "auto", "some-tool 2.0", ""]
        .iter()
        .enumerate()
    {
        store
            .save(&project(RED), "", author, at(second as u8))
            .unwrap();
    }
    let authors: Vec<String> = store
        .list()
        .unwrap()
        .into_iter()
        .map(|e| e.author)
        .collect();
    assert_eq!(authors, ["user", "agent", "auto", "some-tool 2.0", "user"]);
}

#[test]
fn version_created_timestamp_format() {
    let stamp = Stamp {
        year: 2027,
        month: 1,
        day: 2,
        hour: 3,
        minute: 4,
        second: 5,
    };
    assert_eq!(stamp.iso(), "2027-01-02T03:04:05");
    assert_eq!(stamp.file_part(), "20270102-030405");
    assert_eq!(Stamp::parse_file_part("20270102-030405"), Some(stamp));
    for bad in [
        "20270102030405",
        "2027010-030405",
        "20271302-030405",
        "20270100-030405",
        "20270102-240405",
        "20270102-036005",
        "2027a102-030405",
        "20270102-0304055",
    ] {
        assert_eq!(Stamp::parse_file_part(bad), None, "{bad}");
    }
    assert_eq!(snapshot_base(7, stamp), "v0007_20270102-030405");
    assert_eq!(snapshot_base(12345, stamp), "v12345_20270102-030405");
    let mut store = memory();
    let entry = store.save(&project(RED), "", "", stamp).unwrap();
    // Local time, no UTC offset.
    assert_eq!(entry.created, "2027-01-02T03:04:05");
}

#[test]
fn version_save_assigns_increasing_ids_within_one_second() {
    let mut store = memory();
    let first = store.save(&project(RED), "a", "", at(9)).unwrap();
    let second = store.save(&project(BLUE), "b", "", at(9)).unwrap();
    assert_eq!((first.id, second.id), (1, 2));
    assert_ne!(first.file, second.file);
    assert_ne!(first.thumbnail, second.thumbnail);
    assert_eq!(store.manifest().unwrap().next_id, 3);
    assert_eq!(store.storage().files().len(), 5);
}

#[test]
fn version_snapshot_reopens_to_saved_sprite() {
    let mut store = memory();
    let original = project(RED);
    let entry = store.save(&original, "", "", at(3)).unwrap();
    assert_eq!(entry.file, "v0001_20261228-090503.aseprite");
    let reopened = store.load_snapshot(1).unwrap();
    assert!(same_document(&reopened.sprite, &original.sprite));
    // The bytes are a complete native document.
    let bytes = store.storage().files()[&entry.file].clone();
    let direct = Project::from_bytes("aseprite", bytes).unwrap();
    assert!(same_document(&direct.sprite, &original.sprite));
    // Loading an unknown id or a missing file fails.
    assert!(store.load_snapshot(2).is_err());
    store.storage_mut().remove(&entry.file).unwrap();
    assert!(matches!(
        store.load_snapshot(1),
        Err(Error::Invalid(message)) if message.contains("missing")
    ));
}

#[test]
fn version_save_captures_unsaved_edits_without_cleaning_document() {
    // The document on disk holds red; the project in memory has been edited to blue.
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("art.aseprite");
    project(RED).save(&path).unwrap();
    let on_disk = fs::read(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut edited = Project::open(&path).unwrap();
    edited.sprite = sprite(8, 6, 2, BLUE);

    let mut store = VersionStore::for_document(&path);
    store.save(&edited, "unsaved", "", at(4)).unwrap();
    assert!(same_document(
        &store.load_snapshot(1).unwrap().sprite,
        &edited.sprite
    ));
    // The document file is untouched and nothing else is written next to it.
    assert_eq!(fs::read(&path).unwrap(), on_disk);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_eq!(
        listing(root.path()),
        ["art.aseprite", "art.aseprite.versions"]
    );
    assert!(same_document(
        &Project::open(&path).unwrap().sprite,
        &project(RED).sprite
    ));
}

#[test]
fn version_thumbnail_fits_128_without_upscaling() {
    assert_eq!(THUMBNAIL_SIZE, 128);
    for ((w, h), expected) in [
        ((300, 100), (128, 43)),
        ((100, 300), (43, 128)),
        ((256, 256), (128, 128)),
        ((129, 1), (128, 1)),
        ((1000, 3), (128, 1)),
        ((128, 128), (128, 128)),
        ((128, 40), (128, 40)),
        ((50, 20), (50, 20)),
        ((1, 1), (1, 1)),
    ] {
        assert_eq!(thumbnail_size(w, h), expected, "{w}x{h}");
    }
    for (w, h) in [(300u16, 100u16), (100, 300), (256, 256), (1, 1), (50, 20)] {
        let source = sprite(w, h, 1, RED);
        let png = thumbnail_png(&source).unwrap();
        let thumb = Project::from_bytes("png", png).unwrap().sprite;
        let expected = thumbnail_size(u32::from(w), u32::from(h));
        assert_eq!(
            (u32::from(thumb.width), u32::from(thumb.height)),
            expected,
            "{w}x{h}"
        );
        // Nearest neighbour keeps the corner pixels of frame 0.
        let image = thumb.render(0, None, false).unwrap();
        assert_eq!(image.pixel(0, 0).unwrap(), RED);
        let (tw, th) = (thumb.width - 1, thumb.height - 1);
        assert_eq!(image.pixel(tw, th).unwrap(), RED);
    }
    // Nearest neighbour picks source pixels and never blends: columns striped red and blue
    // stay pure in the halved thumbnail.
    let mut striped = Image::blank(256, 256, Depth::Rgba, 0).unwrap();
    for y in 0..256 {
        for x in 0..256 {
            assert!(striped.set_pixel(x, y, if x % 2 == 0 { &RED } else { &BLUE }));
        }
    }
    let thumb = Project::from_bytes(
        "png",
        thumbnail_png(&Sprite::from_image(striped).unwrap()).unwrap(),
    )
    .unwrap()
    .sprite
    .render(0, None, false)
    .unwrap();
    for y in 0..128 {
        for x in 0..128 {
            let pixel = thumb.pixel(x, y).unwrap();
            assert!(pixel == RED || pixel == BLUE, "{x},{y}");
        }
    }
    // Frame 0 only: a second frame in another colour does not show.
    let mut two = sprite(4, 4, 2, RED);
    let top = two
        .layers()
        .iter()
        .find(|l| l.name() == "Top")
        .unwrap()
        .id();
    two.set_cel(
        1,
        top,
        Cel::image(Image::blank(4, 4, Depth::Rgba, 0).unwrap()),
    )
    .unwrap();
    let thumb = Project::from_bytes("png", thumbnail_png(&two).unwrap()).unwrap();
    assert_eq!(
        thumb
            .sprite
            .render(0, None, false)
            .unwrap()
            .pixel(3, 3)
            .unwrap(),
        RED
    );
}

#[test]
fn version_thumbnail_failure_keeps_version() {
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("art.aseprite");
    let dir = versions_dir(&document);
    // A folder where the thumbnail goes makes its write fail.
    fs::create_dir_all(dir.join(format!("{}.png", snapshot_base(1, at(5))))).unwrap();
    let mut store = VersionStore::for_document(&document);
    let entry = store.save(&project(RED), "", "", at(5)).unwrap();
    assert_eq!(entry.thumbnail, "v0001_20261228-090505.png");
    assert!(dir.join(&entry.file).is_file());
    assert!(dir.join(&entry.thumbnail).is_dir());
    assert_eq!(store.list().unwrap(), [entry]);
    assert!(!listing(&dir).iter().any(|name| name.ends_with(".tmp")));
}

#[test]
fn version_snapshot_failure_does_not_consume_id() {
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("art.aseprite");
    let dir = versions_dir(&document);
    let mut store = VersionStore::for_document(&document);
    let first = store.save(&project(RED), "", "", at(1)).unwrap();
    let manifest = fs::read(dir.join(MANIFEST_FILE)).unwrap();

    let blocked = dir.join(format!("{}.aseprite", snapshot_base(2, at(2))));
    fs::create_dir_all(&blocked).unwrap();
    assert!(store.save(&project(BLUE), "", "", at(2)).is_err());
    assert_eq!(fs::read(dir.join(MANIFEST_FILE)).unwrap(), manifest);
    assert_eq!(store.list().unwrap(), std::slice::from_ref(&first));
    assert!(
        !dir.join(format!("{}.png", snapshot_base(2, at(2))))
            .exists()
    );
    assert!(!listing(&dir).iter().any(|name| name.ends_with(".tmp")));

    let next = store.save(&project(BLUE), "", "", at(3)).unwrap();
    assert_eq!(next.id, 2);
    assert_eq!(store.list().unwrap(), [first, next]);
}

#[test]
fn version_manifest_write_is_atomic_and_checked() {
    // In memory: the manifest goes through a temporary file that does not stay.
    let mut store = memory();
    store.save(&project(RED), "", "", at(0)).unwrap();
    assert!(
        store
            .storage()
            .files()
            .keys()
            .all(|name| !name.ends_with(".tmp"))
    );

    // On disk: a folder in the temporary file's place makes the manifest write fail. The
    // save reports it, removes its snapshot and thumbnail, and the id stays free.
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("art.aseprite");
    let dir = versions_dir(&document);
    let tmp = dir.join(format!("{MANIFEST_FILE}.tmp"));
    fs::create_dir_all(&tmp).unwrap();
    let mut store = VersionStore::for_document(&document);
    assert!(store.save(&project(RED), "", "", at(1)).is_err());
    assert_eq!(
        listing(&dir),
        [format!("{MANIFEST_FILE}.tmp")],
        "only the blocking folder remains"
    );
    assert!(tmp.is_dir());
    fs::remove_dir(&tmp).unwrap();
    let first = store.save(&project(RED), "", "", at(2)).unwrap();
    assert_eq!(first.id, 1);

    // A failed rename is reported too, and leaves the earlier manifest whole.
    let before = fs::read(dir.join(MANIFEST_FILE)).unwrap();
    let mut storage = FsStorage::new(&dir);
    fs::create_dir_all(dir.join("other.json")).unwrap();
    assert!(storage.replace("other.json", b"{}").is_err());
    assert!(!dir.join("other.json.tmp").exists());
    fs::create_dir_all(&tmp).unwrap();
    assert!(storage.replace(MANIFEST_FILE, b"{}").is_err());
    assert_eq!(fs::read(dir.join(MANIFEST_FILE)).unwrap(), before);
    // A folder in the manifest's own place is an error, not an empty list.
    fs::remove_dir(&tmp).unwrap();
    let blocked = tempfile::tempdir().unwrap();
    let document = blocked.path().join("art.aseprite");
    fs::create_dir_all(versions_dir(&document).join(MANIFEST_FILE)).unwrap();
    assert!(VersionStore::for_document(&document).list().is_err());
}

#[test]
fn version_list_order() {
    let mut store = memory();
    for second in [30, 10, 20] {
        store.save(&project(RED), "", "", at(second)).unwrap();
    }
    let ids: Vec<i64> = store.list().unwrap().iter().map(|e| e.id).collect();
    assert_eq!(ids, [1, 2, 3], "ascending by id, whatever the times");
    // A manifest listing ids out of order is kept as written.
    store
        .storage_mut()
        .write(
            MANIFEST_FILE,
            br#"{"format":1,"nextId":9,"versions":[{"id":4},{"id":2}]}"#,
        )
        .unwrap();
    let ids: Vec<i64> = store.list().unwrap().iter().map(|e| e.id).collect();
    assert_eq!(ids, [4, 2]);
}

#[test]
fn version_delete_removes_files_and_keeps_next_id() {
    let mut store = memory();
    let first = store.save(&project(RED), "", "", at(1)).unwrap();
    let second = store.save(&project(BLUE), "", "", at(2)).unwrap();
    store.delete(2).unwrap();
    assert_eq!(store.list().unwrap(), std::slice::from_ref(&first));
    assert!(!store.storage().files().contains_key(&second.file));
    assert!(!store.storage().files().contains_key(&second.thumbnail));
    assert_eq!(store.manifest().unwrap().next_id, 3);
    assert_eq!(store.save(&project(RED), "", "", at(3)).unwrap().id, 3);

    // Missing files are ignored.
    store.storage_mut().remove(&first.file).unwrap();
    store.storage_mut().remove(&first.thumbnail).unwrap();
    store.delete(1).unwrap();
    let ids: Vec<i64> = store.list().unwrap().iter().map(|e| e.id).collect();
    assert_eq!(ids, [3]);
    // An entry without a thumbnail deletes too.
    store
        .storage_mut()
        .write(
            MANIFEST_FILE,
            br#"{"format":1,"nextId":9,"versions":[{"id":4,"file":"x.aseprite","thumbnail":""}]}"#,
        )
        .unwrap();
    store.storage_mut().write("x.aseprite", b"x").unwrap();
    store.delete(4).unwrap();
    assert!(!store.storage().files().contains_key("x.aseprite"));
    assert_eq!(store.manifest().unwrap().next_id, 9);

    // On disk too: a missing thumbnail, a missing snapshot and an empty thumbnail name.
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("art.aseprite");
    let dir = versions_dir(&document);
    let mut store = VersionStore::for_document(&document);
    let first = store.save(&project(RED), "", "", at(1)).unwrap();
    let second = store.save(&project(BLUE), "", "", at(2)).unwrap();
    fs::remove_file(dir.join(&first.thumbnail)).unwrap();
    fs::remove_file(dir.join(&second.file)).unwrap();
    store.delete(1).unwrap();
    store.delete(2).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert_eq!(listing(&dir), [MANIFEST_FILE]);
    fs::write(
        dir.join(MANIFEST_FILE),
        br#"{"format":1,"nextId":9,"versions":[{"id":4,"file":"x.aseprite","thumbnail":""}]}"#,
    )
    .unwrap();
    fs::write(dir.join("x.aseprite"), b"x").unwrap();
    store.delete(4).unwrap();
    assert_eq!(listing(&dir), [MANIFEST_FILE]);
}

#[test]
fn version_delete_rejects_unknown_and_non_positive_ids() {
    let mut store = memory();
    store.save(&project(RED), "", "", at(1)).unwrap();
    let before = store.storage().clone();
    for id in [0, -1, 2, 99] {
        assert!(store.delete(id).is_err(), "{id}");
        assert!(store.storage() == &before, "{id} changed nothing");
    }
    assert!(memory().delete(1).is_err());
    // An entry stored with id 0 still cannot be deleted.
    store
        .storage_mut()
        .write(
            MANIFEST_FILE,
            br#"{"format":1,"versions":[{"id":0,"file":"x.aseprite"}]}"#,
        )
        .unwrap();
    store.storage_mut().write("x.aseprite", b"x").unwrap();
    let before = store.storage().clone();
    assert!(store.delete(0).is_err());
    assert!(store.storage() == &before);
}

#[test]
fn version_manifest_rebuild_by_scan() {
    let mut store = memory();
    let first = store.save(&project(RED), "one", "user", at(1)).unwrap();
    let second = store.save(&project(BLUE), "two", "agent", at(2)).unwrap();
    let third = store.save(&project(RED), "three", "user", at(3)).unwrap();
    store.storage_mut().remove(&second.thumbnail).unwrap();
    store
        .storage_mut()
        .write("notes.txt", b"not a snapshot")
        .unwrap();
    store
        .storage_mut()
        .write("v0009_20261228-090509.aseprite", b"not an ase file")
        .unwrap();
    for bad in [
        "v12_20261228-090501.aseprite",
        "v0000_20261228-090501.aseprite",
        "v0005_2026-090501.aseprite",
        "w0005_20261228-090501.aseprite",
        "v0005_20261228-090501.png",
        "v0005_20261228X090501.aseprite",
    ] {
        store.storage_mut().write(bad, b"x").unwrap();
    }
    let recovered = |entry: &VersionEntry, thumbnail: &str| VersionEntry {
        thumbnail: thumbnail.to_owned(),
        note: String::new(),
        author: RECOVERED_AUTHOR.to_owned(),
        ..entry.clone()
    };
    let unreadable = VersionEntry {
        id: 9,
        file: "v0009_20261228-090509.aseprite".into(),
        created: "2026-12-28T09:05:09".into(),
        author: RECOVERED_AUTHOR.into(),
        bytes: 15,
        ..VersionEntry::default()
    };
    let expected = vec![
        recovered(&first, &first.thumbnail),
        recovered(&second, ""),
        recovered(&third, &third.thumbnail),
        unreadable,
    ];
    // Missing and corrupt manifests both rebuild from the files.
    for manifest in [None, Some(&b"{ broken"[..])] {
        match manifest {
            None => store.storage_mut().remove(MANIFEST_FILE).unwrap(),
            Some(bytes) => store.storage_mut().write(MANIFEST_FILE, bytes).unwrap(),
        }
        let rebuilt = store.manifest().unwrap();
        assert_eq!(rebuilt.versions, expected);
        assert_eq!(rebuilt.next_id, 10);
        assert_eq!(rebuilt.document, "art.aseprite");
        // Listing does not write it.
        assert_eq!(read_manifest(store.storage()).as_deref(), manifest);
    }
    // The rebuilt entries work: load, delete, and the next save writes the manifest.
    assert!(same_document(
        &store.load_snapshot(3).unwrap().sprite,
        &project(RED).sprite
    ));
    let next = store.save(&project(BLUE), "", "", at(10)).unwrap();
    assert_eq!(next.id, 10);
    let written = Manifest::parse(&read_manifest(store.storage()).unwrap()).unwrap();
    assert_eq!(written.versions.len(), 5);
    store.delete(2).unwrap();
    assert!(store.list().unwrap().iter().all(|e| e.id != 2));

    // A valid manifest is trusted: files it does not name are left alone.
    store
        .storage_mut()
        .write("v0042_20261228-090542.aseprite", b"x")
        .unwrap();
    assert!(store.list().unwrap().iter().all(|e| e.id != 42));

    // Ids past four digits sort by number, not by name.
    let mut store = memory();
    for name in [
        "v10000_20261228-090501.aseprite",
        "v9999_20261228-090501.aseprite",
        "v0100_20261228-090501.aseprite",
    ] {
        store.storage_mut().write(name, b"x").unwrap();
    }
    let rebuilt = store.manifest().unwrap();
    let ids: Vec<i64> = rebuilt.versions.iter().map(|e| e.id).collect();
    assert_eq!(ids, [100, 9999, 10000]);
    assert_eq!(rebuilt.next_id, 10001);

    // On disk, a folder named like a snapshot is not a version.
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("art.aseprite");
    let dir = versions_dir(&document);
    let mut store = VersionStore::for_document(&document);
    let saved = store.save(&project(RED), "", "", at(1)).unwrap();
    fs::create_dir_all(dir.join("v0007_20261228-090507.aseprite")).unwrap();
    fs::remove_file(dir.join(MANIFEST_FILE)).unwrap();
    let rebuilt = store.list().unwrap();
    assert_eq!(rebuilt.len(), 1);
    assert_eq!(rebuilt[0].file, saved.file);
}

#[test]
fn version_manifest_cache_sees_external_change() {
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("art.aseprite");
    let dir = versions_dir(&document);
    let mut store = VersionStore::for_document(&document);
    store.save(&project(RED), "aaaa", "", at(1)).unwrap();
    assert_eq!(store.list().unwrap()[0].note, "aaaa");
    // Another program rewrites the manifest with the same size at once.
    let path = dir.join(MANIFEST_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let changed = text.replace("\"aaaa\"", "\"bbbb\"");
    assert_eq!(changed.len(), text.len());
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, &changed).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(store.list().unwrap()[0].note, "bbbb");
    // A second store on the same folder sees it too.
    assert_eq!(
        VersionStore::for_document(&document).list().unwrap()[0].note,
        "bbbb"
    );
}

#[test]
fn version_store_runs_on_in_memory_storage() {
    let mut store = memory();
    let first = store.save(&project(RED), "a", "", at(1)).unwrap();
    let second = store.save(&project(BLUE), "b", "agent", at(2)).unwrap();
    assert_eq!(store.list().unwrap(), [first.clone(), second.clone()]);
    assert!(same_document(
        &store.load_snapshot(2).unwrap().sprite,
        &project(BLUE).sprite
    ));
    store.delete(1).unwrap();
    assert_eq!(store.list().unwrap(), std::slice::from_ref(&second));
    let names: Vec<&String> = store.storage().files().keys().collect();
    assert_eq!(
        names,
        [&MANIFEST_FILE.to_owned(), &second.file, &second.thumbnail]
    );

    // The same operations on disk give the same files and manifest.
    let root = tempfile::tempdir().unwrap();
    let document = root.path().join("art.aseprite");
    let mut disk = VersionStore::for_document(&document);
    disk.save(&project(RED), "a", "", at(1)).unwrap();
    disk.save(&project(BLUE), "b", "agent", at(2)).unwrap();
    disk.delete(1).unwrap();
    let dir = versions_dir(&document);
    assert_eq!(
        listing(&dir),
        [
            MANIFEST_FILE.to_owned(),
            second.file.clone(),
            second.thumbnail.clone()
        ]
    );
    assert_eq!(
        fs::read(dir.join(MANIFEST_FILE)).unwrap(),
        store.storage().files()[MANIFEST_FILE]
    );
    // MemoryStorage itself: rename of a missing file fails, remove of one does not.
    let mut storage = MemoryStorage::new();
    assert!(storage.rename("a", "b").is_err());
    storage.remove("a").unwrap();
    assert!(storage.read("a").unwrap().is_none());
}
