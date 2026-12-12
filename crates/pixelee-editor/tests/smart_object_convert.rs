// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::smart_object::{FrameTransform, TimelineMapping};
use pixelee_core::{
    BlendMode, Cel, CelData, Depth, Image, Layer, LayerFlag, LayerId, PaletteEntry, PixelRatio,
    SmartObject, Sprite, SpriteGrid, Tag, TagDirection, UserData,
};
use pixelee_editor::Document;
use pixelee_editor::commands::frame::{CelAddress, FrameCommand};
use pixelee_editor::commands::smart_object::{
    ConvertTarget, dialog_folder, headless_source_path, sanitize_file_name, separate_folder,
    source_file_path, suggested_source_name,
};
use pixelee_editor::smart_object::{
    FileInfo, LinkStatus, NativeFiles, SourceCache, SourceFiles, Sources, link_status,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(if cfg!(windows) { r"C:\art" } else { "/art" })
}

/// A fake disk that records writes and can refuse them.
#[derive(Default)]
struct Disk {
    files: RefCell<HashMap<PathBuf, (Vec<u8>, i64)>>,
    clock: Cell<i64>,
    full: Cell<bool>,
}

impl Disk {
    fn put(&self, path: impl AsRef<Path>, bytes: Vec<u8>) {
        self.clock.set(self.clock.get() + 1);
        self.files
            .borrow_mut()
            .insert(path.as_ref().to_path_buf(), (bytes, self.clock.get()));
    }

    fn bytes(&self, path: impl AsRef<Path>) -> Option<Vec<u8>> {
        self.files
            .borrow()
            .get(path.as_ref())
            .map(|(bytes, _)| bytes.clone())
    }

    fn sprite(&self, path: impl AsRef<Path>) -> Sprite {
        let extension = path.as_ref().extension().unwrap().to_str().unwrap();
        Project::from_bytes(extension, self.bytes(&path).unwrap())
            .unwrap()
            .sprite
    }

    fn names(&self) -> Vec<PathBuf> {
        let mut names: Vec<_> = self.files.borrow().keys().cloned().collect();
        names.sort();
        names
    }
}

impl SourceFiles for Disk {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        self.files.borrow().get(path).map(|(bytes, time)| FileInfo {
            is_file: true,
            length: bytes.len() as u64,
            modified: Some((*time, 0)),
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.bytes(path).ok_or(io::ErrorKind::NotFound.into())
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.full.get() {
            return Err(io::Error::other("disk is full"));
        }
        self.put(path, bytes.to_vec());
        Ok(())
    }
}

fn sources<'a>(cache: &'a mut SourceCache, files: &'a dyn SourceFiles) -> Sources<'a> {
    Sources {
        cache,
        files,
        host_folder: None,
    }
}

fn solid(width: u16, height: u16, rgba: [u8; 4]) -> Image {
    let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&rgba);
    image
}

fn placed(image: Image, x: i16, y: i16) -> Cel {
    let mut cel = Cel::image(image);
    (cel.x, cel.y) = (x, y);
    cel
}

fn note(text: &str) -> UserData {
    UserData::with_text(text)
}

fn find(sprite: &Sprite, name: &str) -> LayerId {
    sprite
        .layers()
        .iter()
        .find(|layer| layer.name() == name)
        .unwrap_or_else(|| panic!("no layer {name}"))
        .id()
}

fn tree(sprite: &Sprite) -> Vec<(String, u16)> {
    sprite
        .layers()
        .iter()
        .map(|layer| (layer.name().to_owned(), layer.level()))
        .collect()
}

fn names(items: &[(&str, u16)]) -> Vec<(String, u16)> {
    items
        .iter()
        .map(|(name, level)| (name.to_string(), *level))
        .collect()
}

