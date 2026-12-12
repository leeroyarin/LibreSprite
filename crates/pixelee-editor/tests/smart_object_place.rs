// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Depth, Image, Layer, LayerId, Sprite};
use pixelee_editor::Document;
use pixelee_editor::commands::smart_object::{Place, SOURCE_EXTENSIONS, dialog_folder};
use pixelee_editor::smart_object::{
    FileInfo, LinkStatus, SourceCache, SourceFiles, Sources, link_status,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\art" } else { "/art" })
}

/// Files the test puts on a fake disk.
#[derive(Default)]
struct Disk {
    files: RefCell<HashMap<PathBuf, Vec<u8>>>,
}

impl Disk {
    fn put(&self, path: impl AsRef<Path>, bytes: Vec<u8>) {
        self.files
            .borrow_mut()
            .insert(path.as_ref().to_path_buf(), bytes);
    }
}

impl SourceFiles for Disk {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        self.files.borrow().get(path).map(|bytes| FileInfo {
            is_file: true,
            length: bytes.len() as u64,
            modified: Some((10, 0)),
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let files = self.files.borrow();
        Ok(files.get(path).ok_or(io::ErrorKind::NotFound)?.clone())
    }
}

/// A `width` by `height` source whose frame `f` is filled with red `10 + f`.
fn source(width: u16, height: u16, frames: u16) -> Vec<u8> {
    let mut sprite = Sprite::blank(width, height, Depth::Rgba).unwrap();
    let layer = sprite.layer_id_at(0).unwrap();
    for frame in 0..frames {
        if frame > 0 {
            sprite.append_frame(100).unwrap();
        }
        let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
        image.fill_pixel(&[10 + frame as u8, 0, 0, 255]);
        sprite
            .set_cel(frame, layer, pixelee_core::Cel::image(image))
            .unwrap();
    }
    Project::new(sprite).to_bytes("ase").unwrap().primary
}

fn host(width: u16, height: u16, depth: Depth, frames: u16) -> Sprite {
    let mut sprite = Sprite::blank(width, height, depth).unwrap();
    for _ in 1..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite
}

fn sources<'a>(cache: &'a mut SourceCache, disk: &'a Disk, folder: &'a Path) -> Sources<'a> {
    Sources {
        cache,
        files: disk,
        host_folder: Some(folder),
    }
}

fn place(filename: &str) -> Place<'_> {
    Place {
        filename,
        ..Place::default()
    }
}

fn position(document: &Document, layer: LayerId) -> (f64, f64) {
    let layer = document.sprite().layer(layer).unwrap();
    layer
        .smart_object_data()
        .unwrap()
        .transform()
        .frame
        .position
}

fn message(error: pixelee_codecs::Error) -> String {
    error.to_string()
}

#[test]
fn smart_object_place_dialog_and_parameters_choose_expected_defaults() {
    // The dialog lists ASE files and opens in the host's folder.
    assert_eq!(SOURCE_EXTENSIONS, ["ase", "aseprite"]);
    assert_eq!(dialog_folder(Some(&root().join("host.ase"))), Some(root()));
    assert_eq!(dialog_folder(Some(Path::new("host.ase"))), None);
    assert_eq!(dialog_folder(None), None);

    let disk = Disk::default();
    disk.put(root().join("hero.aseprite"), source(4, 3, 1));
    disk.put(root().join("wide.ase"), source(10, 1, 1));
    let folder = root();
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(host(9, 7, Depth::Rgba, 2)));

    // The name defaults to the file title, and the position centres the
    // source with integer division.
    let placed = document
        .place_smart_object(place("hero.aseprite"), sources(&mut cache, &disk, &folder))
        .unwrap();
    let (hero, path) = placed.layers[0].clone();
    assert_eq!(path, root().join("hero.aseprite"));
    assert_eq!(document.sprite().layer(hero).unwrap().name(), "hero");
    assert_eq!(position(&document, hero), (2.0, 2.0));
    let object = document
        .sprite()
        .layer(hero)
        .unwrap()
        .smart_object_data()
        .unwrap();
    assert_eq!(
        link_status(object, Some(&folder), &disk),
        LinkStatus::Linked
    );
    let cel = document.sprite().cel(0, hero).unwrap();
    assert_eq!((cel.x, cel.y), (2, 2));

    // A source wider than the host centres to a negative position.
    let placed = document
        .place_smart_object(place("wide.ase"), sources(&mut cache, &disk, &folder))
        .unwrap();
    assert_eq!(position(&document, placed.layers[0].0), (-1.0, 3.0));

    // An explicit name and position win, and an absolute path works without
    // a dialog.
    let filename = root().join("hero.aseprite").to_string_lossy().into_owned();
    let placed = document
        .place_smart_object(
            Place {
                filename: &filename,
                name: Some("Knight".to_owned()),
                position: Some((-3, 5)),
                ..Place::default()
            },
            sources(&mut cache, &disk, &folder),
        )
        .unwrap();
    let knight = placed.layers[0].0;
    assert_eq!(document.sprite().layer(knight).unwrap().name(), "Knight");
    assert_eq!(position(&document, knight), (-3.0, 5.0));
    // Without an active layer the new layer goes on top.
    assert_eq!(document.sprite().layers().last().unwrap().id(), knight);
}

