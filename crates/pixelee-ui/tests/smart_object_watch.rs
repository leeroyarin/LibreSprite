// SPDX-License-Identifier: GPL-2.0-only

#![cfg(feature = "desktop")]

use pixelee_codecs::Project;
use pixelee_core::{Cel, Depth, Image, Layer, LayerId, Rgba, SmartObject, Sprite};
use pixelee_editor::Document;
use pixelee_editor::smart_object::{FileInfo, SourceCache, SourceFiles, Sources};
use pixelee_editor::tools::{Brush, Marquee, MoveTool};
use pixelee_ui::smart_object_watch::{Host, INTERVAL, Reloaded, Watcher};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const RED: Rgba = [255, 0, 0, 255];

fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\pixelee"
    } else {
        "/pixelee"
    })
}

/// A file system whose contents and times the test controls.
#[derive(Default)]
struct Disk {
    files: RefCell<HashMap<PathBuf, (Vec<u8>, FileInfo)>>,
    reads: Cell<usize>,
}

impl Disk {
    fn put(&self, path: &Path, bytes: Vec<u8>, modified: (i64, u32)) {
        let info = FileInfo {
            is_file: true,
            length: bytes.len() as u64,
            modified: Some(modified),
        };
        self.files
            .borrow_mut()
            .insert(path.to_path_buf(), (bytes, info));
    }

    /// Writes a one-frame source whose pixel has red `red`.
    fn source(&self, path: &Path, red: u8, modified: (i64, u32)) {
        let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
        let layer = sprite.layer_id_at(0).unwrap();
        let pixel = Image::from_bytes(1, 1, Depth::Rgba, vec![red, 0, 0, 255]).unwrap();
        sprite.set_cel(0, layer, Cel::image(pixel)).unwrap();
        let bytes = Project::new(sprite).to_bytes("ase").unwrap().primary;
        self.put(path, bytes, modified);
    }

    fn remove(&self, path: &Path) {
        self.files.borrow_mut().remove(path);
    }
}

impl SourceFiles for Disk {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        self.files.borrow().get(path).map(|(_, info)| *info)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.reads.set(self.reads.get() + 1);
        let files = self.files.borrow();
        Ok(files.get(path).ok_or(io::ErrorKind::NotFound)?.0.clone())
    }
}

struct Scene {
    document: Document,
    plain: LayerId,
    objects: Vec<LayerId>,
}

/// A host with a painted plain layer and one Smart Object per path, each
/// rendered from the disk as it is now.
fn scene(paths: &[&Path], cache: &mut SourceCache, disk: &Disk) -> Scene {
    let mut sprite = Sprite::blank(2, 1, Depth::Rgba).unwrap();
    let plain = sprite.layer_id_at(0).unwrap();
    let objects: Vec<LayerId> = paths
        .iter()
        .map(|path| {
            let object = SmartObject::new(path.to_string_lossy());
            sprite
                .add_layer(Layer::smart_object("Object", object), 0)
                .unwrap()
        })
        .collect();
    let mut document = Document::new(Project::new(sprite));
    let sources = Sources {
        cache,
        files: disk,
        host_folder: None,
    };
    let refreshed = document
        .refresh_smart_objects(&objects, sources, true)
        .unwrap();
    assert!(refreshed.failures.is_empty(), "{:?}", refreshed.failures);
    document.set_layer(plain);
    let mut pencil = Brush::pencil();
    document.press(&mut pencil, (0, 0), RED).unwrap();
    document.release(&mut pencil, RED).unwrap();
    Scene {
        document,
        plain,
        objects,
    }
}

fn red(document: &Document, layer: LayerId) -> u8 {
    document
        .sprite()
        .image(0, layer)
        .unwrap()
        .pixel(0, 0)
        .unwrap()[0]
}

fn host<'a>(id: usize, document: &'a mut Document) -> Host<'a> {
    Host {
        id,
        document,
        path: None,
        held: false,
    }
}

fn ids(reloaded: &[Reloaded]) -> Vec<usize> {
    reloaded.iter().map(|reloaded| reloaded.id).collect()
}