/// A 6x4 host with three frames of different durations, a palette, a tag,
/// sprite user data and these layers, bottom to top: Background, a hidden
/// and locked Ink with style, user data and a linked cel, Group A with
/// Child, a reference layer and a Smart Object.
fn scene() -> Sprite {
    let mut sprite = Sprite::empty(6, 4, Depth::Rgba).unwrap();
    for duration in [100, 150, 200] {
        sprite.append_frame(duration).unwrap();
    }
    sprite.user_data = note("sprite note");
    sprite.set_pixel_ratio(PixelRatio::new(2, 1).unwrap());
    sprite.set_grid(SpriteGrid::new(1, 1, 4, 4));
    sprite.palettes.insert(
        0,
        vec![PaletteEntry {
            color: [9, 8, 7, 255],
            name: Some("Rust".to_owned()),
        }],
    );
    sprite
        .add_tag(Tag::new("Walk", 0, 2, TagDirection::PingPong, 2, [1, 2, 3]).unwrap())
        .unwrap();
    let mut background = Layer::image("Background");
    background.set_flag(LayerFlag::Background, true);
    background.set_flag(LayerFlag::LockMovement, true);
    let background = sprite.add_layer(background, 0).unwrap();
    let mut ink = Layer::image("Ink");
    ink.set_visible(false);
    ink.set_flag(LayerFlag::Editable, false);
    ink.set_blend(BlendMode::Multiply);
    ink.set_opacity(128);
    ink.set_user_data(note("ink note"));
    let ink = sprite.add_layer(ink, 0).unwrap();
    sprite.add_layer(Layer::group("Group A"), 0).unwrap();
    let child = sprite.add_layer(Layer::image("Child"), 1).unwrap();
    let mut reference = Layer::image("Ref");
    reference.set_flag(LayerFlag::Reference, true);
    sprite.add_layer(reference, 0).unwrap();
    let linked = SmartObject::new(root().join("linked.ase").to_string_lossy());
    sprite
        .add_layer(Layer::smart_object("Linked", linked), 0)
        .unwrap();
    for frame in 0..3 {
        sprite
            .set_cel(frame, background, Cel::image(solid(6, 4, [0, 0, 50, 255])))
            .unwrap();
        sprite
            .set_cel(frame, child, placed(solid(1, 1, [0, 90, 0, 255]), 4, 3))
            .unwrap();
    }
    sprite
        .set_cel(0, ink, placed(solid(2, 2, [200, 0, 0, 255]), 1, 1))
        .unwrap();
    let mut link = placed(solid(1, 1, [0; 4]), 1, 1);
    link.data = CelData::Link(0);
    sprite.set_cel(1, ink, link).unwrap();
    sprite
        .set_cel(2, ink, placed(solid(1, 2, [210, 0, 0, 255]), 2, 0))
        .unwrap();
    sprite
}

#[test]
fn smart_object_convert_dispatches_supported_aliases() {
    use ConvertTarget::{Group, SeparateSmartObjects, SmartObject as ToSmart};
    for (to, target) in [
        ("smartobject", Some(ToSmart)),
        ("smart_object", Some(ToSmart)),
        ("separatesmartobjects", Some(SeparateSmartObjects)),
        ("separate_smart_objects", Some(SeparateSmartObjects)),
        ("group", Some(Group)),
        ("Group", None),
        ("smart object", None),
        ("background", None),
        ("", None),
    ] {
        assert_eq!(ConvertTarget::parse(to), target, "{to}");
    }

    let sprite = scene();
    let [background, ink, child, reference, linked] =
        ["Background", "Ink", "Child", "Ref", "Linked"].map(|name| find(&sprite, name));
    // Hidden or locked single layers are allowed; Smart Objects and
    // reference layers are not, and a range of several layers always is.
    for (target, layers, expected) in [
        (ToSmart, vec![ink], true),
        (ToSmart, vec![background], true),
        (ToSmart, vec![reference], false),
        (ToSmart, vec![linked], false),
        (ToSmart, vec![reference, linked], true),
        (ToSmart, vec![], false),
        (SeparateSmartObjects, vec![ink], false),
        (SeparateSmartObjects, vec![ink, child], true),
        (Group, vec![linked], true),
        (Group, vec![ink], false),
        (Group, vec![ink, background], true),
    ] {
        assert_eq!(
            target.available(&sprite, &layers),
            expected,
            "{target:?} {layers:?}"
        );
    }

    // Disabled commands refuse.
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(sprite.clone()));
    let path = root().join("refused.ase");
    let error = document
        .convert_to_smart_object(&[reference], &path, sources(&mut cache, &disk))
        .unwrap_err();
    assert_eq!(error.to_string(), "Cannot convert to smart object");
    let error = document
        .separate_smart_objects(&[ink], &root(), sources(&mut cache, &disk))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Cannot convert to separate smart objects"
    );
    assert!(disk.names().is_empty());
    let error = document
        .convert_to_group(&[ink], sources(&mut cache, &disk))
        .unwrap_err();
    assert_eq!(error.to_string(), "Cannot convert to group");
    assert_eq!(document.sprite(), &sprite);

    // Group on several layers puts them in a new group named "Group" above
    // the top one, in their order.
    let (edit, group) = document
        .convert_to_group(&[child, ink], sources(&mut cache, &disk))
        .unwrap();
    assert!(edit.is_some());
    assert_eq!(document.sprite().layer(group).unwrap().name(), "Group");
    assert_eq!(
        tree(document.sprite()),
        names(&[
            ("Background", 0),
            ("Group A", 0),
            ("Group", 1),
            ("Ink", 2),
            ("Child", 2),
            ("Ref", 0),
            ("Linked", 0),
        ])
    );
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &sprite);
}

