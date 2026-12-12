// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::{Cel, Depth, Image, Layer, LayerId, SmartObject, Sprite, Tag, TagDirection};
use pixelee_editor::Document;
use pixelee_editor::smart_object::{FileInfo, SourceCache, SourceFiles, Sources};
use std::io;
use std::path::{Path, PathBuf};

/// One source file at a fixed time.
struct OneFile {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl SourceFiles for OneFile {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        (path == self.path).then_some(FileInfo {
            is_file: true,
            length: self.bytes.len() as u64,
            modified: Some((10, 0)),
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if path == self.path {
            Ok(self.bytes.clone())
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }
}

/// Six frames, frame `f` (one-based) red `10 * f`; Idle is 2–3, Attack 4–6.
fn source() -> Sprite {
    let mut source = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    let layer = source.layer_id_at(0).unwrap();
    for frame in 0..6u16 {
        if frame > 0 {
            source.append_frame(100).unwrap();
        }
        let image =
            Image::from_bytes(1, 1, Depth::Rgba, vec![10 * (frame as u8 + 1), 0, 0, 255]).unwrap();
        source.set_cel(frame, layer, Cel::image(image)).unwrap();
    }
    for (name, from, to) in [("Idle", 1, 2), ("Attack", 3, 5)] {
        let tag = Tag::new(name, from, to, TagDirection::Forward, 0, [0; 3]).unwrap();
        source.add_tag(tag).unwrap();
    }
    source
}

fn sources<'a>(cache: &'a mut SourceCache, files: &'a OneFile) -> Sources<'a> {
    Sources {
        cache,
        files,
        host_folder: None,
    }
}

fn shown(document: &Document, layer: LayerId) -> Vec<u8> {
    let sprite = document.sprite();
    (0..sprite.frames().len() as u16)
        .map(|frame| sprite.image(frame, layer).unwrap().pixel(0, 0).unwrap()[0] / 10)
        .collect()
}

fn states(document: &Document, layer: LayerId) -> String {
    let layer = document.sprite().layer(layer).unwrap();
    layer
        .smart_object_data()
        .unwrap()
        .animation_states()
        .to_owned()
}

#[test]
fn smart_object_tag_states_survive_clone_save_and_undo() {
    let source = source();
    let path = PathBuf::from(if cfg!(windows) {
        r"C:\art\hero.ase"
    } else {
        "/art/hero.ase"
    });
    let files = OneFile {
        bytes: Project::new(source.clone())
            .to_bytes("ase")
            .unwrap()
            .primary,
        path: path.clone(),
    };
    let mut host = Sprite::blank(1, 1, Depth::Rgba).unwrap();
    for _ in 1..8 {
        host.append_frame(100).unwrap();
    }
    let layer = host
        .add_layer(
            Layer::smart_object("Object", SmartObject::new(path.to_string_lossy())),
            0,
        )
        .unwrap();
    let mut document = Document::new(Project::new(host));
    let mut cache = SourceCache::new();
    document
        .refresh_smart_objects(&[layer], sources(&mut cache, &files), true)
        .unwrap();
    assert_eq!(shown(&document, layer), [1, 2, 3, 4, 5, 6, 1, 2]);
    let plain = document.sprite().clone();

    // An edit naming a missing tag is refused and changes nothing.
    assert!(
        document
            .edit_smart_object(layer, sources(&mut cache, &files), |object| {
                object.set_animation_states_for("1=Gone", &source)
            })
            .is_err()
    );
    assert_eq!(document.sprite(), &plain);

    let text = "1=Idle;5-6H=Attack";
    document
        .edit_smart_object(layer, sources(&mut cache, &files), |object| {
            object.set_animation_states_for(text, &source)
        })
        .unwrap()
        .unwrap();
    assert_eq!(states(&document, layer), text);
    assert_eq!(shown(&document, layer), [2, 3, 2, 3, 4, 5, 2, 3]);
    let staged = document.sprite().clone();

    // A clone keeps the exact string.
    let copy = document.sprite().clone();
    let object = copy.layer(layer).unwrap().smart_object_data().unwrap();
    assert_eq!(object.animation_states(), text);

    // Undo restores both the string and the frames; redo reapplies them.
    document.undo().unwrap();
    assert_eq!(states(&document, layer), "");
    assert_eq!(document.sprite(), &plain);
    document.redo().unwrap();
    assert_eq!(document.sprite(), &staged);

    // Clearing the states returns the plain mapping.
    document
        .edit_smart_object(layer, sources(&mut cache, &files), |object| {
            object.set_animation_states_for("", &source)
        })
        .unwrap()
        .unwrap();
    assert_eq!(shown(&document, layer), [1, 2, 3, 4, 5, 6, 1, 2]);
}
