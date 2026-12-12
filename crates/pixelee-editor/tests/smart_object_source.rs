// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::quantize::Dithering;
use pixelee_core::smart_object::{FrameTransform, SourceStamp, TimelineMapping};
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerId, PaletteEntry, SmartObject, Sprite};
use pixelee_editor::Document;
use pixelee_editor::commands::frame::{CelAddress, FrameCommand};
use pixelee_editor::smart_object::{
    FileInfo, HostRef, LinkStatus, NativeFiles, RefreshRequest, SourceCache, SourceFiles, Sources,
    link_status, refresh_available, refresh_targets, resolve_source_path,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\pixelee"
    } else {
        "/pixelee"
    })
}

#[derive(Clone)]
struct Fake {
    bytes: Vec<u8>,
    info: FileInfo,
    fail_read: bool,
}

/// A file system whose contents, times and failures the test controls.
#[derive(Default)]
struct Disk {
    files: RefCell<HashMap<PathBuf, Fake>>,
    reads: Cell<usize>,
}

impl Disk {
    fn put(&self, path: &Path, bytes: Vec<u8>, seconds: i64) {
        let info = FileInfo {
            is_file: true,
            length: bytes.len() as u64,
            modified: Some((seconds, 0)),
        };
        let fake = Fake {
            bytes,
            info,
            fail_read: false,
        };
        self.files.borrow_mut().insert(path.to_path_buf(), fake);
    }

    fn edit(&self, path: &Path, edit: impl FnOnce(&mut Fake)) {
        edit(self.files.borrow_mut().get_mut(path).unwrap());
    }

    fn remove(&self, path: &Path) {
        self.files.borrow_mut().remove(path);
    }
}

impl SourceFiles for Disk {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        self.files.borrow().get(path).map(|fake| fake.info)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.reads.set(self.reads.get() + 1);
        let files = self.files.borrow();
        let fake = files.get(path).ok_or(io::ErrorKind::NotFound)?;
        if fake.fail_read {
            return Err(io::Error::other("permission denied"));
        }
        Ok(fake.bytes.clone())
    }
}

fn pixel(red: u8) -> Image {
    Image::from_bytes(1, 1, Depth::Rgba, vec![red, 0, 0, 255]).unwrap()
}

/// A 2x1 source whose frame `f` has one pixel of red `base + f` at the left.
fn source(frames: u16, base: u8) -> Sprite {
    let mut source = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let layer = source.layer_id_at(0).unwrap();
    for frame in 0..frames {
        if frame > 0 {
            source.append_frame(100).unwrap();
        }
        source
            .set_cel(frame, layer, Cel::image(pixel(base + frame as u8)))
            .unwrap();
    }
    source
}

fn ase(sprite: &Sprite) -> Vec<u8> {
    Project::new(sprite.clone())
        .to_bytes("ase")
        .unwrap()
        .primary
}

fn host_sprite(frames: u16) -> Sprite {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    for _ in 1..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite
}

fn linked(path: &Path) -> Layer {
    Layer::smart_object("Object", SmartObject::new(path.to_string_lossy()))
}

fn host(frames: u16, path: &Path) -> (Document, LayerId) {
    let mut sprite = host_sprite(frames);
    let layer = sprite.add_layer(linked(path), 0).unwrap();
    (Document::new(Project::new(sprite)), layer)
}

fn sources<'a>(cache: &'a mut SourceCache, disk: &'a Disk) -> Sources<'a> {
    Sources {
        cache,
        files: disk,
        host_folder: None,
    }
}

fn in_folder<'a>(
    cache: &'a mut SourceCache,
    files: &'a dyn SourceFiles,
    folder: &'a Path,
) -> Sources<'a> {
    Sources {
        cache,
        files,
        host_folder: Some(folder),
    }
}

fn red(document: &Document, layer: LayerId, frame: u16) -> u8 {
    document
        .sprite()
        .image(frame, layer)
        .unwrap()
        .pixel(0, 0)
        .unwrap()[0]
}