#[test]
fn smart_object_convert_copies_source_document_and_layer_data() {
    let sprite = scene();
    let [background, ink, group, child] =
        ["Background", "Ink", "Group A", "Child"].map(|name| find(&sprite, name));
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(sprite.clone()));
    let path = root().join("out.aseprite");
    document
        .convert_to_smart_object(
            &[group, child, ink, background],
            &path,
            sources(&mut cache, &disk),
        )
        .unwrap();

    // A selected child of a selected group comes once, with the group.
    let source = disk.sprite(&path);
    assert_eq!(
        (source.width, source.height, source.depth),
        (6, 4, Depth::Rgba)
    );
    assert_eq!(
        (source.pixel_ratio(), source.grid()),
        (PixelRatio::new(2, 1).unwrap(), SpriteGrid::new(1, 1, 4, 4))
    );
    assert_eq!(source.palette(0), sprite.palette(0));
    assert_eq!(source.user_data, sprite.user_data);
    let durations: Vec<_> = source
        .frames()
        .iter()
        .map(|frame| frame.duration())
        .collect();
    assert_eq!(durations, [100, 150, 200]);
    // The user chose to copy the tags (open question 14).
    assert_eq!(source.tags(), sprite.tags());
    assert_eq!(
        tree(&source),
        names(&[("Background", 0), ("Ink", 0), ("Group A", 0), ("Child", 1)])
    );
    for name in ["Background", "Ink", "Group A", "Child"] {
        let (copy, original) = (
            source.layer(find(&source, name)).unwrap(),
            sprite.layer(find(&sprite, name)).unwrap(),
        );
        assert_eq!(copy.flags(), original.flags(), "{name}");
        assert_eq!(copy.blend(), original.blend(), "{name}");
        assert_eq!(copy.opacity(), original.opacity(), "{name}");
        assert_eq!(copy.user_data(), original.user_data(), "{name}");
        if copy.is_group() {
            continue;
        }
        for frame in 0..3 {
            assert_eq!(
                source.cel(frame, copy.id()),
                sprite.cel(frame, original.id()),
                "{name} {frame}"
            );
        }
    }
    assert!(matches!(
        source.cel(1, find(&source, "Ink")).unwrap().data,
        CelData::Link(0)
    ));

    // So does a selected grandchild.
    let mut nested = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    nested.append_frame(100).unwrap();
    let outer = nested.add_layer(Layer::group("Outer"), 0).unwrap();
    nested.add_layer(Layer::group("Inner"), 1).unwrap();
    let deep = nested.add_layer(Layer::image("Deep"), 2).unwrap();
    nested.add_layer(Layer::image("Top"), 0).unwrap();
    let mut document = Document::new(Project::new(nested));
    let path = root().join("nested.aseprite");
    document
        .convert_to_smart_object(&[deep, outer], &path, sources(&mut cache, &disk))
        .unwrap();
    assert_eq!(
        tree(&disk.sprite(&path)),
        names(&[("Outer", 0), ("Inner", 1), ("Deep", 2)])
    );

    // Only the bottom layer of the source keeps a Background flag.
    let mut odd = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    odd.append_frame(100).unwrap();
    let under = odd.add_layer(Layer::image("Under"), 0).unwrap();
    let mut misplaced = Layer::image("Misplaced");
    misplaced.set_flag(LayerFlag::Background, true);
    misplaced.set_flag(LayerFlag::LockMovement, true);
    let misplaced = odd.add_layer(misplaced, 0).unwrap();
    let mut document = Document::new(Project::new(odd));
    let path = root().join("odd.aseprite");
    document
        .convert_to_smart_object(&[under, misplaced], &path, sources(&mut cache, &disk))
        .unwrap();
    let source = disk.sprite(&path);
    let flags = source.layers()[1].flags();
    assert!(!flags.contains(LayerFlag::Background));
    assert!(!flags.contains(LayerFlag::LockMovement));

    let mut document = Document::new(Project::new(sprite));
    let path = root().join("bottom.aseprite");
    document
        .convert_to_smart_object(&[background, ink], &path, sources(&mut cache, &disk))
        .unwrap();
    assert!(disk.sprite(&path).layers()[0].background());
}