#[test]
fn smart_object_place_rejects_missing_self_and_corrupt_sources() {
    let disk = Disk::default();
    let folder = root();
    let host_path = root().join("host.aseprite");
    disk.put(&host_path, source(2, 2, 1));
    disk.put(root().join("empty.ase"), Vec::new());
    disk.put(root().join("broken.ase"), vec![1, 2, 3, 4, 5, 6]);
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(host(4, 4, Depth::Rgba, 1)));
    let before = document.sprite().clone();
    let mut refuse = |document: &mut Document, place: Place| {
        let error = document
            .place_smart_object(place, sources(&mut cache, &disk, &folder))
            .unwrap_err();
        assert_eq!(document.sprite(), &before);
        assert!(document.undo().is_none());
        message(error)
    };

    assert_eq!(
        refuse(&mut document, place("missing.ase")),
        "PlaceSmartObject: File not found: missing.ase"
    );

    // The host itself, named the same way or an equivalent way.
    let same = host_path.to_string_lossy().into_owned();
    let dotted = root()
        .join("sub")
        .join("..")
        .join(".")
        .join("host.aseprite")
        .to_string_lossy()
        .into_owned();
    let mut equivalents = vec![same, dotted, "./host.aseprite".to_owned()];
    if cfg!(windows) {
        // Windows file names ignore case; the fake disk does not.
        disk.put(r"c:\ART\HOST.aseprite", source(2, 2, 1));
        equivalents.push(r"c:\ART\HOST.aseprite".to_owned());
        equivalents.push("C:/art/host.aseprite".to_owned());
    }
    for filename in &equivalents {
        assert_eq!(
            refuse(
                &mut document,
                Place {
                    filename,
                    host_path: Some(&host_path),
                    ..Place::default()
                }
            ),
            "PlaceSmartObject: Cannot place document into itself",
            "{filename}"
        );
    }

    // The host path itself may be written another way.
    let roundabout = root().join("x").join("..").join("host.aseprite");
    assert_eq!(
        refuse(
            &mut document,
            Place {
                filename: "host.aseprite",
                host_path: Some(&roundabout),
                ..Place::default()
            }
        ),
        "PlaceSmartObject: Cannot place document into itself"
    );

    for name in ["empty.ase", "broken.ase"] {
        assert_eq!(
            refuse(&mut document, place(name)),
            format!(
                "PlaceSmartObject: Failed to load file: {}",
                root().join(name).display()
            )
        );
    }
    // A cancelled dialog never calls the command, so nothing changes.

    // The full path is tried before the path as written.
    disk.put(root().join("both.ase"), source(3, 1, 1));
    disk.put("both.ase", source(5, 1, 1));
    let placed = document
        .place_smart_object(place("both.ase"), sources(&mut cache, &disk, &folder))
        .unwrap();
    assert_eq!(placed.layers[0].1, root().join("both.ase"));
    // Without it, the path as written is used.
    disk.put("loose.ase", source(5, 1, 1));
    let placed = document
        .place_smart_object(place("loose.ase"), sources(&mut cache, &disk, &folder))
        .unwrap();
    assert_eq!(placed.layers[0].1, PathBuf::from("loose.ase"));
    let layer = document.sprite().layer(placed.layers[0].0).unwrap();
    assert_eq!(layer.smart_object_data().unwrap().source_size(), (5, 1));
}

#[test]
fn smart_object_place_inserts_above_active_in_same_group() {
    let disk = Disk::default();
    disk.put(root().join("hero.ase"), source(2, 2, 2));
    let folder = root();
    let mut cache = SourceCache::new();
    let mut sprite = Sprite::empty(4, 4, Depth::Grayscale).unwrap();
    for _ in 0..3 {
        sprite.append_frame(100).unwrap();
    }
    sprite.add_layer(Layer::image("Bottom"), 0).unwrap();
    sprite.add_layer(Layer::group("G"), 0).unwrap();
    let a = sprite.add_layer(Layer::image("A"), 1).unwrap();
    let b = sprite.add_layer(Layer::image("B"), 1).unwrap();
    let mut document = Document::new(Project::new(sprite));
    let before = document.sprite().clone();

    let placed = document
        .place_smart_object(
            Place {
                filename: "hero.ase",
                above: Some(a),
                ..Place::default()
            },
            sources(&mut cache, &disk, &folder),
        )
        .unwrap();
    assert_eq!(placed.layers.len(), 1);
    let (layer, path) = &placed.layers[0];
    // The frontend makes this layer active and watches this file.
    assert_eq!(path, &root().join("hero.ase"));
    let order: Vec<_> = document
        .sprite()
        .layers()
        .iter()
        .map(|layer| (layer.name().to_owned(), layer.level()))
        .collect();
    let names = ["Bottom", "G", "A", "hero", "B"];
    let levels = [0, 0, 1, 1, 1];
    assert_eq!(
        order,
        names
            .iter()
            .zip(levels)
            .map(|(name, level)| (name.to_string(), level))
            .collect::<Vec<_>>()
    );
    assert_eq!(document.sprite().layers()[4].id(), b);
    // Every host frame gets a cel in the host's colour mode, looping the
    // two source frames.
    for frame in 0..3 {
        let image = document.sprite().image(frame, *layer).unwrap();
        assert_eq!(image.depth(), Depth::Grayscale);
    }
    let after = document.sprite().clone();
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &before);
    assert!(document.undo().is_none());
    assert!(document.redo().is_some());
    assert_eq!(document.sprite(), &after);
}