fn object(document: &Document, layer: LayerId) -> &SmartObject {
    document
        .sprite()
        .layer(layer)
        .unwrap()
        .smart_object_data()
        .unwrap()
}

fn populated(document: &Document, layer: LayerId) -> Vec<u16> {
    let sprite = document.sprite();
    (0..sprite.frames().len() as u16)
        .filter(|&frame| sprite.cel(frame, layer).is_some())
        .collect()
}

/// Loads the source into a never-populated layer.
fn bake(document: &mut Document, layer: LayerId, cache: &mut SourceCache, disk: &Disk) {
    let refreshed = document
        .refresh_smart_objects(&[layer], sources(cache, disk), true)
        .unwrap();
    assert!(refreshed.failures.is_empty());
    assert!(refreshed.edit.is_some());
}

fn message(refreshed: &pixelee_editor::smart_object::Refreshed) -> String {
    refreshed.failures[0].1.to_string()
}

#[test]
fn smart_object_source_resolution_uses_document_fallback_order() {
    let disk = Disk::default();
    let host = root().join("host");
    let absolute = root().join("art").join("hero.ase");
    let relative = host.join("parts").join("hero.ase");
    let beside = host.join("hero.ase");
    for (path, base) in [(&absolute, 10), (&relative, 20), (&beside, 30)] {
        disk.put(path, ase(&source(1, base)), 5);
    }
    let mut object = SmartObject::new(
        root()
            .join("art")
            .join(".")
            .join("hero.ase")
            .to_string_lossy(),
    );
    object.set_relative_path("parts/../parts/hero.ase");
    let resolve = |object: &SmartObject| resolve_source_path(object, Some(&host), &disk);

    let mut cache = SourceCache::new();
    for (expected, base) in [(&absolute, 10), (&relative, 20), (&beside, 30)] {
        let path = resolve(&object);
        assert_eq!(&path, expected);
        let (sprite, _) = cache.source(&path, &disk).unwrap();
        assert_eq!(
            sprite
                .image(0, sprite.layer_id_at(0).unwrap())
                .unwrap()
                .pixel(0, 0)
                .unwrap()[0],
            base
        );
        disk.remove(expected);
    }
    // Nothing exists: the stored string, normalised.
    assert_eq!(resolve(&object), absolute);
    // Without a host folder only the stored path is tried.
    disk.put(&beside, ase(&source(1, 30)), 5);
    assert_eq!(resolve_source_path(&object, None, &disk), absolute);
    // A stored relative path is kept as written when nothing matches.
    let raw = SmartObject::new("sub/./other.ase");
    assert_eq!(
        resolve_source_path(&raw, Some(&host), &disk),
        Path::new("sub").join("other.ase")
    );
    // A Windows-style separator still yields the file name beside the host.
    let windows = SmartObject::new(r"D:\elsewhere\hero.ase");
    assert_eq!(resolve_source_path(&windows, Some(&host), &disk), beside);
}