#[test]
fn smart_object_convert_saves_before_mutating_document() {
    let sprite = scene();
    let [ink, child] = ["Ink", "Child"].map(|name| find(&sprite, name));
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(sprite.clone()));

    disk.full.set(true);
    let error = document
        .convert_to_smart_object(&[ink], &root().join("ink"), sources(&mut cache, &disk))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Failed to save smart object: disk is full"
    );
    assert_eq!(document.sprite(), &sprite);
    assert!(document.undo().is_none());
    assert!(disk.names().is_empty());
    disk.full.set(false);

    // Several layers: the name is the file title, and the layer goes above
    // the top target, here inside Group A, at the origin.
    let placed = document
        .convert_to_smart_object(
            &[ink, child],
            &root().join("Pack"),
            sources(&mut cache, &disk),
        )
        .unwrap();
    let (layer, path) = placed.layers[0].clone();
    assert_eq!(path, root().join("Pack.aseprite"));
    assert_eq!(
        tree(document.sprite()),
        names(&[
            ("Background", 0),
            ("Group A", 0),
            ("Pack", 1),
            ("Ref", 0),
            ("Linked", 0),
        ])
    );
    let object = document
        .sprite()
        .layer(layer)
        .unwrap()
        .smart_object_data()
        .unwrap();
    assert_eq!(object.transform().frame, FrameTransform::default());
    assert_eq!(object.filepath(), path.to_string_lossy());
    assert_eq!(link_status(object, None, &disk), LinkStatus::Linked);
    // The cels show the converted pixels where they were.
    let cel = document.sprite().cel(0, layer).unwrap();
    assert_eq!((cel.x, cel.y), (0, 0));
    assert_eq!(
        document.sprite().image(0, layer).unwrap().pixel(4, 3),
        Some(&[0, 90, 0, 255][..])
    );

    // Undo restores the layers and keeps the file.
    let saved = disk.bytes(&path).unwrap();
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &sprite);
    assert_eq!(disk.bytes(&path), Some(saved));

    // One layer keeps its name.
    let placed = document
        .convert_to_smart_object(&[ink], &root().join("x.ase"), sources(&mut cache, &disk))
        .unwrap();
    let layer = document.sprite().layer(placed.layers[0].0).unwrap();
    assert_eq!(layer.name(), "Ink");
}