#[test]
fn smart_object_watcher_runs_only_for_tracked_documents() {
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let a = root().join("a.ase");
    disk.source(&a, 10, (100, 0));
    let mut linked = scene(&[&a], &mut cache, &disk);
    let object = linked.objects[0];
    let mut plain = Document::new(Project::new(Sprite::blank(2, 1, Depth::Rgba).unwrap()));
    disk.source(&a, 20, (200, 0));

    let mut watcher = Watcher::new();
    let t0 = Instant::now();
    let check = |watcher: &mut Watcher,
                 linked: &mut Document,
                 plain: &mut Document,
                 cache: &mut SourceCache,
                 now: Option<Instant>| {
        let mut hosts = [host(1, linked), host(2, plain)];
        match now {
            Some(now) => watcher.tick(now, &mut hosts, cache, &disk),
            None => watcher.site_changed(&mut hosts, cache, &disk),
        }
    };

    // Nothing is tracked: the timer stays stopped and a site change finds
    // nothing to check, although the source changed.
    for now in [Some(t0), Some(t0 + INTERVAL), None] {
        assert!(
            check(
                &mut watcher,
                &mut linked.document,
                &mut plain,
                &mut cache,
                now
            )
            .is_empty()
        );
        assert_eq!(watcher.deadline(), None);
    }
    // A tracked document without Smart Objects does not start it either.
    watcher.track(2);
    assert!(watcher.is_tracked(2) && !watcher.is_tracked(1));
    assert!(
        check(
            &mut watcher,
            &mut linked.document,
            &mut plain,
            &mut cache,
            Some(t0)
        )
        .is_empty()
    );
    assert_eq!(watcher.deadline(), None);
    assert_eq!(red(&linked.document, object), 10);

    // Tracking the host starts the timer; the first check waits a full
    // interval.
    watcher.track(1);
    assert!(
        check(
            &mut watcher,
            &mut linked.document,
            &mut plain,
            &mut cache,
            Some(t0)
        )
        .is_empty()
    );
    assert_eq!(watcher.deadline(), Some(t0 + INTERVAL));
    let early = t0 + INTERVAL - Duration::from_millis(1);
    assert!(
        check(
            &mut watcher,
            &mut linked.document,
            &mut plain,
            &mut cache,
            Some(early)
        )
        .is_empty()
    );
    assert_eq!(red(&linked.document, object), 10);
    let reloaded = check(
        &mut watcher,
        &mut linked.document,
        &mut plain,
        &mut cache,
        Some(t0 + INTERVAL),
    );
    assert_eq!(ids(&reloaded), [1]);
    assert_eq!(red(&linked.document, object), 20);
    assert_eq!(watcher.deadline(), Some(t0 + INTERVAL * 2));

    // A site change checks at once and leaves the timer alone.
    disk.source(&a, 30, (300, 0));
    let reloaded = check(
        &mut watcher,
        &mut linked.document,
        &mut plain,
        &mut cache,
        None,
    );
    assert_eq!(ids(&reloaded), [1]);
    assert_eq!(red(&linked.document, object), 30);
    assert_eq!(watcher.deadline(), Some(t0 + INTERVAL * 2));

    // Closing the host stops the timer and its checks.
    watcher.untrack(1);
    disk.source(&a, 40, (400, 0));
    let late = t0 + INTERVAL * 5;
    assert!(
        check(
            &mut watcher,
            &mut linked.document,
            &mut plain,
            &mut cache,
            Some(late)
        )
        .is_empty()
    );
    assert_eq!(watcher.deadline(), None);
    assert!(
        check(
            &mut watcher,
            &mut linked.document,
            &mut plain,
            &mut cache,
            None
        )
        .is_empty()
    );
    assert_eq!(red(&linked.document, object), 30);

    // Tracking it again, as after placing or converting, restarts it.
    watcher.track(1);
    assert!(
        check(
            &mut watcher,
            &mut linked.document,
            &mut plain,
            &mut cache,
            Some(late)
        )
        .is_empty()
    );
    assert_eq!(watcher.deadline(), Some(late + INTERVAL));
    let reloaded = check(
        &mut watcher,
        &mut linked.document,
        &mut plain,
        &mut cache,
        Some(late + INTERVAL * 3),
    );
    assert_eq!(ids(&reloaded), [1]);
    assert_eq!(red(&linked.document, object), 40);
    assert_eq!(watcher.deadline(), Some(late + INTERVAL * 4));
}