#[test]
fn smart_object_source_status_covers_disk_states() {
    let disk = Disk::default();
    let path = root().join("hero.ase");
    disk.put(&path, ase(&source(1, 40)), 100);
    let length = disk.info(&path).unwrap().length;
    let mut object = SmartObject::new(path.to_string_lossy());
    let status = |object: &SmartObject| link_status(object, None, &disk);
    let stamp = |seconds, nanos, length| SourceStamp {
        seconds,
        nanos,
        length,
    };

    assert_eq!(status(&SmartObject::new("")), LinkStatus::Broken);
    // Never loaded: stored time zero.
    assert_eq!(status(&object), LinkStatus::Outdated);
    for (stored, expected) in [
        (stamp(100, 0, length), LinkStatus::Linked),
        (stamp(101, 0, length), LinkStatus::Linked),
        (stamp(99, 0, length), LinkStatus::Outdated),
        (stamp(99, 999_999_999, length), LinkStatus::Outdated),
        (stamp(100, 0, length + 1), LinkStatus::Outdated),
        (stamp(100, 0, 0), LinkStatus::Linked),
        (stamp(0, 0, length), LinkStatus::Outdated),
    ] {
        object.set_source_stamp(stored);
        assert_eq!(status(&object), expected, "{stored:?}");
    }
    // A never-loaded object is Outdated even when the file's time is zero.
    object.set_source_stamp(SourceStamp::default());
    disk.edit(&path, |fake| fake.info.modified = Some((0, 0)));
    assert_eq!(status(&object), LinkStatus::Outdated);
    disk.edit(&path, |fake| fake.info.modified = Some((100, 0)));

    // A change within the same second is caught by the nanoseconds.
    object.set_source_stamp(stamp(100, 0, length));
    disk.edit(&path, |fake| fake.info.modified = Some((100, 1)));
    assert_eq!(status(&object), LinkStatus::Outdated);

    disk.edit(&path, |fake| fake.info.modified = None);
    assert_eq!(status(&object), LinkStatus::Missing);
    disk.edit(&path, |fake| {
        fake.info.modified = Some((100, 0));
        fake.info.is_file = false;
    });
    assert_eq!(status(&object), LinkStatus::Missing);
    disk.put(&path, Vec::new(), 100);
    assert_eq!(status(&object), LinkStatus::Broken);
    disk.remove(&path);
    assert_eq!(status(&object), LinkStatus::Missing);

    // Corruption only shows when loading.
    disk.put(&path, b"not an aseprite file".to_vec(), 200);
    assert_eq!(status(&object), LinkStatus::Outdated);
    assert!(SourceCache::new().source(&path, &disk).is_err());
}

#[test]
fn smart_object_source_cache_is_lazy_shared_and_replaceable() {
    let disk = Disk::default();
    let path = root().join("shared.ase");
    disk.put(&path, ase(&source(1, 40)), 10);
    let mut cache = SourceCache::new();

    let mut documents: Vec<(Document, Vec<LayerId>)> = Vec::new();
    for layers in [2, 1, 1] {
        let mut sprite = host_sprite(1);
        let ids = (0..layers)
            .map(|_| sprite.add_layer(linked(&path), 0).unwrap())
            .collect();
        documents.push((Document::new(Project::new(sprite)), ids));
    }
    // Opening hosts and reading their status loads nothing.
    for (document, layers) in &documents {
        for &layer in layers {
            assert_eq!(
                link_status(object(document, layer), None, &disk),
                LinkStatus::Outdated
            );
        }
    }
    assert_eq!(disk.reads.get(), 0);
    assert!(cache.cached(&path).is_none());

    // Edits in every host share one load.
    for (document, layers) in &mut documents {
        for &layer in layers.iter() {
            document
                .edit_smart_object(layer, sources(&mut cache, &disk), |object| {
                    object.set_mapping(TimelineMapping::Hold);
                    Ok(())
                })
                .unwrap();
            assert_eq!(red(document, layer, 0), 40);
        }
    }
    assert_eq!(disk.reads.get(), 1);

    // A newer file replaces the entry; a held source stays valid.
    let held = cache.cached(&path).unwrap();
    disk.put(&path, ase(&source(1, 90)), 11);
    let (newer, stamp) = cache.source(&path, &disk).unwrap();
    assert_eq!(disk.reads.get(), 2);
    assert_eq!(stamp.seconds, 11);
    assert!(!Arc::ptr_eq(&held, &newer));
    assert!(Arc::ptr_eq(&cache.cached(&path).unwrap(), &newer));
    let layer = held.layer_id_at(0).unwrap();
    assert_eq!(held.image(0, layer).unwrap().pixel(0, 0).unwrap()[0], 40);
    assert_eq!(newer.image(0, layer).unwrap().pixel(0, 0).unwrap()[0], 90);
    cache.source(&path, &disk).unwrap();
    assert_eq!(disk.reads.get(), 2);

    // A forced refresh of every layer sharing the file reads it once.
    let (document, layers) = &mut documents[0];
    document
        .refresh_smart_objects(layers, sources(&mut cache, &disk), true)
        .unwrap();
    assert_eq!(disk.reads.get(), 3);
    assert!(layers.iter().all(|&layer| red(document, layer, 0) == 90));
    cache.clear();
    assert!(cache.cached(&path).is_none());
}

