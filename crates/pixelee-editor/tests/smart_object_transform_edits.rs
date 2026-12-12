// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::rotate::{Flip, Turn, flip_image, turn_image};
use pixelee_core::smart_object::{FrameTransform, lockout_status, turned_angle};
use pixelee_core::{
    Cel, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Rect, SmartObject, Sprite,
};
use pixelee_editor::commands::smart_object::{SmartTransform, TransformFields, TransformScope};
use pixelee_editor::commands::sprite::SpriteCommand;
use pixelee_editor::smart_object::{FileInfo, SourceCache, SourceFiles, Sources};
use pixelee_editor::{Document, Region};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

const PLAIN: [u8; 4] = [0, 0, 200, 255];

/// A read-only fake disk.
#[derive(Default)]
struct Disk(HashMap<PathBuf, Vec<u8>>);

impl SourceFiles for Disk {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        self.0.get(path).map(|bytes| FileInfo {
            is_file: true,
            length: bytes.len() as u64,
            modified: Some((1, 0)),
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0
            .get(path)
            .cloned()
            .ok_or(io::ErrorKind::NotFound.into())
    }

    fn write(&self, _: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

fn path(name: &str) -> PathBuf {
    let root = PathBuf::from(if cfg!(windows) { r"C:\art" } else { "/art" });
    root.join(name)
}

/// A 3x2 source whose pixels all differ, so every turn and mirror shows.
fn source_image() -> Image {
    let mut image = Image::blank(3, 2, Depth::Rgba, 0).unwrap();
    for y in 0..2u8 {
        for x in 0..3u8 {
            image.set_pixel(
                u16::from(x),
                u16::from(y),
                &[10 + 40 * x, 10 + 90 * y, 7, 255],
            );
        }
    }
    image
}

/// The test files: "obj.ase" holds the source; "gone.ase" is missing.
struct Studio {
    disk: Disk,
    cache: SourceCache,
    source: Sprite,
}

impl Studio {
    fn new() -> Self {
        let mut source = Sprite::empty(3, 2, Depth::Rgba).unwrap();
        source.append_frame(100).unwrap();
        let layer = source.add_layer(Layer::image("Art"), 0).unwrap();
        source
            .set_cel(0, layer, Cel::image(source_image()))
            .unwrap();
        let bytes = Project::new(source.clone())
            .to_bytes("ase")
            .unwrap()
            .primary;
        let mut disk = Disk::default();
        disk.0.insert(path("obj.ase"), bytes);
        Self {
            disk,
            cache: SourceCache::new(),
            source,
        }
    }

    fn sources(&mut self) -> Sources<'_> {
        Sources {
            cache: &mut self.cache,
            files: &self.disk,
            host_folder: None,
        }
    }

    /// A 12x10 host with `frames` frames: a plain layer with a full cel in
    /// each, and above it a Smart Object named `name` at (2, 3) linked to
    /// `file`, current.
    fn host(&self, frames: u16, file: &str) -> (Document, LayerId, LayerId) {
        let mut sprite = Sprite::empty(12, 10, Depth::Rgba).unwrap();
        for _ in 0..frames {
            sprite.append_frame(100).unwrap();
        }
        let plain = sprite.add_layer(Layer::image("Plain"), 0).unwrap();
        for frame in 0..frames {
            let mut image = Image::blank(12, 10, Depth::Rgba, 0).unwrap();
            image.fill_pixel(&PLAIN);
            image.set_pixel(0, 0, &[255, 255, 255, 255]);
            sprite.set_cel(frame, plain, Cel::image(image)).unwrap();
        }
        let smart = add_object(&mut sprite, &self.source, "Obj", file, 0);
        let mut document = Document::new(Project::new(sprite));
        document.set_layer(smart);
        (document, plain, smart)
    }
}

/// Adds a Smart Object at (2, 3) with every frame rendered from `source`.
fn add_object(sprite: &mut Sprite, source: &Sprite, name: &str, file: &str, level: u16) -> LayerId {
    let mut object = SmartObject::new(path(file).to_string_lossy());
    let mut transform = object.transform();
    transform.frame.position = (2.0, 3.0);
    object.set_transform(transform).unwrap();
    let layer = sprite
        .add_layer(Layer::smart_object(name, object), level)
        .unwrap();
    sprite.sync_smart_object_timeline(layer, source).unwrap();
    layer
}

fn data_of(document: &Document, layer: LayerId) -> SmartObject {
    document
        .sprite()
        .layer(layer)
        .unwrap()
        .smart_object_data()
        .unwrap()
        .clone()
}

/// The cel of `layer` in `frame`: its canvas area and pixels.
fn drawn(sprite: &Sprite, frame: u16, layer: LayerId) -> (Rect, Image) {
    let cel = sprite.cel(frame, layer).unwrap();
    let image = sprite.image(frame, layer).unwrap().clone();
    let area = Rect {
        x: cel.x.into(),
        y: cel.y.into(),
        w: image.width(),
        h: image.height(),
    };
    (area, image)
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

fn turned(turn: Turn) -> Image {
    turn_image(&source_image(), turn).unwrap()
}

fn mirrored(flip: Flip) -> Image {
    let mut image = source_image();
    flip_image(&mut image, rect(0, 0, 3, 2), flip);
    image
}

fn turn_by(degrees: f64) -> FrameTransform {
    FrameTransform {
        position: (2.0, 3.0),
        ..FrameTransform::default()
    }
    .turned(degrees)
}

#[test]
fn smart_object_rotate_flip_writes_frame_or_layer_metadata() {
    let mut studio = Studio::new();

    // One frame, no range: the layer transform turns, around the centre.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    let edit = document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap();
    assert!(edit.is_some());
    let object = data_of(&document, smart);
    assert_eq!(object.transform().frame, turn_by(90.0));
    assert!(object.frame_overrides().is_empty());
    assert_eq!(
        drawn(document.sprite(), 0, smart),
        (rect(2, 2, 2, 3), turned(Turn::Clockwise))
    );

    // A frame 0 override changes with the layer transform.
    let (document, _, smart) = studio.host(1, "obj.ase");
    let mut overridden = data_of(&document, smart);
    let mut moved = overridden.transform().frame;
    moved.position = (5.0, 4.0);
    overridden.set_frame_override(0, Some(moved)).unwrap();
    let mut sprite = document.sprite().clone();
    sprite
        .edit_layer(smart, |layer| {
            *layer.smart_object_data_mut().unwrap() = overridden;
        })
        .unwrap();
    sprite
        .sync_smart_object_timeline(smart, &studio.source)
        .unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(smart);
    document
        .flip_with_sources(Flip::Horizontal, studio.sources())
        .unwrap();
    let flipped = data_of(&document, smart);
    assert!(flipped.transform().frame.flip_h);
    assert!(flipped.frame_override(0).unwrap().flip_h);
    assert_eq!(flipped.frame_override(0).unwrap().position, (5.0, 4.0));
    assert_eq!(
        drawn(document.sprite(), 0, smart),
        (rect(5, 4, 3, 2), mirrored(Flip::Horizontal))
    );

    // Several frames: only the current frame gets an override.
    let (mut document, _, smart) = studio.host(3, "obj.ase");
    document.set_frame(1);
    let before = document.sprite().clone();
    document
        .rotate_with_sources(-90.0, studio.sources())
        .unwrap();
    let object_after = data_of(&document, smart);
    assert_eq!(
        object_after.transform(),
        data_of(&Document::new(Project::new(before.clone())), smart).transform()
    );
    assert_eq!(object_after.frame_overrides().len(), 1);
    assert_eq!(object_after.frame_override(1), Some(turn_by(-90.0)));
    assert_eq!(
        drawn(document.sprite(), 1, smart).1,
        turned(Turn::Counterclockwise)
    );
    for frame in [0, 2] {
        assert_eq!(
            drawn(document.sprite(), frame, smart),
            drawn(&before, frame, smart)
        );
    }

    // A range on one frame still writes overrides.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    document.set_range(Some(CelRange::of_cels([smart], [0])));
    document
        .rotate_with_sources(180.0, studio.sources())
        .unwrap();
    let object_after = data_of(&document, smart);
    assert_eq!(object_after.transform().frame, turn_by(0.0));
    assert_eq!(object_after.frame_override(0), Some(turn_by(180.0)));

    // A range skips empty slots, locked or hidden Smart Objects and
    // missing sources.
    let (document, plain, smart) = studio.host(3, "obj.ase");
    let mut sprite = document.sprite().clone();
    sprite.clear_timeline_cel((2, smart), None).unwrap();
    let locked = add_object(&mut sprite, &studio.source, "Locked", "obj.ase", 0);
    sprite
        .edit_layer(locked, |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();
    let group = sprite.add_layer(Layer::group("Hidden"), 0).unwrap();
    let inside = add_object(&mut sprite, &studio.source, "Inside", "obj.ase", 1);
    sprite.set_layer_visible(group, false).unwrap();
    let gone = add_object(&mut sprite, &studio.source, "Gone", "obj.ase", 0);
    sprite
        .edit_layer(gone, |layer| {
            let object = layer.smart_object_data_mut().unwrap();
            *object = {
                let mut moved = SmartObject::new(path("gone.ase").to_string_lossy());
                moved.set_transform(object.transform()).unwrap();
                moved
            };
        })
        .unwrap();
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_layer(plain);
    document.set_range(Some(CelRange::of_cels(
        [smart, locked, inside, gone],
        [0, 1, 2],
    )));
    document
        .flip_with_sources(Flip::Vertical, studio.sources())
        .unwrap();
    let object_after = data_of(&document, smart);
    assert_eq!(
        object_after
            .frame_overrides()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    for layer in [locked, inside, gone] {
        let before = sprite.layer(layer).unwrap().smart_object_data().unwrap();
        assert_eq!(&data_of(&document, layer), before);
    }

    // Only locked or hidden Smart Objects: nothing to change.
    let mut document = Document::new(Project::new(sprite));
    document.set_range(Some(CelRange::of_cels([locked, inside], [0])));
    let error = document
        .flip_with_sources(Flip::Vertical, studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), "All selected layers are locked");
    let error = document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), "All selected layers are locked");

    // A missing source on its own: nothing changes.
    let (mut document, _, gone) = studio.host(1, "gone.ase");
    let before = document.sprite().clone();
    assert!(
        document
            .rotate_with_sources(90.0, studio.sources())
            .unwrap()
            .is_none()
    );
    assert_eq!(document.sprite(), &before);
    assert!(document.undo().is_none());
    let _ = gone;
}

#[test]
fn smart_object_rotate_wraps_and_flip_inverts_angle() {
    // Signed wrap: a whole turn either way is 0.
    for (angle, degrees, expected) in [
        (350.0, 20.0, 10.0),
        (-350.0, -20.0, -10.0),
        (270.0, 90.0, 0.0),
        (-90.0, -270.0, 0.0),
        (0.0, 0.0, 0.0),
        (180.0, 180.0, 0.0),
        (90.0, 360.0, 90.0),
        (10.0, -30.0, -20.0),
        (0.1, 359.9, 0.0),
        // Within the snap tolerance of a whole turn.
        (359.9999999999, 0.0, 0.0),
        (-359.9999999999, 0.0, 0.0),
    ] {
        assert_eq!(
            turned_angle(angle, degrees),
            expected,
            "{angle} + {degrees}"
        );
    }
    assert!(turned_angle(-180.0, -180.0).to_bits() == 0.0f64.to_bits());

    // A flip toggles its flag and changes the sign of a non-zero angle.
    let base = FrameTransform::default();
    for flip in [Flip::Horizontal, Flip::Vertical] {
        let once = base.mirrored(flip);
        assert_eq!(
            (once.flip_h, once.flip_v),
            (flip == Flip::Horizontal, flip == Flip::Vertical)
        );
        assert_eq!(once.angle.to_bits(), 0.0f64.to_bits());
        let tilted = base.turned(30.0).mirrored(flip);
        assert_eq!(tilted.angle, -30.0);
        assert_eq!(base.turned(180.0).mirrored(flip).angle, -180.0);
        assert_eq!(base.turned(-45.0).mirrored(flip).angle, 45.0);
        // Two flips restore the transform.
        assert_eq!(
            base.turned(30.0).mirrored(flip).mirrored(flip),
            base.turned(30.0)
        );
    }

    // Through the document: an arbitrary angle, then flips both ways and
    // back.
    let mut studio = Studio::new();
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    let original = document.sprite().clone();
    document
        .rotate_with_sources(30.0, studio.sources())
        .unwrap();
    document
        .flip_with_sources(Flip::Horizontal, studio.sources())
        .unwrap();
    let frame = data_of(&document, smart).transform().frame;
    assert_eq!((frame.angle, frame.flip_h), (-30.0, true));
    document
        .flip_with_sources(Flip::Horizontal, studio.sources())
        .unwrap();
    document
        .rotate_with_sources(-30.0, studio.sources())
        .unwrap();
    assert_eq!(
        data_of(&document, smart),
        data_of(&Document::new(Project::new(original.clone())), smart)
    );
    assert_eq!(
        drawn(document.sprite(), 0, smart),
        drawn(&original, 0, smart)
    );
    for flip in [Flip::Horizontal, Flip::Vertical] {
        document.flip_with_sources(flip, studio.sources()).unwrap();
        assert_eq!(
            drawn(document.sprite(), 0, smart),
            (rect(2, 3, 3, 2), mirrored(flip))
        );
        document.flip_with_sources(flip, studio.sources()).unwrap();
        assert_eq!(
            drawn(document.sprite(), 0, smart),
            drawn(&original, 0, smart)
        );
    }
}

#[test]
fn smart_object_canvas_transform_updates_all_transformed_bounds() {
    let mut studio = Studio::new();
    // Locked Smart Objects change too, as the user chose for open question
    // 22. "Nested" sits in a group and has a frame 1 override.
    let (document, _, smart) = studio.host(2, "obj.ase");
    let mut sprite = document.sprite().clone();
    sprite
        .edit_layer(smart, |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();
    sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let nested = add_object(&mut sprite, &studio.source, "Nested", "obj.ase", 1);
    sprite
        .edit_layer(nested, |layer| {
            let object = layer.smart_object_data_mut().unwrap();
            let mut frame = object.transform().frame;
            frame.position = (6.0, 1.0);
            object.set_frame_override(1, Some(frame)).unwrap();
        })
        .unwrap();
    sprite
        .sync_smart_object_timeline(nested, &studio.source)
        .unwrap();
    let missing = add_object(&mut sprite, &studio.source, "Missing", "obj.ase", 0);
    sprite
        .edit_layer(missing, |layer| {
            let object = layer.smart_object_data_mut().unwrap();
            let mut moved = SmartObject::new(path("gone.ase").to_string_lossy());
            moved.set_transform(object.transform()).unwrap();
            moved.set_source_size(object.source_size());
            *object = moved;
        })
        .unwrap();
    assert_eq!(drawn(&sprite, 1, nested).0, rect(6, 1, 3, 2));

    // Rotate clockwise: a 12x10 canvas becomes 10x12, and an area at
    // (x, y) of size w x h lands at (10 - y - h, x).
    let mut document = Document::new(Project::new(sprite.clone()));
    document
        .rotate_canvas_with_sources(Turn::Clockwise, studio.sources())
        .unwrap();
    let turned_sprite = document.sprite();
    assert_eq!((turned_sprite.width, turned_sprite.height), (10, 12));
    for (layer, frame, area) in [
        (smart, 0, rect(5, 2, 2, 3)),
        (smart, 1, rect(5, 2, 2, 3)),
        (nested, 0, rect(5, 2, 2, 3)),
        (nested, 1, rect(7, 6, 2, 3)),
        (missing, 0, rect(5, 2, 2, 3)),
    ] {
        assert_eq!(
            drawn(turned_sprite, frame, layer),
            (area, turned(Turn::Clockwise)),
            "{layer:?} {frame}"
        );
    }
    let nested_object = data_of(&document, nested);
    assert_eq!(nested_object.transform().frame.angle, 90.0);
    assert_eq!(nested_object.frame_override(1).unwrap().angle, 90.0);
    assert_eq!(data_of(&document, smart).transform().frame.angle, 90.0);
    // The missing source keeps its turned pixels and its transform turns.
    assert_eq!(data_of(&document, missing).transform().frame.angle, 90.0);

    // Without sources the baked cels turn with the transforms, to the same
    // result for a right angle.
    let mut plain = Document::new(Project::new(sprite.clone()));
    plain
        .edit_sprite(SpriteCommand::Rotate(Turn::Clockwise))
        .unwrap();
    assert_eq!(plain.sprite(), document.sprite());

    // Mirror the canvas: x becomes 12 - x - w.
    let mut document = Document::new(Project::new(sprite.clone()));
    document
        .flip_canvas_with_sources(Flip::Horizontal, studio.sources())
        .unwrap();
    for (layer, frame, area) in [
        (smart, 0, rect(7, 3, 3, 2)),
        (nested, 1, rect(3, 1, 3, 2)),
        (missing, 1, rect(7, 3, 3, 2)),
    ] {
        assert_eq!(
            drawn(document.sprite(), frame, layer),
            (area, mirrored(Flip::Horizontal)),
            "{layer:?} {frame}"
        );
    }
    let frame = data_of(&document, nested).frame_override(1).unwrap();
    assert_eq!((frame.position, frame.flip_h), ((3.0, 1.0), true));

    // A turned object: its bounds turn and the angle wraps.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap();
    document
        .rotate_canvas_with_sources(Turn::Counterclockwise, studio.sources())
        .unwrap();
    assert_eq!(data_of(&document, smart).transform().frame.angle, 0.0);
    // (2, 2) 2x3 on 12x10 lands at (y, 12 - x - w) = (2, 8).
    assert_eq!(
        drawn(document.sprite(), 0, smart),
        (rect(2, 8, 3, 2), source_image())
    );

    // A half turn and a vertical mirror: (2, 3) 3x2 lands at
    // (12 - x - w, 10 - y - h) = (7, 5) and at (x, 10 - y - h) = (2, 5).
    for (change, expected) in [
        (
            SpriteCommand::Rotate(Turn::Half),
            (rect(7, 5, 3, 2), turned(Turn::Half)),
        ),
        (
            SpriteCommand::Flip(Flip::Vertical),
            (rect(2, 5, 3, 2), mirrored(Flip::Vertical)),
        ),
    ] {
        let (mut document, _, smart) = studio.host(1, "obj.ase");
        document.edit_sprite(change.clone()).unwrap();
        assert_eq!(drawn(document.sprite(), 0, smart), expected, "{change:?}");
        // The stored transform draws the cel where it now is.
        let mut fresh = document.sprite().clone();
        fresh
            .sync_smart_object_timeline(smart, &studio.source)
            .unwrap();
        assert_eq!(&fresh, document.sprite(), "{change:?}");
    }

    // Never rendered, so no source size: the position moves as a point.
    let mut sprite = Sprite::empty(12, 10, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let mut never = SmartObject::new(path("gone.ase").to_string_lossy());
    let mut transform = never.transform();
    transform.frame.position = (2.0, 3.0);
    never.set_transform(transform).unwrap();
    let never = sprite
        .add_layer(Layer::smart_object("Never", never), 0)
        .unwrap();
    let mut document = Document::new(Project::new(sprite));
    document
        .edit_sprite(SpriteCommand::Rotate(Turn::Clockwise))
        .unwrap();
    assert_eq!(
        data_of(&document, never).transform().frame.position,
        (7.0, 2.0)
    );

    // An arbitrary angle renders from the source again; without sources the
    // turned pixels stay, which a fresh render would change.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    document
        .rotate_with_sources(30.0, studio.sources())
        .unwrap();
    let tilted = document.sprite().clone();
    document
        .rotate_canvas_with_sources(Turn::Clockwise, studio.sources())
        .unwrap();
    assert_eq!(data_of(&document, smart).transform().frame.angle, 120.0);
    let mut rendered = document.sprite().clone();
    rendered
        .sync_smart_object_timeline(smart, &studio.source)
        .unwrap();
    assert_eq!(&rendered, document.sprite());
    let mut baked = Document::new(Project::new(tilted));
    baked
        .edit_sprite(SpriteCommand::Rotate(Turn::Clockwise))
        .unwrap();
    let mut fresh = baked.sprite().clone();
    fresh
        .sync_smart_object_timeline(smart, &studio.source)
        .unwrap();
    assert_eq!(&fresh, document.sprite());
    assert_ne!(baked.sprite(), document.sprite());
}

#[test]
fn smart_object_mixed_nonorthogonal_transform_aborts_atomically() {
    let mut studio = Studio::new();
    let (mut document, plain, smart) = studio.host(1, "obj.ase");
    document.set_range(Some(CelRange::of_cels([plain, smart], [0])));
    let before = document.sprite().clone();
    let error = document
        .rotate_with_sources(45.0, studio.sources())
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Invalid angle 45 specified to rotate the image"
    );
    assert_eq!(document.sprite(), &before);
    assert!(document.undo().is_none());

    // A right angle turns both.
    document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap();
    assert_eq!(
        data_of(&document, smart).frame_override(0),
        Some(turn_by(90.0))
    );
    let (area, _) = drawn(document.sprite(), 0, plain);
    assert_eq!((area.w, area.h), (10, 12));

    // Only Smart Objects: any angle.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    document.set_range(Some(CelRange::of_cels([smart], [0])));
    document
        .rotate_with_sources(45.0, studio.sources())
        .unwrap();
    assert_eq!(
        data_of(&document, smart).frame_override(0),
        Some(turn_by(45.0))
    );
    let (area, _) = drawn(document.sprite(), 0, smart);
    assert!(area.w > 3 && area.h > 2, "{area:?}");
    // Without a range too.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    document
        .rotate_with_sources(-30.0, studio.sources())
        .unwrap();
    assert_eq!(data_of(&document, smart).transform().frame, turn_by(-30.0));

    // A plain layer alone keeps the right-angle rule.
    let (mut document, plain, _) = studio.host(1, "obj.ase");
    document.set_layer(plain);
    let before = document.sprite().clone();
    let error = document
        .rotate_with_sources(45.0, studio.sources())
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Invalid angle 45 specified to rotate the image"
    );
    assert_eq!(document.sprite(), &before);
    // Not-a-number is refused for Smart Objects as well.
    let (mut document, _, _) = studio.host(1, "obj.ase");
    let error = document
        .rotate_with_sources(f64::NAN, studio.sources())
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Invalid angle NaN specified to rotate the image"
    );
    assert!(document.undo().is_none());
}

#[test]
fn smart_object_mask_and_headless_transform_paths_match_scope() {
    let mut studio = Studio::new();
    // A shown selection uses the selection rules, which skip Smart Objects.
    let (mut document, plain, smart) = studio.host(1, "obj.ase");
    document.set_range(Some(CelRange::of_cels([plain, smart], [0])));
    document.set_selection(Some(rect(0, 0, 6, 10)));
    let before = document.sprite().clone();
    document
        .flip_with_sources(Flip::Horizontal, studio.sources())
        .unwrap();
    assert_eq!(
        data_of(&document, smart),
        data_of(&Document::new(Project::new(before.clone())), smart)
    );
    assert_eq!(drawn(document.sprite(), 0, smart), drawn(&before, 0, smart));
    // The plain pixel at (0, 0) moved to (5, 0) inside the selection.
    let (_, image) = drawn(document.sprite(), 0, plain);
    assert_eq!(image.pixel(5, 0), Some(&[255, 255, 255, 255][..]));
    // On the current Smart Object a shown selection refuses with the
    // status tip.
    let (mut document, _, _) = studio.host(1, "obj.ase");
    document.set_selection(Some(rect(0, 0, 6, 10)));
    let before = document.sprite().clone();
    let error = document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), lockout_status("Obj"));
    let error = document
        .flip_with_sources(Flip::Horizontal, studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), lockout_status("Obj"));
    assert_eq!(document.sprite(), &before);

    // A locked current Smart Object is refused; an empty slot changes
    // nothing.
    let (document, _, smart) = studio.host(2, "obj.ase");
    let mut sprite = document.sprite().clone();
    sprite.clear_timeline_cel((1, smart), None).unwrap();
    let mut document = Document::new(Project::new(sprite.clone()));
    document.set_layer(smart);
    document.set_frame(1);
    assert!(
        document
            .flip_with_sources(Flip::Horizontal, studio.sources())
            .unwrap()
            .is_none()
    );
    sprite
        .edit_layer(smart, |layer| layer.set_flag(LayerFlag::Editable, false))
        .unwrap();
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(smart);
    let error = document
        .flip_with_sources(Flip::Horizontal, studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), "All selected layers are locked");

    // With a range and a shown selection, Rotate floats the selected plain
    // pixels and leaves the Smart Object alone.
    let (mut document, plain, smart) = studio.host(1, "obj.ase");
    document.set_range(Some(CelRange::of_cels([plain, smart], [0])));
    document.set_selection(Some(rect(0, 0, 6, 10)));
    let before = document.sprite().clone();
    document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap();
    assert!(document.moving_pixels());
    assert_eq!(drawn(document.sprite(), 0, smart), drawn(&before, 0, smart));
    // Floating pixels stay floating through Flip and Rotate.
    let (mut document, plain, _) = studio.host(1, "obj.ase");
    document.set_layer(plain);
    document.set_selection(Some(rect(0, 0, 4, 4)));
    document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap();
    assert!(document.moving_pixels());
    document
        .flip_with_sources(Flip::Horizontal, studio.sources())
        .unwrap();
    assert!(document.moving_pixels());
    document
        .rotate_with_sources(-90.0, studio.sources())
        .unwrap();
    assert!(document.moving_pixels());
    // The same as the floating-pixel commands, which keep one gesture.
    let (mut twin, plain, _) = studio.host(1, "obj.ase");
    twin.set_layer(plain);
    twin.set_selection(Some(rect(0, 0, 4, 4)));
    twin.rotate_selection(Turn::Clockwise).unwrap();
    twin.flip_selection(Flip::Horizontal).unwrap();
    twin.rotate_selection(Turn::Counterclockwise).unwrap();
    assert_eq!(document.transformation(), twin.transformation());
    assert_eq!(document.sprite(), twin.sprite());
    assert_eq!(document.undo().is_some(), twin.undo().is_some());
    assert_eq!(document.sprite(), twin.sprite());
    // The session commands also skip Smart Objects under a shown selection.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    document.set_selection(Some(rect(0, 0, 6, 10)));
    let before = document.sprite().clone();
    let range = CelRange::of_cels([smart], [0]);
    let session = document.session_mut();
    let error = session
        .rotate_range_with_sources(&range, 90.0, studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), "All selected layers are locked");
    let error = session
        .flip_range_with_sources(&range, Flip::Vertical, [0; 4], studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), "All selected layers are locked");
    assert_eq!(document.sprite(), &before);

    // Without a selection the session command works headless.
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    let edit = document
        .session_mut()
        .transform_smart_objects(
            TransformScope::Cel {
                layer: smart,
                frame: 0,
            },
            SmartTransform::Flip(Flip::Vertical),
            studio.sources(),
        )
        .unwrap();
    assert!(edit.is_some());
    assert!(data_of(&document, smart).transform().frame.flip_v);

    // Targets outside the sprite are refused.
    let (mut document, plain, smart) = studio.host(1, "obj.ase");
    let other = Sprite::empty(1, 1, Depth::Rgba)
        .and_then(|mut sprite| {
            sprite.add_layer(Layer::image("A"), 0)?;
            sprite.add_layer(Layer::image("B"), 0)?;
            sprite.add_layer(Layer::image("C"), 0)?;
            sprite.add_layer(Layer::image("D"), 0)
        })
        .unwrap();
    let session = document.session_mut();
    for (scope, message) in [
        (
            TransformScope::Cel {
                layer: other,
                frame: 0,
            },
            "missing layer",
        ),
        (
            TransformScope::Cel {
                layer: smart,
                frame: 1,
            },
            "missing frame",
        ),
        (
            TransformScope::Cel {
                layer: plain,
                frame: 0,
            },
            "Layer is not a smart object",
        ),
    ] {
        let error = session
            .transform_smart_objects(scope, SmartTransform::Rotate(90.0), studio.sources())
            .unwrap_err();
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn smart_object_transform_changes_are_one_undoable_edit() {
    let mut studio = Studio::new();
    // A per-frame edit redraws only its frame.
    let (mut document, _, _) = studio.host(2, "obj.ase");
    let before = document.sprite().clone();
    let edit = document
        .rotate_with_sources(90.0, studio.sources())
        .unwrap()
        .unwrap();
    assert_eq!(
        edit.region,
        Region::Frame {
            frame: 0,
            area: rect(2, 2, 3, 3)
        }
    );
    let after = document.sprite().clone();
    let undone = document.undo().unwrap();
    assert_eq!(undone.region, edit.region);
    assert_eq!(document.sprite(), &before);
    document.redo().unwrap();
    assert_eq!(document.sprite(), &after);

    // A layer-wide edit redraws everything.
    let (mut document, _, _) = studio.host(1, "obj.ase");
    let edit = document
        .flip_with_sources(Flip::Vertical, studio.sources())
        .unwrap()
        .unwrap();
    assert_eq!(edit.region, Region::Document);

    // A mixed range turns plain cels and Smart Objects in one step.
    let (mut document, plain, smart) = studio.host(2, "obj.ase");
    document.set_range(Some(CelRange::of_cels([plain, smart], [0, 1])));
    let before = document.sprite().clone();
    document
        .rotate_with_sources(180.0, studio.sources())
        .unwrap();
    for frame in [0, 1] {
        assert_eq!(drawn(document.sprite(), frame, smart).1, turned(Turn::Half));
        assert_ne!(
            drawn(document.sprite(), frame, plain),
            drawn(&before, frame, plain)
        );
    }
    document.undo().unwrap();
    assert_eq!(document.sprite(), &before);
    assert!(document.undo().is_none());

    // Canvas changes are one step too.
    let (mut document, _, _) = studio.host(2, "obj.ase");
    let before = document.sprite().clone();
    document
        .rotate_canvas_with_sources(Turn::Half, studio.sources())
        .unwrap();
    document.undo().unwrap();
    assert_eq!(document.sprite(), &before);
    assert!(document.undo().is_none());
}

#[test]
fn smart_object_layer_properties_fields_apply_only_changed_values() {
    let mut studio = Studio::new();
    let (mut document, _, smart) = studio.host(1, "obj.ase");
    let fields = TransformFields {
        angle: Some(90.0),
        scale_x: Some(2.0),
        scale_y: Some(0.005),
        flip_v: Some(true),
        ..TransformFields::default()
    };
    document
        .set_smart_object_fields(fields, studio.sources())
        .unwrap();
    let frame = data_of(&document, smart).transform().frame;
    assert_eq!(frame.angle, 90.0);
    assert_eq!(frame.scale, (2.0, 1.0));
    assert_eq!((frame.flip_h, frame.flip_v), (false, true));
    assert_eq!(frame.position, (2.0, 3.0));

    // Reset keeps the position and clears the rest.
    let reset = TransformFields {
        reset: true,
        ..TransformFields::default()
    };
    document
        .set_smart_object_fields(reset, studio.sources())
        .unwrap();
    assert_eq!(data_of(&document, smart).transform().frame, turn_by(0.0));
    assert_eq!(
        drawn(document.sprite(), 0, smart),
        (rect(2, 3, 3, 2), source_image())
    );
    // Nothing left to change: no step.
    assert!(
        document
            .set_smart_object_fields(reset, studio.sources())
            .unwrap()
            .is_none()
    );

    // With a range, every targeted frame gets an override.
    let (mut document, _, smart) = studio.host(3, "obj.ase");
    document.set_range(Some(CelRange::of_cels([smart], [0, 2])));
    let fields = TransformFields {
        flip_h: Some(true),
        ..TransformFields::default()
    };
    document
        .set_smart_object_fields(fields, studio.sources())
        .unwrap();
    let object_after = data_of(&document, smart);
    assert_eq!(
        object_after
            .frame_overrides()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![0, 2]
    );
    assert!(!object_after.transform().frame.flip_h);
    for frame in [0, 2] {
        assert!(object_after.frame_override(frame).unwrap().flip_h);
    }

    // A range on a single frame also writes an override.
    let (mut document, plain, smart) = studio.host(1, "obj.ase");
    document.set_range(Some(CelRange::of_cels([smart], [0])));
    document
        .set_smart_object_fields(fields, studio.sources())
        .unwrap();
    let object_after = data_of(&document, smart);
    assert!(!object_after.transform().frame.flip_h);
    assert!(object_after.frame_override(0).unwrap().flip_h);
    // A range without Smart Objects has nothing to change.
    document.set_range(Some(CelRange::of_cels([plain], [0])));
    let error = document
        .set_smart_object_fields(fields, studio.sources())
        .unwrap_err();
    assert_eq!(error.to_string(), "All selected layers are locked");

    // A non-finite value changes nothing.
    let (mut document, _, _) = studio.host(1, "obj.ase");
    let before = document.sprite().clone();
    let bad = TransformFields {
        angle: Some(f64::INFINITY),
        ..TransformFields::default()
    };
    assert!(
        document
            .set_smart_object_fields(bad, studio.sources())
            .is_err()
    );
    assert_eq!(document.sprite(), &before);
}