/// A way to keep a document busy, and the step that ends it.
type Busy = (&'static str, fn(&mut Scene), fn(&mut Scene));

#[test]
fn smart_object_watcher_defers_during_active_gestures_or_lock() {
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let a = root().join("a.ase");
    let b = root().join("b.ase");
    disk.source(&a, 10, (100, 0));
    disk.source(&b, 50, (100, 0));

    let conditions: [Busy; 5] = [
        (
            "drawing",
            |scene| {
                let mut pencil = Brush::pencil();
                scene.document.press(&mut pencil, (1, 0), RED).unwrap();
            },
            |scene| {
                let mut pencil = Brush::pencil();
                scene.document.release(&mut pencil, RED).unwrap();
            },
        ),
        (
            "move cel",
            |scene| {
                let mut tool = MoveTool::default();
                scene.document.press(&mut tool, (0, 0), RED).unwrap();
                scene.document.drag(&mut tool, (1, 0), RED).unwrap();
            },
            |scene| {
                let mut tool = MoveTool::default();
                scene.document.release(&mut tool, RED).unwrap();
            },
        ),
        (
            "moving pixels",
            |scene| {
                let mut marquee = Marquee::rectangle();
                scene.document.press(&mut marquee, (0, 0), [0; 4]).unwrap();
                scene.document.drag(&mut marquee, (1, 0), [0; 4]).unwrap();
                scene.document.release(&mut marquee, [0; 4]).unwrap();
                scene.document.move_selection_content(1, 0, false).unwrap();
                assert!(scene.document.moving_pixels());
            },
            |scene| {
                assert!(scene.document.drop_pixels());
            },
        ),
        (
            "control drag",
            |scene| scene.document.begin_control(),
            |scene| scene.document.end_control(),
        ),
        ("held", |_| {}, |_| {}),
    ];
    let mut watcher = Watcher::new();
    watcher.track(1);
    watcher.track(2);
    for (name, start, end) in conditions {
        let mut busy = scene(&[&a], &mut cache, &disk);
        let mut free = scene(&[&a], &mut cache, &disk);
        let object = busy.objects[0];
        disk.source(&a, 20, (200, 0));
        start(&mut busy);
        let held = name == "held";
        assert_eq!(busy.document.gesture_open(), !held, "{name}");
        let plain = busy.document.sprite().clone();

        // Each pane of the busy document shares its gesture; the free
        // document still reloads.
        let mut hosts = [
            Host {
                held,
                ..host(1, &mut busy.document)
            },
            host(2, &mut free.document),
        ];
        let reloaded = watcher.site_changed(&mut hosts, &mut cache, &disk);
        assert_eq!(ids(&reloaded), [2], "{name}");
        assert_eq!(red(&free.document, free.objects[0]), 20, "{name}");
        assert_eq!(busy.document.sprite(), &plain, "{name}");
        assert_eq!(busy.document.gesture_open(), !held, "{name}: left open");

        // Once the condition clears, the next check retries.
        end(&mut busy);
        assert!(!busy.document.gesture_open(), "{name}");
        let reloaded = watcher.site_changed(&mut [host(1, &mut busy.document)], &mut cache, &disk);
        assert_eq!(ids(&reloaded), [1], "{name}");
        assert_eq!(red(&busy.document, object), 20, "{name}");
        assert_eq!(busy.document.layer(), Some(busy.plain), "{name}");
        disk.source(&a, 10, (100, 0));
    }

    // A Smart Object linked to its own host's file is skipped; another one
    // in the same document still reloads.
    let mut own = scene(&[&a, &b], &mut cache, &disk);
    let (first, second) = (own.objects[0], own.objects[1]);
    disk.source(&a, 20, (200, 0));
    disk.source(&b, 60, (200, 0));
    for expected in [vec![1], vec![]] {
        let mut hosts = [Host {
            path: Some(&a),
            ..host(1, &mut own.document)
        }];
        let reloaded = watcher.site_changed(&mut hosts, &mut cache, &disk);
        assert_eq!(ids(&reloaded), expected);
        assert_eq!(red(&own.document, first), 10);
        assert_eq!(red(&own.document, second), 60);
    }

    // Saved elsewhere, the host reloads that layer too.
    let elsewhere = root().join("host.ase");
    let mut hosts = [Host {
        path: Some(&elsewhere),
        ..host(1, &mut own.document)
    }];
    let reloaded = watcher.site_changed(&mut hosts, &mut cache, &disk);
    assert_eq!(ids(&reloaded), [1]);
    assert_eq!(red(&own.document, first), 20);
}

#[test]
fn smart_object_watcher_reloads_outdated_sources_and_requests_redraw() {
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let a = root().join("a.ase");
    let b = root().join("b.ase");
    disk.source(&a, 10, (100, 0));
    disk.source(&b, 50, (100, 0));
    let mut linked = scene(&[&a, &b], &mut cache, &disk);
    let (first, second) = (linked.objects[0], linked.objects[1]);
    let mut other = scene(&[&b], &mut cache, &disk);
    let mut watcher = Watcher::new();
    watcher.track(1);
    watcher.track(2);
    let mut check = |linked: &mut Document, other: &mut Document, cache: &mut SourceCache| {
        let mut hosts = [host(1, linked), host(2, other)];
        watcher.site_changed(&mut hosts, cache, &disk)
    };

    // Equal stamps: no file is read and nothing is redrawn.
    let before = linked.document.sprite().clone();
    let reads = disk.reads.get();
    assert!(check(&mut linked.document, &mut other.document, &mut cache).is_empty());
    assert_eq!(linked.document.sprite(), &before);
    assert_eq!(disk.reads.get(), reads);

    // One changed file reloads only the hosts that use it, once each, as
    // one undo step that updates the visible pixels.
    disk.source(&a, 20, (200, 0));
    let reloaded = check(&mut linked.document, &mut other.document, &mut cache);
    assert_eq!(ids(&reloaded), [1]);
    assert_eq!(red(&linked.document, first), 20);
    assert_eq!(red(&linked.document, second), 50);
    assert!(check(&mut linked.document, &mut other.document, &mut cache).is_empty());
    assert!(linked.document.undo().is_some());
    assert_eq!(red(&linked.document, first), 10);
    assert!(linked.document.redo().is_some());
    assert_eq!(red(&linked.document, first), 20);

    // A change within the same second is caught by the nanoseconds.
    disk.source(&a, 30, (200, 1));
    assert_eq!(
        ids(&check(
            &mut linked.document,
            &mut other.document,
            &mut cache
        )),
        [1]
    );
    assert_eq!(red(&linked.document, first), 30);

    // A file both hosts use redraws both.
    disk.source(&b, 60, (300, 0));
    let reloaded = check(&mut linked.document, &mut other.document, &mut cache);
    assert_eq!(ids(&reloaded), [1, 2]);
    assert_eq!(red(&linked.document, second), 60);
    assert_eq!(red(&other.document, other.objects[0]), 60);

    // A corrupt or missing file fails to reload: no redraw, the cels stay,
    // and a later good file reloads.
    let before = linked.document.sprite().clone();
    disk.put(&a, b"not a sprite".to_vec(), (400, 0));
    assert!(check(&mut linked.document, &mut other.document, &mut cache).is_empty());
    disk.remove(&a);
    assert!(check(&mut linked.document, &mut other.document, &mut cache).is_empty());
    assert_eq!(linked.document.sprite(), &before);
    disk.source(&a, 70, (500, 0));
    assert_eq!(
        ids(&check(
            &mut linked.document,
            &mut other.document,
            &mut cache
        )),
        [1]
    );
    assert_eq!(red(&linked.document, first), 70);

    // A source that moved next to the saved host is found in its folder.
    let moved = root().join("old").join("c.ase");
    disk.source(&moved, 10, (100, 0));
    let mut beside = scene(&[&moved], &mut cache, &disk);
    disk.remove(&moved);
    disk.source(&root().join("c.ase"), 80, (600, 0));
    watcher.track(3);
    let unsaved = watcher.site_changed(&mut [host(3, &mut beside.document)], &mut cache, &disk);
    assert!(unsaved.is_empty());
    let path = root().join("host.ase");
    let mut hosts = [Host {
        path: Some(&path),
        ..host(3, &mut beside.document)
    }];
    assert_eq!(
        ids(&watcher.site_changed(&mut hosts, &mut cache, &disk)),
        [3]
    );
    assert_eq!(red(&beside.document, beside.objects[0]), 80);
}