#[test]
fn smart_object_source_composition_preserves_margins() {
    // A 4x3 source: a pixel at (1,1) and one at (3,2), and a hidden layer.
    let mut source = Sprite::blank(4, 3, Depth::Rgba).unwrap();
    let bottom = source.layer_id_at(0).unwrap();
    let mut cel = Cel::image(pixel(70));
    (cel.x, cel.y) = (1, 1);
    source.set_cel(0, bottom, cel).unwrap();
    let top = source.add_image_layer().unwrap();
    let mut cel = Cel::image(pixel(80));
    (cel.x, cel.y) = (3, 2);
    source.set_cel(0, top, cel).unwrap();
    let hidden = source.add_image_layer().unwrap();
    source.set_cel(0, hidden, Cel::image(pixel(99))).unwrap();
    source
        .edit_layer(hidden, |layer| layer.set_visible(false))
        .unwrap();

    let disk = Disk::default();
    let path = root().join("canvas.ase");
    disk.put(&path, ase(&source), 1);
    let mut cache = SourceCache::new();
    let mut sprite = Sprite::blank(8, 8, Depth::Rgba).unwrap();
    let layer = sprite.add_layer(linked(&path), 0).unwrap();
    let mut document = Document::new(Project::new(sprite));
    bake(&mut document, layer, &mut cache, &disk);
    document
        .edit_smart_object(layer, sources(&mut cache, &disk), |object| {
            let mut transform = object.transform();
            transform.frame.position = (2.0, 3.0);
            object.set_transform(transform)
        })
        .unwrap();

    let cel = document.sprite().cel(0, layer).unwrap();
    assert_eq!((cel.x, cel.y), (2, 3));
    let image = document.sprite().image(0, layer).unwrap();
    assert_eq!((image.width(), image.height()), (4, 3));
    for y in 0..3 {
        for x in 0..4 {
            let expected = match (x, y) {
                (1, 1) => [70, 0, 0, 255],
                (3, 2) => [80, 0, 0, 255],
                _ => [0, 0, 0, 0],
            };
            assert_eq!(image.pixel(x, y).unwrap(), expected, "({x},{y})");
        }
    }
    assert_eq!(object(&document, layer).source_size(), (4, 3));
}

#[test]
fn smart_object_source_conversion_matches_host_colour_mode() {
    let grey = [60, 60, 60, 255];
    let entry = |color| PaletteEntry { name: None, color };
    let palette = vec![entry([0, 0, 0, 0]), entry([200, 0, 0, 255]), entry(grey)];
    for source_depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
        let mut source = Sprite::blank(2, 1, source_depth).unwrap();
        let bytes = match source_depth {
            Depth::Rgba => vec![60, 60, 60, 255, 0, 0, 0, 0],
            Depth::Grayscale => vec![60, 255, 0, 0],
            Depth::Indexed => vec![2, 0],
        };
        if source_depth == Depth::Indexed {
            source.palettes.insert(0, palette.clone());
        }
        let layer = source.layer_id_at(0).unwrap();
        let image = Image::from_bytes(2, 1, source_depth, bytes).unwrap();
        source.set_cel(0, layer, Cel::image(image)).unwrap();

        for host_depth in [Depth::Rgba, Depth::Grayscale, Depth::Indexed] {
            let disk = Disk::default();
            let path = root().join("colour.ase");
            disk.put(&path, ase(&source), 1);
            let mut sprite = Sprite::blank(2, 1, host_depth).unwrap();
            if host_depth == Depth::Indexed {
                // Index 2 holds the grey; index 0 is transparent.
                sprite.palettes.insert(0, palette.clone());
            }
            let layer = sprite.add_layer(linked(&path), 0).unwrap();
            let mut document = Document::new(Project::new(sprite));
            bake(&mut document, layer, &mut SourceCache::new(), &disk);
            let expected = match host_depth {
                Depth::Rgba => vec![60, 60, 60, 255, 0, 0, 0, 0],
                Depth::Grayscale => vec![60, 255, 0, 0],
                Depth::Indexed => vec![2, 0],
            };
            assert_eq!(
                document.sprite().image(0, layer).unwrap().to_bytes(),
                expected,
                "{source_depth:?} source in a {host_depth:?} host"
            );
        }
    }
}