#[test]
fn smart_object_convert_resolves_output_path_and_extension() {
    let mut sprite = scene();
    let [ink, child] = ["Ink", "Child"].map(|name| find(&sprite, name));
    let renamed = sprite.add_layer(Layer::image("a/b:c"), 0).unwrap();
    sprite
        .set_cel(0, renamed, Cel::image(solid(1, 1, [1, 2, 3, 255])))
        .unwrap();
    assert_eq!(suggested_source_name(&sprite, &[ink]), "Ink.aseprite");
    assert_eq!(suggested_source_name(&sprite, &[renamed]), "a_b_c.aseprite");
    assert_eq!(
        suggested_source_name(&sprite, &[ink, child]),
        "SmartObject.aseprite"
    );
    assert_eq!(dialog_folder(Some(&root().join("host.ase"))), Some(root()));
    let temp = root().join("temp");
    assert_eq!(
        headless_source_path(&temp, &sprite, &[renamed], 1234),
        temp.join("a_b_c_1234.aseprite")
    );
    assert_eq!(
        headless_source_path(&temp, &sprite, &[ink, child], 99),
        temp.join("smart_object_99.aseprite")
    );
    assert_eq!(
        source_file_path(&root().join("name")),
        root().join("name.aseprite")
    );
    assert_eq!(
        source_file_path(&root().join("name.ase")),
        root().join("name.ase")
    );

    // On a real disk, missing folders are made and a single source may
    // replace an existing file.
    let folder = std::env::temp_dir().join(format!(
        "pixelee-o07-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(sprite.clone()));
    let placed = document
        .convert_to_smart_object(
            &[ink],
            &folder.join("new").join("deeper").join("out"),
            sources(&mut cache, &NativeFiles),
        )
        .unwrap();
    let written = folder.join("new").join("deeper").join("out.aseprite");
    assert_eq!(placed.layers[0].1, written);
    assert!(written.is_file());
    let existing = folder.join("keep.aseprite");
    std::fs::write(&existing, b"old").unwrap();
    let mut document = Document::new(Project::new(sprite));
    document
        .convert_to_smart_object(&[child], &existing, sources(&mut cache, &NativeFiles))
        .unwrap();
    let source = Project::from_bytes("aseprite", std::fs::read(&existing).unwrap())
        .unwrap()
        .sprite;
    assert_eq!(tree(&source), names(&[("Child", 0)]));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn smart_object_separate_avoids_overwrites_and_skips_smart_layers() {
    let host = root().join("host.ase");
    let temp = root().join("temp");
    let (a, b) = (Path::new("a"), Path::new("b"));
    assert_eq!(separate_folder(Some(a), Some(b), Some(&host), &temp), a);
    assert_eq!(separate_folder(None, Some(b), Some(&host), &temp), b);
    assert_eq!(separate_folder(None, None, Some(&host), &temp), root());
    assert_eq!(separate_folder(None, None, None, &temp), temp);
    assert_eq!(
        sanitize_file_name(r#"a/b\c:d*e?f"g<h>i|j"#),
        "a_b_c_d_e_f_g_h_i_j"
    );
    assert_eq!(sanitize_file_name(""), "layer");

    let mut sprite = Sprite::empty(3, 3, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let mut ids = Vec::new();
    for (index, name) in ["Hero", "Hero", "a:b", ""].iter().enumerate() {
        let id = sprite.add_layer(Layer::image(*name), 0).unwrap();
        let red = 10 * index as u8 + 10;
        sprite
            .set_cel(
                0,
                id,
                placed(solid(1, 1, [red, 0, 0, 255]), index as i16 % 3, 1),
            )
            .unwrap();
        ids.push(id);
    }
    let linked = SmartObject::new(root().join("linked.ase").to_string_lossy());
    let linked = sprite
        .add_layer(Layer::smart_object("Linked", linked), 0)
        .unwrap();
    ids.push(linked);
    let disk = Disk::default();
    disk.put(root().join("Hero.aseprite"), b"keep".to_vec());
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(sprite.clone()));
    let placed = document
        .separate_smart_objects(&ids, &root(), sources(&mut cache, &disk))
        .unwrap();
    let written: Vec<_> = placed.layers.iter().map(|(_, path)| path.clone()).collect();
    assert_eq!(
        written,
        ["Hero_2", "Hero_3", "a_b", "layer"].map(|name| root().join(format!("{name}.aseprite")))
    );
    assert_eq!(
        disk.bytes(root().join("Hero.aseprite")),
        Some(b"keep".to_vec())
    );
    // Each new layer takes its original's place and name; the Smart Object
    // is skipped.
    assert_eq!(
        tree(document.sprite()),
        names(&[("Hero", 0), ("Hero", 0), ("a:b", 0), ("", 0), ("Linked", 0)])
    );
    for (index, (layer, path)) in placed.layers.iter().enumerate() {
        assert_eq!(document.sprite().layers()[index].id(), *layer);
        let source = disk.sprite(path);
        assert_eq!(source.layers().len(), 1);
        assert_eq!(
            source.cel(0, source.layers()[0].id()),
            sprite.cel(0, ids[index])
        );
    }
    assert_eq!(document.sprite().layers()[4].id(), linked);
    let after = document.sprite().clone();
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &sprite);
    assert!(document.undo().is_none());
    assert!(document.redo().is_some());
    assert_eq!(document.sprite(), &after);

    // Only Smart Objects selected: nothing to do.
    let other = sprite
        .add_layer(
            Layer::smart_object("Other", SmartObject::new("other.ase")),
            0,
        )
        .unwrap();
    let mut document = Document::new(Project::new(sprite.clone()));
    let placed = document
        .separate_smart_objects(&[linked, other], &root(), sources(&mut cache, &disk))
        .unwrap();
    assert!(placed.edit.is_none() && placed.layers.is_empty());
    assert_eq!(document.sprite(), &sprite);
}

/// A 4x3 source with three frames: Base changes every frame; Eye, in the
/// Parts group, is linked from frame 0 to frame 1; Ghost is hidden.
fn unpack_source() -> Sprite {
    let mut source = Sprite::empty(4, 3, Depth::Rgba).unwrap();
    for _ in 0..3 {
        source.append_frame(100).unwrap();
    }
    let mut base = Layer::image("Base");
    base.set_flag(LayerFlag::Background, true);
    base.set_user_data(note("base note"));
    let base = source.add_layer(base, 0).unwrap();
    source.add_layer(Layer::group("Parts"), 0).unwrap();
    let mut eye = Layer::image("Eye");
    eye.set_opacity(200);
    eye.set_blend(BlendMode::Screen);
    let eye = source.add_layer(eye, 1).unwrap();
    let mut ghost = Layer::image("Ghost");
    ghost.set_visible(false);
    let ghost = source.add_layer(ghost, 1).unwrap();
    for frame in 0..3 {
        let red = 40 + 40 * frame as u8;
        source
            .set_cel(frame, base, placed(solid(3, 2, [red, 20, 0, 255]), 0, 1))
            .unwrap();
        source
            .set_cel(frame, ghost, Cel::image(solid(4, 3, [255; 4])))
            .unwrap();
    }
    source
        .set_cel(0, eye, placed(solid(1, 1, [0, 0, 200, 255]), 2, 1))
        .unwrap();
    let mut link = placed(solid(1, 1, [0; 4]), 2, 1);
    link.data = CelData::Link(0);
    source.set_cel(1, eye, link).unwrap();
    source
        .set_cel(2, eye, placed(solid(2, 1, [0, 0, 120, 255]), 1, 0))
        .unwrap();
    source
}

/// A host of `frames` frames with one Smart Object of `unpack_source`,
/// rendered through `object`'s settings.
fn unpack_host(
    disk: &Disk,
    cache: &mut SourceCache,
    frames: u16,
    object: impl FnOnce(&mut SmartObject),
) -> (Document, LayerId, PathBuf) {
    let path = root().join("parts.aseprite");
    if disk.bytes(&path).is_none() {
        disk.put(
            &path,
            Project::new(unpack_source())
                .to_bytes("ase")
                .unwrap()
                .primary,
        );
    }
    let mut sprite = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    let mut data = SmartObject::new(path.to_string_lossy());
    object(&mut data);
    let mut layer = Layer::smart_object("Obj", data);
    layer.set_flag(LayerFlag::LockMovement, true);
    layer.set_user_data(note("object note"));
    let layer = sprite.add_layer(layer, 0).unwrap();
    let mut document = Document::new(Project::new(sprite));
    document
        .refresh_smart_objects(&[layer], sources(cache, disk), true)
        .unwrap();
    (document, layer, path)
}

fn renders(document: &Document) -> Vec<Image> {
    (0..document.sprite().frames().len() as u16)
        .map(|frame| document.sprite().render(frame, None, false).unwrap())
        .collect()
}

fn position(transform: &mut SmartObject, x: f64, y: f64) {
    let mut whole = transform.transform();
    whole.frame.position = (x, y);
    transform.set_transform(whole).unwrap();
}

#[test]
fn smart_object_unpack_restores_hierarchy_and_baked_cels() {
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    // Five host frames loop the three source frames.
    let (mut document, layer, _) = unpack_host(&disk, &mut cache, 5, |object| {
        position(object, 2.0, 1.0);
    });
    document
        .edit_frame(FrameCommand::ClearCel {
            at: CelAddress { frame: 2, layer },
            background_fill: None,
        })
        .unwrap();
    let flags = document.sprite().layer(layer).unwrap().flags();
    let shown = renders(&document);
    let (edit, group) = document
        .convert_to_group(&[layer], sources(&mut cache, &disk))
        .unwrap();
    assert!(edit.is_some());
    let sprite = document.sprite();
    let unpacked = sprite.layer(group).unwrap();
    assert_eq!(unpacked.name(), "Obj");
    assert!(unpacked.is_group() && unpacked.smart_object_data().is_none());
    let mut expected = flags;
    expected.set(LayerFlag::SmartObject, false);
    assert_eq!(unpacked.flags(), expected);
    assert_eq!(unpacked.user_data(), &note("object note"));
    assert_eq!(
        tree(sprite),
        names(&[
            ("Obj", 0),
            ("Base", 1),
            ("Parts", 1),
            ("Eye", 2),
            ("Ghost", 2)
        ])
    );
    let [base, eye, ghost] = ["Base", "Eye", "Ghost"].map(|name| find(sprite, name));
    assert_eq!(sprite.layer(base).unwrap().user_data(), &note("base note"));
    let eye_layer = sprite.layer(eye).unwrap();
    assert_eq!(
        (eye_layer.opacity(), eye_layer.blend()),
        (200, BlendMode::Screen)
    );
    assert!(!sprite.layer(ghost).unwrap().visible());
    // Cels move by the position; the picture does not change.
    let cel = sprite.cel(0, base).unwrap();
    assert_eq!((cel.x, cel.y), (2, 2));
    assert_eq!(renders(&document), shown);
    let sprite = document.sprite();
    // Frame 3 shows source frame 0 again, so it links to frame 0; the
    // source's own link stays; the cleared frame stays empty.
    assert!(matches!(
        sprite.cel(3, base).unwrap().data,
        CelData::Link(0)
    ));
    assert!(matches!(sprite.cel(1, eye).unwrap().data, CelData::Link(0)));
    assert!(matches!(sprite.cel(4, eye).unwrap().data, CelData::Link(0)));
    assert!(sprite.cel(2, base).is_none() && sprite.cel(2, eye).is_none());

    // The user chose to keep flips, turns and scale (open question 15),
    // and what each frame showed: the Fixed mapping holds source frame 0.
    // Frame 0 is flipped, frame 1 turned, frame 2 scaled, and frame 3 is
    // drawn like frame 0.
    let (mut document, layer, _) = unpack_host(&disk, &mut cache, 4, |object| {
        position(object, 0.5, 1.5);
        let mut whole = object.transform();
        whole.frame.flip_h = true;
        object.set_transform(whole).unwrap();
        object.set_mapping(TimelineMapping::Fixed);
        let plain = FrameTransform {
            position: (0.5, 1.5),
            ..FrameTransform::default()
        };
        let turned = FrameTransform {
            angle: 90.0,
            ..plain
        };
        let scaled = FrameTransform {
            scale: (2.0, 1.0),
            ..plain
        };
        object.set_frame_override(1, Some(turned)).unwrap();
        object.set_frame_override(2, Some(scaled)).unwrap();
    });
    let shown = renders(&document);
    let (_, group) = document
        .convert_to_group(&[layer], sources(&mut cache, &disk))
        .unwrap();
    assert_eq!(renders(&document), shown);
    let sprite = document.sprite();
    assert_eq!(sprite.frames().len(), 4);
    assert_eq!(sprite.layers()[0].id(), group);
    let base = find(sprite, "Base");
    for frame in 0..3 {
        assert!(matches!(
            sprite.cel(frame, base).unwrap().data,
            CelData::Pixels(_)
        ));
    }
    assert!(matches!(
        sprite.cel(3, base).unwrap().data,
        CelData::Link(0)
    ));
    assert_eq!(sprite.image(2, base).unwrap().width(), 8);

    // The tree insert behind unpacking checks its input and nests the tree
    // under the sibling's parent.
    let mut sprite = Sprite::empty(2, 2, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite.add_layer(Layer::group("G"), 0).unwrap();
    let inside = sprite.add_layer(Layer::image("In"), 1).unwrap();
    sprite.add_layer(Layer::image("After"), 1).unwrap();
    let mut background = Layer::image("Bg");
    background.set_flag(LayerFlag::Background, true);
    for bad in [
        vec![],
        vec![(Layer::image("A"), 1)],
        vec![(Layer::group("A"), 0), (Layer::image("B"), 2)],
        vec![(Layer::image("A"), 0), (Layer::image("B"), 1)],
        vec![(Layer::group("A"), 0), (Layer::image("B"), 0)],
        vec![(background, 0)],
    ] {
        assert!(sprite.insert_layer_tree_after(bad, Some(inside)).is_err());
    }
    let ids = sprite
        .insert_layer_tree_after(
            vec![(Layer::group("New"), 0), (Layer::image("Leaf"), 1)],
            Some(inside),
        )
        .unwrap();
    assert_eq!(
        tree(&sprite),
        names(&[("G", 0), ("In", 1), ("New", 1), ("Leaf", 2), ("After", 1)])
    );
    assert_eq!(ids, [sprite.layers()[2].id(), sprite.layers()[3].id()]);
}

#[test]
fn smart_object_unpack_load_failure_rolls_back() {
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    // A loaded source unpacks even after its file is gone.
    let (mut document, layer, path) = unpack_host(&disk, &mut cache, 2, |_| {});
    let bytes = disk.bytes(&path).unwrap();
    disk.files.borrow_mut().remove(&path);
    document
        .convert_to_group(&[layer], sources(&mut cache, &disk))
        .unwrap();

    // An unloaded source is read from disk.
    disk.put(&path, bytes);
    let (mut document, layer, _) = unpack_host(&disk, &mut cache, 2, |_| {});
    let mut fresh = SourceCache::new();
    document
        .convert_to_group(&[layer], sources(&mut fresh, &disk))
        .unwrap();

    // Without either, nothing changes.
    let (mut document, layer, _) = unpack_host(&disk, &mut cache, 2, |_| {});
    disk.files.borrow_mut().remove(&path);
    let before = document.sprite().clone();
    let mut empty = SourceCache::new();
    let error = document
        .convert_to_group(&[layer], sources(&mut empty, &disk))
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        format!(
            "Cannot convert to group: linked file could not be loaded: {}",
            path.display()
        )
    );
    assert_eq!(document.sprite(), &before);
    // The undo history holds only the bake.
    assert!(document.undo().is_some());
    assert!(document.undo().is_none());

    // Grouping several layers is one undo step.
    let sprite = scene();
    let [ink, child] = ["Ink", "Child"].map(|name| find(&sprite, name));
    let mut document = Document::new(Project::new(sprite.clone()));
    document
        .convert_to_group(&[ink, child], sources(&mut empty, &disk))
        .unwrap();
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &sprite);
    assert!(document.undo().is_none());
}

#[test]
fn smart_object_convert_undo_redo_preserves_original_layer_metadata() {
    let sprite = scene();
    let [background, ink, group] = ["Background", "Ink", "Group A"].map(|name| find(&sprite, name));
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(sprite.clone()));
    let path = root().join("cycle.aseprite");
    document
        .convert_to_smart_object(&[background, ink, group], &path, sources(&mut cache, &disk))
        .unwrap();
    let converted = document.sprite().clone();
    let saved = disk.bytes(&path).unwrap();
    for _ in 0..20 {
        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &sprite);
        assert!(document.redo().is_some());
        assert_eq!(document.sprite(), &converted);
    }
    assert_eq!(disk.bytes(&path), Some(saved));

    // Unpacking a three-frame source in a five-frame host.
    let (mut document, layer, path) = unpack_host(&disk, &mut cache, 5, |object| {
        position(object, 15.0, -5.0);
    });
    let packed = document.sprite().clone();
    let source = disk.bytes(&path).unwrap();
    document
        .convert_to_group(&[layer], sources(&mut cache, &disk))
        .unwrap();
    let unpacked = document.sprite().clone();
    let cel = unpacked.cel(0, find(&unpacked, "Base")).unwrap();
    assert_eq!((cel.x, cel.y), (15, -4));
    for _ in 0..20 {
        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &packed);
        assert!(document.redo().is_some());
        assert_eq!(document.sprite(), &unpacked);
    }
    assert_eq!(disk.bytes(&path), Some(source));
}