#[test]
fn smart_object_source_reload_refusals_preserve_cels() {
    let path = root().join("hero.ase");
    let empty_sprite = {
        let mut sprite = Sprite::empty(2, 1, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        sprite
    };
    type Fault<'a> = (&'a str, &'a dyn Fn(&Disk));
    let faults: [Fault; 8] = [
        ("Linked file missing on disk", &|disk| disk.remove(&path)),
        ("Linked file is empty", &|disk| {
            disk.put(&path, Vec::new(), 50)
        }),
        ("Linked file missing on disk", &|disk| {
            disk.edit(&path, |fake| fake.info.modified = None)
        }),
        ("Linked file missing on disk", &|disk| {
            disk.edit(&path, |fake| fake.info.is_file = false)
        }),
        ("No changes detected on disk", &|_| {}),
        ("permission denied", &|disk| {
            disk.edit(&path, |fake| {
                fake.fail_read = true;
                fake.info.modified = Some((50, 0));
            })
        }),
        ("", &|disk| {
            disk.put(&path, b"garbage that is not a sprite".to_vec(), 50)
        }),
        ("Linked file has no sprite", &|disk| {
            disk.put(&path, ase(&empty_sprite), 50)
        }),
    ];
    for (index, (expected, fault)) in faults.iter().enumerate() {
        let disk = Disk::default();
        disk.put(&path, ase(&source(2, 40)), 10);
        let mut cache = SourceCache::new();
        let (mut document, layer) = host(3, &path);
        bake(&mut document, layer, &mut cache, &disk);
        let before = document.sprite().clone();
        fault(&disk);
        let refreshed = document
            .refresh_smart_objects(&[layer], sources(&mut cache, &disk), false)
            .unwrap();
        assert!(refreshed.edit.is_none(), "fault {index}");
        assert_eq!(refreshed.failures.len(), 1, "fault {index}");
        assert!(
            message(&refreshed).contains(expected),
            "fault {index}: {}",
            message(&refreshed)
        );
        assert_eq!(document.sprite(), &before, "fault {index}");
    }

    // A file no codec reads.
    let disk = Disk::default();
    let text = root().join("notes.xyz");
    disk.put(&text, b"plain text".to_vec(), 50);
    let (mut document, layer) = host(2, &text);
    let before = document.sprite().clone();
    let refreshed = document
        .refresh_smart_objects(&[layer], sources(&mut SourceCache::new(), &disk), true)
        .unwrap();
    assert_eq!(refreshed.failures.len(), 1);
    assert!(refreshed.edit.is_none());
    assert_eq!(document.sprite(), &before);
}

#[test]
fn smart_object_source_reload_success_updates_only_existing_cels() {
    let disk = Disk::default();
    let folder = root().join("host");
    let path = folder.join("hero.ase");
    disk.put(&path, ase(&source(2, 40)), 10);
    let mut cache = SourceCache::new();
    // Stored at an old absolute location; found beside the host.
    let stored = root().join("moved").join("hero.ase");
    let (mut document, layer) = host(4, &stored);

    // A never-populated object initializes on its first load.
    let refreshed = document
        .refresh_smart_objects(&[layer], in_folder(&mut cache, &disk, &folder), false)
        .unwrap();
    assert!(refreshed.failures.is_empty());
    assert_eq!(populated(&document, layer), [0, 1, 2, 3]);
    assert!(Arc::ptr_eq(
        &cache.cached(&stored).unwrap(),
        &cache.cached(&path).unwrap()
    ));
    document
        .edit_frame(FrameCommand::ClearCel {
            at: CelAddress { frame: 1, layer },
            background_fill: None,
        })
        .unwrap();
    let cleared = document.sprite().clone();

    // A longer, larger source: existing cels show the new frames.
    let mut longer = source(3, 60);
    longer.width = 3;
    disk.put(&path, ase(&longer), 20);
    let refreshed = document
        .refresh_smart_objects(&[layer], in_folder(&mut cache, &disk, &folder), false)
        .unwrap();
    assert!(refreshed.failures.is_empty());
    assert!(refreshed.edit.is_some());
    assert_eq!(populated(&document, layer), [0, 2, 3]);
    for (frame, expected) in [(0, 60), (2, 62), (3, 60)] {
        assert_eq!(red(&document, layer, frame), expected);
    }
    assert_eq!(document.sprite().image(0, layer).unwrap().width(), 3);
    let object = object(&document, layer);
    assert_eq!(object.source_size(), (3, 1));
    let disk_length = disk.info(&path).unwrap().length;
    assert_eq!(
        object.source_stamp(),
        SourceStamp {
            seconds: 20,
            nanos: 0,
            length: disk_length
        }
    );

    // One undo step: undo restores the old pixels and stamp, so the file
    // reads as changed again; redo reapplies the reload.
    let reloaded = document.sprite().clone();
    document.undo().unwrap();
    assert_eq!(document.sprite(), &cleared);
    assert_eq!(
        link_status(object_of(&document, layer), Some(&folder), &disk),
        LinkStatus::Outdated
    );
    document.redo().unwrap();
    assert_eq!(document.sprite(), &reloaded);
}

fn object_of(document: &Document, layer: LayerId) -> &SmartObject {
    object(document, layer)
}

#[test]
fn smart_object_source_refresh_selects_correct_scope() {
    let disk = Disk::default();
    let folder = root().join("work");
    let a = folder.join("a.ase");
    let b = folder.join("b.ase");
    disk.put(&a, ase(&source(1, 40)), 1);
    disk.put(&b, ase(&source(1, 50)), 1);

    let mut first = host_sprite(1);
    let plain = first.layer_id_at(0).unwrap();
    let layer_a = first.add_layer(linked(&a), 0).unwrap();
    let layer_b = first.add_layer(linked(&b), 0).unwrap();
    let mut second = host_sprite(1);
    let layer_c = second.add_layer(linked(Path::new("a.ase")), 0).unwrap();
    let third = host_sprite(1);
    let hosts = [
        HostRef {
            sprite: &first,
            folder: Some(&folder),
        },
        HostRef {
            sprite: &second,
            folder: Some(&folder),
        },
        HostRef {
            sprite: &third,
            folder: None,
        },
    ];
    let targets =
        |active, request: RefreshRequest| refresh_targets(&hosts, active, &request, &disk);
    let every = vec![(0, vec![layer_a, layer_b]), (1, vec![layer_c])];

    assert!(!refresh_available(&hosts[2..]));
    assert!(refresh_available(&hosts));
    let plain_request = RefreshRequest::default();
    assert_eq!(
        targets(Some((0, Some(layer_a))), plain_request),
        [(0, vec![layer_a])]
    );
    assert_eq!(
        targets(Some((0, Some(plain))), plain_request),
        [(0, vec![layer_a, layer_b])]
    );
    assert_eq!(
        targets(Some((0, None)), plain_request),
        [(0, vec![layer_a, layer_b])]
    );
    assert!(targets(Some((2, None)), plain_request).is_empty());
    assert_eq!(targets(None, plain_request), every);
    let all = RefreshRequest {
        all: true,
        ..plain_request
    };
    assert_eq!(targets(Some((0, Some(layer_a))), all), every);
    assert_eq!(
        targets(
            Some((0, Some(layer_a))),
            RefreshRequest {
                force: true,
                ..plain_request
            }
        ),
        [(0, vec![layer_a])]
    );

    // Filenames match the resolved file, not the stored text.
    let dotted = folder.join("x").join("..").join("a.ase");
    for filename in [a.as_path(), Path::new("a.ase"), dotted.as_path()] {
        let request = RefreshRequest {
            all: true,
            filename: Some(filename),
            ..plain_request
        };
        assert_eq!(
            targets(None, request),
            [(0, vec![layer_a]), (1, vec![layer_c])],
            "{filename:?}"
        );
    }
    let request = RefreshRequest {
        filename: Some(&b),
        ..plain_request
    };
    assert_eq!(targets(Some((0, Some(layer_a))), request), []);
    assert_eq!(
        targets(Some((0, Some(plain))), request),
        [(0, vec![layer_b])]
    );
}

#[test]
fn smart_object_source_refresh_reports_actionable_failures() {
    let disk = Disk::default();
    let path = root().join("hero.ase");
    disk.put(&path, ase(&source(1, 40)), 100);
    let mut cache = SourceCache::new();
    let (mut document, layer) = host(2, &path);
    let plain = document.sprite().layer_id_at(0).unwrap();
    bake(&mut document, layer, &mut cache, &disk);
    let refresh = |document: &mut Document, cache: &mut SourceCache, force| {
        document
            .refresh_smart_objects(&[layer], sources(cache, &disk), force)
            .unwrap()
    };

    let refreshed = document
        .refresh_smart_objects(&[plain, layer], sources(&mut cache, &disk), false)
        .unwrap();
    let messages: Vec<_> = refreshed
        .failures
        .iter()
        .map(|(layer, error)| (*layer, error.to_string()))
        .collect();
    assert_eq!(
        messages,
        [
            (plain, "Layer is not a smart object".to_owned()),
            (layer, "No changes detected on disk".to_owned())
        ]
    );

    // Same time and length: only a forced refresh reloads.
    disk.put(&path, ase(&source(1, 41)), 100);
    let reads = disk.reads.get();
    assert_eq!(
        message(&refresh(&mut document, &mut cache, false)),
        "No changes detected on disk"
    );
    assert_eq!(disk.reads.get(), reads);
    assert!(refresh(&mut document, &mut cache, true).edit.is_some());
    assert_eq!(red(&document, layer, 0), 41);
    // A forced refresh of identical content changes nothing.
    assert!(refresh(&mut document, &mut cache, true).edit.is_none());

    // A newer time reloads without force; the stamp follows the disk.
    disk.put(&path, ase(&source(1, 42)), 100);
    disk.edit(&path, |fake| fake.info.modified = Some((100, 5)));
    assert!(refresh(&mut document, &mut cache, false).edit.is_some());
    assert_eq!(red(&document, layer, 0), 42);
    assert_eq!(object(&document, layer).source_stamp().nanos, 5);

    disk.remove(&path);
    assert_eq!(
        message(&refresh(&mut document, &mut cache, true)),
        "Linked file missing on disk"
    );
    assert_eq!(red(&document, layer, 0), 42);
}

#[test]
fn smart_object_missing_source_translation_uses_baked_pixels() {
    let path = root().join("hero.ase");
    let edits: [fn(&mut SmartObject) -> pixelee_core::Result<()>; 2] = [
        |object| {
            let mut transform = object.transform();
            transform.frame.position = (2.0, -1.0);
            object.set_transform(transform)
        },
        |object| {
            object.set_frame_override(
                1,
                Some(FrameTransform {
                    position: (1.5, 0.0),
                    ..Default::default()
                }),
            )
        },
    ];
    for edit in edits {
        // The same move with and without the file gives the same document.
        let mut results = Vec::new();
        for present in [true, false] {
            let disk = Disk::default();
            disk.put(&path, ase(&source(2, 40)), 10);
            let mut cache = SourceCache::new();
            let (mut document, layer) = host(4, &path);
            bake(&mut document, layer, &mut cache, &disk);
            assert_eq!(
                document.sprite().cel(2, layer).unwrap().data,
                CelData::Link(0)
            );
            if !present {
                disk.remove(&path);
                cache.clear();
            }
            document
                .edit_smart_object(layer, sources(&mut cache, &disk), edit)
                .unwrap()
                .unwrap();
            results.push(document.sprite().clone());
        }
        assert_eq!(results[0], results[1]);
    }

    // A rotated object moves where a full render would put it.
    for step in [0.25, 0.5, 0.75, 1.25] {
        let mut positions = Vec::new();
        for present in [true, false] {
            let disk = Disk::default();
            disk.put(&path, ase(&source(1, 40)), 10);
            let mut cache = SourceCache::new();
            let (mut document, layer) = host(1, &path);
            bake(&mut document, layer, &mut cache, &disk);
            document
                .edit_smart_object(layer, sources(&mut cache, &disk), |object| {
                    let mut transform = object.transform();
                    (transform.frame.angle, transform.frame.position) = (30.0, (0.4, 0.1));
                    object.set_transform(transform)
                })
                .unwrap();
            if !present {
                disk.remove(&path);
                cache.clear();
            }
            document
                .edit_smart_object(layer, sources(&mut cache, &disk), |object| {
                    let mut transform = object.transform();
                    transform.frame.position = (0.4 + step, 0.1 + step);
                    object.set_transform(transform)
                })
                .unwrap();
            let cel = document.sprite().cel(0, layer).unwrap();
            positions.push((cel.x, cel.y));
        }
        assert_eq!(positions[0], positions[1], "step {step}");
    }

    // Without the file, rotating or scaling changes nothing.
    let disk = Disk::default();
    disk.put(&path, ase(&source(2, 40)), 10);
    let mut cache = SourceCache::new();
    let (mut document, layer) = host(4, &path);
    bake(&mut document, layer, &mut cache, &disk);
    disk.remove(&path);
    cache.clear();
    let before = document.sprite().clone();
    let refused: [fn(&mut SmartObject) -> pixelee_core::Result<()>; 3] = [
        |object| {
            let mut transform = object.transform();
            transform.frame.angle = 30.0;
            object.set_transform(transform)
        },
        |object| {
            let mut transform = object.transform();
            transform.frame.scale = (2.0, 2.0);
            transform.frame.position = (1.0, 0.0);
            object.set_transform(transform)
        },
        |object| {
            object.set_mapping(TimelineMapping::Fixed);
            Ok(())
        },
    ];
    for edit in refused {
        assert!(
            document
                .edit_smart_object(layer, sources(&mut cache, &disk), edit)
                .is_err()
        );
        assert_eq!(document.sprite(), &before);
    }
}

#[test]
fn smart_object_source_reads_keep_file_bytes_unchanged() {
    let folder = std::env::temp_dir().join(format!("pixelee-o06-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("source.ase");
    std::fs::write(&path, ase(&source(2, 40))).unwrap();
    let snapshot = std::fs::read(&path).unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();

    let mut cache = SourceCache::new();
    let files = NativeFiles;
    let mut sprite = host_sprite(3);
    let layer = sprite
        .add_layer(
            Layer::smart_object("Object", SmartObject::new("source.ase")),
            0,
        )
        .unwrap();
    let mut document = Document::new(Project::new(sprite));
    assert_eq!(
        link_status(object(&document, layer), Some(&folder), &files),
        LinkStatus::Outdated
    );
    let refreshed = document
        .refresh_smart_objects(&[layer], in_folder(&mut cache, &files, &folder), false)
        .unwrap();
    assert!(refreshed.failures.is_empty());
    assert_eq!(
        link_status(object(&document, layer), Some(&folder), &files),
        LinkStatus::Linked
    );
    document
        .edit_smart_object(layer, in_folder(&mut cache, &files, &folder), |object| {
            let mut transform = object.transform();
            transform.frame.angle = 45.0;
            object.set_transform(transform)
        })
        .unwrap();
    document
        .set_color_mode(Depth::Grayscale, Dithering::None)
        .unwrap();
    document
        .refresh_smart_objects(&[layer], in_folder(&mut cache, &files, &folder), true)
        .unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), snapshot);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );
    std::fs::remove_dir_all(&folder).unwrap();
}
