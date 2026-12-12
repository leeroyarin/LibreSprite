// SPDX-License-Identifier: GPL-2.0-only

#![cfg(feature = "desktop")]

use pixelee_codecs::{Error, Project};
use pixelee_core::smart_object::{FrameTransform, Quality, Transform};
use pixelee_core::{
    Cel, CelRange, Depth, Image, Layer, LayerFlag, LayerId, Rect, SmartObject, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::commands::smart_object::{SmartTransform, TransformScope};
use pixelee_editor::smart_object::{FileInfo, SourceCache, SourceFiles, Sources};
use pixelee_ui::canvas_handles::{
    Context, HANDLE_SIZE, Handle, HandleDrag, Preview, ScreenRect, Viewport, WheelAction, handles,
};
use pixelee_ui::view::TiledAxis;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MOVE: Context = Context {
    move_tool: true,
    read_only: false,
    timeline_visible: true,
};

/// The centre of the 3x2 source placed at (2, 3) with a centred pivot.
const PIVOT: (f64, f64) = (3.5, 4.0);

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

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
}

fn path(name: &str) -> PathBuf {
    let root = PathBuf::from(if cfg!(windows) { r"C:\art" } else { "/art" });
    root.join(name)
}

/// A 3x2 source whose pixels all differ.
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

/// "obj.ase" holds the source.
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

    /// A 12x10 host with `frames` frames: a plain layer with a cel in each
    /// and above it a Smart Object at (2, 3).
    fn sprite(&self, frames: u16) -> (Sprite, LayerId, LayerId) {
        let mut sprite = Sprite::empty(12, 10, Depth::Rgba).unwrap();
        for _ in 0..frames {
            sprite.append_frame(100).unwrap();
        }
        let plain = sprite.add_layer(Layer::image("Plain"), 0).unwrap();
        for frame in 0..frames {
            let image = Image::blank(12, 10, Depth::Rgba, 0).unwrap();
            sprite.set_cel(frame, plain, Cel::image(image)).unwrap();
        }
        let object = self.add(&mut sprite, "Obj", (2.0, 3.0), 0);
        (sprite, plain, object)
    }

    /// Adds a Smart Object at `position` with every frame rendered.
    fn add(&self, sprite: &mut Sprite, name: &str, position: (f64, f64), level: u16) -> LayerId {
        let mut object = SmartObject::new(path("obj.ase").to_string_lossy());
        let mut transform = object.transform();
        transform.frame.position = position;
        object.set_transform(transform).unwrap();
        let layer = sprite
            .add_layer(Layer::smart_object(name, object), level)
            .unwrap();
        sprite
            .sync_smart_object_timeline(layer, &self.source)
            .unwrap();
        layer
    }

    fn host(&self, frames: u16) -> (Document, LayerId, LayerId) {
        let (sprite, plain, object) = self.sprite(frames);
        (open(sprite, object), plain, object)
    }
}

fn open(sprite: Sprite, active: LayerId) -> Document {
    let mut document = Document::new(Project::new(sprite));
    document.set_layer(active);
    document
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

fn previewed(preview: &Preview) -> (Rect, Image) {
    let area = Rect {
        x: preview.x,
        y: preview.y,
        w: preview.image.width(),
        h: preview.image.height(),
    };
    (area, (*preview.image).clone())
}

/// What `layer` in `frame` would look like with `frame_transform`.
fn expected(
    studio: &Studio,
    document: &Document,
    layer: LayerId,
    frame: u16,
    frame_transform: FrameTransform,
    quality: Quality,
) -> (Rect, Image) {
    let transform = Transform {
        frame: frame_transform,
        pivot: data_of(document, layer).frame_transform(frame).pivot,
    };
    let rendered = document
        .sprite()
        .smart_object_preview(layer, frame, &studio.source, &transform, quality)
        .unwrap()
        .unwrap();
    let area = Rect {
        x: rendered.x,
        y: rendered.y,
        w: rendered.image.width(),
        h: rendered.image.height(),
    };
    (area, rendered.image)
}

fn viewport(zoom: f32, gui_scale: f32) -> Viewport {
    Viewport {
        size: [400.0, 300.0],
        zoom,
        scroll: [0.0, 0.0],
        tiled: TiledAxis::None,
        gui_scale,
    }
}

/// A point `distance` from the pivot at `degrees`, clockwise from the
/// right.
fn around(pivot: (f64, f64), degrees: f64, distance: f64) -> (f64, f64) {
    let radians = degrees.to_radians();
    (
        pivot.0 + distance * radians.cos(),
        pivot.1 + distance * radians.sin(),
    )
}

fn centre(rect: ScreenRect) -> [f32; 2] {
    [
        (rect.min[0] + rect.max[0]) * 0.5,
        (rect.min[1] + rect.max[1]) * 0.5,
    ]
}

#[test]
fn smart_object_handles_require_move_and_eligible_layer() {
    let mut studio = Studio::new();
    let view = viewport(1.0, 1.0);
    let (mut document, plain, object) = studio.host(2);
    let shown = handles(&document, MOVE, &view, None).unwrap();
    assert_eq!((shown.layer, shown.frame), (object, 0));
    assert!(shown.body.is_some() && shown.rotate.is_some() && shown.scale.is_some());

    // Another tool, a read-only document or an ordinary layer has none.
    let other_tool = Context {
        move_tool: false,
        ..MOVE
    };
    let read_only = Context {
        read_only: true,
        ..MOVE
    };
    for context in [other_tool, read_only] {
        assert_eq!(handles(&document, context, &view, None), None);
        let begun = HandleDrag::begin(
            &document,
            context,
            Handle::Move,
            (3.0, 4.0),
            Instant::now(),
            studio.sources(),
        );
        assert!(begun.is_err());
    }
    document.set_layer(plain);
    assert_eq!(handles(&document, MOVE, &view, None), None);

    // A hidden, locked or movement-locked layer, or one in a hidden group.
    type Change = fn(&mut Layer);
    let changes: [(&str, Change); 3] = [
        ("hidden", |layer| layer.set_visible(false)),
        ("locked", |layer| layer.set_flag(LayerFlag::Editable, false)),
        ("pinned", |layer| {
            layer.set_flag(LayerFlag::LockMovement, true)
        }),
    ];
    for (name, change) in changes {
        let (mut sprite, _, object) = studio.sprite(1);
        sprite.edit_layer(object, change).unwrap();
        let document = open(sprite, object);
        assert_eq!(handles(&document, MOVE, &view, None), None, "{name}");
    }
    let mut sprite = Sprite::empty(12, 10, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let nested = studio.add(&mut sprite, "Nested", (2.0, 3.0), 1);
    let document = open(sprite.clone(), nested);
    assert!(handles(&document, MOVE, &view, None).is_some());
    sprite
        .edit_layer(group, |layer| layer.set_visible(false))
        .unwrap();
    let document = open(sprite, nested);
    assert_eq!(handles(&document, MOVE, &view, None), None);

    // A frame without a cel has none; the frame with one does.
    let (mut sprite, _, object) = studio.sprite(2);
    assert!(sprite.clear_timeline_cel((1, object), None).unwrap());
    let mut document = open(sprite, object);
    document.set_frame(1);
    assert_eq!(handles(&document, MOVE, &view, None), None);
    for handle in [Handle::Move, Handle::Rotate] {
        let begun = HandleDrag::begin(
            &document,
            MOVE,
            handle,
            PIVOT,
            Instant::now(),
            studio.sources(),
        );
        assert!(begun.is_err(), "{handle:?}");
    }
    document.set_frame(0);
    assert_eq!(handles(&document, MOVE, &view, None).unwrap().frame, 0);
}

#[test]
fn smart_object_handle_geometry_clips_with_zoom_and_tiling() {
    let studio = Studio::new();
    let (mut document, _, object) = studio.host(1);
    for zoom in [0.5_f32, 2.0, 16.0] {
        for gui_scale in [1.0_f32, 2.0] {
            let view = viewport(zoom, gui_scale);
            let shown = handles(&document, MOVE, &view, None).unwrap();
            // The 3x2 cel at (2, 3) in a 12x10 sprite centred in 400x300.
            let min = [200.0 - 4.0 * zoom, 150.0 - 2.0 * zoom];
            let max = [200.0 - zoom, 150.0];
            assert_eq!(shown.body, Some(ScreenRect { min, max }), "{zoom}");
            let side = HANDLE_SIZE * gui_scale;
            let half = side * 0.5;
            let top = [(min[0] + max[0]) * 0.5, min[1] - 2.0 * side];
            assert_eq!(
                shown.rotate,
                Some(ScreenRect {
                    min: [top[0] - half, top[1] - half],
                    max: [top[0] + half, top[1] + half],
                })
            );
            assert_eq!(
                shown.scale,
                Some(ScreenRect {
                    min: [max[0] - half, max[1] - half],
                    max: [max[0] + half, max[1] + half],
                })
            );
            // Tiled copies draw no handles of their own.
            let tiled = Viewport {
                tiled: TiledAxis::Both,
                ..view
            };
            assert_eq!(handles(&document, MOVE, &tiled, None), Some(shown.clone()));

            // Screen and sprite points convert both ways.
            let size = (12, 10);
            let back = view.to_sprite(size, view.to_screen(size, (2.0, 3.0)));
            assert!((back.0 - 2.0).abs() < 1e-4 && (back.1 - 3.0).abs() < 1e-4);

            // Rotate and Scale win over the body, which the Scale handle
            // overlaps at its corner.
            assert_eq!(
                shown.hit(centre(shown.rotate.unwrap())),
                Some(Handle::Rotate)
            );
            assert_eq!(shown.hit(max), Some(Handle::Scale));
            assert_eq!(shown.hit([0.0, 0.0]), None);
        }
    }

    // Scrolled half out, the body and handles are clipped to the view.
    let mut view = viewport(16.0, 1.0);
    view.scroll = [-150.0, 0.0];
    let shown = handles(&document, MOVE, &view, None).unwrap();
    let body = shown.body.unwrap();
    assert_eq!(body.min, [0.0, 118.0]);
    assert_eq!(body.max, [34.0, 150.0]);
    assert_eq!(shown.hit([1.0, 130.0]), Some(Handle::Move));
    assert_eq!(shown.hit([-5.0, 130.0]), None);
    let rotate = shown.rotate.unwrap();
    assert_eq!((rotate.min[0], rotate.max[0]), (5.5, 14.5));
    // Scrolled away, nothing is left to grab.
    view.scroll = [-1000.0, 0.0];
    let shown = handles(&document, MOVE, &view, None).unwrap();
    assert_eq!((shown.body, shown.rotate, shown.scale), (None, None, None));

    // While the Timeline's range is in use the body is not a handle.
    let view = viewport(2.0, 1.0);
    document.set_range(Some(CelRange::of_cels([object], [0])));
    let shown = handles(&document, MOVE, &view, None).unwrap();
    assert_eq!(shown.body, None);
    assert!(shown.rotate.is_some() && shown.scale.is_some());
    let hidden_timeline = Context {
        timeline_visible: false,
        ..MOVE
    };
    let shown = handles(&document, hidden_timeline, &view, None).unwrap();
    assert!(shown.body.is_some());
}

#[test]
fn smart_object_handle_move_repositions_cached_preview() {
    let mut studio = Studio::new();
    let (document, _, object) = studio.host(1);
    let before = document.sprite().clone();
    let t0 = Instant::now();
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Move,
        (3.0, 4.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    assert_eq!(drag.handle(), Handle::Move);
    assert!(drag.previews().is_empty());

    // The cel's own pixels move; the document stays as it was.
    assert!(drag.drag(&document, (5.4, 3.0), t0 + ms(10)).unwrap());
    let first = drag.previews()[0].clone();
    assert_eq!(
        (first.layer, first.frame, first.x, first.y),
        (object, 0, 4, 2)
    );
    assert_eq!(*first.image, drawn(&before, 0, object).1);
    assert_eq!(document.sprite(), &before);
    assert_eq!(
        drag.status(),
        ":pos: 4 2 :start: 2 3 :size: 3 2 :delta: 2 -1"
    );

    // The handles follow the preview, and later moves reuse the pixels.
    let view = viewport(2.0, 1.0);
    let shown = handles(&document, MOVE, &view, Some(&drag)).unwrap();
    assert_eq!(
        shown.body.unwrap().min,
        view.to_screen((12, 10), (4.0, 2.0))
    );
    assert!(drag.drag(&document, (4.0, 6.0), t0 + ms(20)).unwrap());
    let second = &drag.previews()[0];
    assert!(Arc::ptr_eq(&first.image, &second.image));
    assert_eq!((second.x, second.y), (3, 5));
    // Moves round to the nearest pixel.
    assert!(drag.drag(&document, (3.6, 3.6), t0 + ms(30)).unwrap());
    let rounded = &drag.previews()[0];
    assert_eq!((rounded.x, rounded.y), (3, 3));
    // Moves never refine.
    assert!(!drag.poll(&document, t0 + ms(500)).unwrap());
    assert!(!drag.refined());

    // Without its source a Move still works, shifting the baked cel.
    let (mut document, _, object) = studio.host(1);
    let baked = drawn(document.sprite(), 0, object).1;
    let mut missing = Studio::new();
    missing.disk.0.clear();
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Move,
        (3.0, 4.0),
        t0,
        missing.sources(),
    )
    .unwrap();
    drag.drag(&document, (5.0, 3.0), t0 + ms(10)).unwrap();
    assert!(
        drag.commit(&mut document, missing.sources())
            .unwrap()
            .is_some()
    );
    let (area, image) = drawn(document.sprite(), 0, object);
    assert_eq!((area.x, area.y, image), (4, 2, baked));
    assert_eq!(
        data_of(&document, object).transform().frame.position,
        (4.0, 2.0)
    );

    // Rotate and Scale need the source.
    for handle in [Handle::Rotate, Handle::Scale] {
        let begun = HandleDrag::begin(&document, MOVE, handle, (3.0, 4.0), t0, missing.sources());
        let error = begun.err().unwrap();
        // The source's own failure, not a missing handle.
        assert!(
            !matches!(error, Error::Invalid("no Smart Object handles here")),
            "{handle:?}: {error}"
        );
    }
}

#[test]
fn smart_object_handle_rotate_and_scale_preserve_pivot_and_limits() {
    let mut studio = Studio::new();
    let t0 = Instant::now();
    let (mut document, _, object) = studio.host(1);
    let base = data_of(&document, object).transform();

    // The angle is measured around the pivot and wraps through 180.
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Rotate,
        around(PIVOT, 0.0, 10.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    drag.drag(&document, around(PIVOT, 90.0, 10.0), t0 + ms(10))
        .unwrap();
    assert_eq!(drag.status(), ":angle: 90.0");
    drag.drag(&document, around(PIVOT, -30.0, 4.0), t0 + ms(20))
        .unwrap();
    assert_eq!(drag.status(), ":angle: -30.0");
    drop(drag);
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Rotate,
        around(PIVOT, 170.0, 10.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    drag.drag(&document, around(PIVOT, -170.0, 10.0), t0 + ms(10))
        .unwrap();
    assert_eq!(drag.status(), ":angle: 20.0");
    drag.commit(&mut document, studio.sources())
        .unwrap()
        .unwrap();
    let turned = data_of(&document, object).transform();
    assert!((turned.frame.angle - 20.0).abs() < 1e-9);
    assert_eq!(turned.pivot, base.pivot);
    assert_eq!(turned.frame.position, base.frame.position);

    // A pivot at the top-left corner turns around that corner.
    let (mut sprite, _, object) = studio.sprite(1);
    sprite
        .edit_layer(object, |layer| {
            let data = layer.smart_object_data_mut().unwrap();
            let mut transform = data.transform();
            transform.pivot = (0.0, 0.0);
            data.set_transform(transform).unwrap();
        })
        .unwrap();
    let document = open(sprite, object);
    let corner = (2.0, 3.0);
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Rotate,
        around(corner, 0.0, 10.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    drag.drag(&document, around(corner, 90.0, 10.0), t0 + ms(10))
        .unwrap();
    assert_eq!(drag.status(), ":angle: 90.0");

    // Scale is uniform, from the pivot, with each drag's ratio in 0.05-16.
    let (document, _, _) = studio.host(1);
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Scale,
        around(PIVOT, 0.0, 10.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    let steps = [
        (around(PIVOT, 45.0, 20.0), ":scale: 200.00% 200.00%"),
        (around(PIVOT, 0.0, 0.1), ":scale: 5.00% 5.00%"),
        (around(PIVOT, 0.0, 1000.0), ":scale: 1600.00% 1600.00%"),
        (around(PIVOT, 180.0, 15.0), ":scale: 150.00% 150.00%"),
        (PIVOT, ":scale: 5.00% 5.00%"),
    ];
    for (step, (at, status)) in steps.into_iter().enumerate() {
        drag.drag(&document, at, t0 + ms(10 * (step as u64 + 1)))
            .unwrap();
        assert_eq!(drag.status(), status);
    }

    // A drag that starts on the pivot has no ratio and changes nothing.
    let (mut document, _, _) = studio.host(1);
    let mut drag =
        HandleDrag::begin(&document, MOVE, Handle::Scale, PIVOT, t0, studio.sources()).unwrap();
    drag.drag(&document, around(PIVOT, 0.0, 30.0), t0 + ms(10))
        .unwrap();
    assert_eq!(drag.status(), ":scale: 100.00% 100.00%");
    assert_eq!(drag.commit(&mut document, studio.sources()).unwrap(), None);

    // The result keeps each axis's sign and stays within 0.01-64.
    let (mut sprite, _, object) = studio.sprite(1);
    sprite
        .edit_layer(object, |layer| {
            let data = layer.smart_object_data_mut().unwrap();
            let mut transform = data.transform();
            transform.frame.scale = (-8.0, 0.1);
            data.set_transform(transform).unwrap();
        })
        .unwrap();
    sprite
        .sync_smart_object_timeline(object, &studio.source)
        .unwrap();
    let mut document = open(sprite, object);
    let pivot = data_of(&document, object).transform().pivot_point((3, 2));
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Scale,
        around(pivot, 0.0, 1.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    drag.drag(&document, around(pivot, 0.0, 0.01), t0 + ms(10))
        .unwrap();
    assert_eq!(drag.status(), ":scale: -40.00% 1.00%");
    drag.drag(&document, around(pivot, 0.0, 100.0), t0 + ms(20))
        .unwrap();
    assert_eq!(drag.status(), ":scale: -6400.00% 160.00%");
    drag.commit(&mut document, studio.sources())
        .unwrap()
        .unwrap();
    let scaled = data_of(&document, object).transform();
    assert_eq!(scaled.frame.scale, (-64.0, 1.6));
    assert_eq!(scaled.pivot, (0.5, 0.5));

    // The result depends on where the pointer ends, not on its timing.
    let mut results = Vec::new();
    for timing in [[1, 2, 3], [100, 300, 301]] {
        let (mut document, _, _) = studio.host(1);
        let mut drag = HandleDrag::begin(
            &document,
            MOVE,
            Handle::Rotate,
            around(PIVOT, 0.0, 10.0),
            t0,
            studio.sources(),
        )
        .unwrap();
        for (millis, degrees) in timing.into_iter().zip([10.0, 70.0, 45.0]) {
            drag.drag(&document, around(PIVOT, degrees, 10.0), t0 + ms(millis))
                .unwrap();
        }
        drag.poll(&document, t0 + ms(1000)).unwrap();
        assert_eq!(drag.status(), ":angle: 45.0");
        drag.commit(&mut document, studio.sources())
            .unwrap()
            .unwrap();
        results.push(document.sprite().clone());
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn smart_object_handle_fast_preview_refines_and_cancels() {
    let mut studio = Studio::new();
    let t0 = Instant::now();
    let (mut document, _, object) = studio.host(1);
    let base = data_of(&document, object).transform().frame;
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Rotate,
        around(PIVOT, 0.0, 10.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    // Nothing to draw or refine before the first move.
    assert!(!drag.poll(&document, t0 + ms(100)).unwrap());
    assert!(drag.previews().is_empty());

    // The first move draws a fast preview at once.
    let t1 = t0 + ms(100);
    assert!(drag.drag(&document, around(PIVOT, 30.0, 10.0), t1).unwrap());
    assert!(!drag.refined());
    let fast = |degrees: f64, quality: Quality| {
        expected(&studio, &document, object, 0, base.turned(degrees), quality)
    };
    assert_eq!(previewed(&drag.previews()[0]), fast(30.0, Quality::Fast));

    // Moves within 5 ms share one preview, drawn when the throttle allows.
    assert!(
        !drag
            .drag(&document, around(PIVOT, 40.0, 10.0), t1 + ms(2))
            .unwrap()
    );
    assert!(
        !drag
            .drag(&document, around(PIVOT, 60.0, 10.0), t1 + ms(4))
            .unwrap()
    );
    assert_eq!(previewed(&drag.previews()[0]), fast(30.0, Quality::Fast));
    assert!(!drag.poll(&document, t1 + ms(4)).unwrap());
    assert!(drag.poll(&document, t1 + ms(5)).unwrap());
    assert_eq!(previewed(&drag.previews()[0]), fast(60.0, Quality::Fast));
    assert!(!drag.refined());

    // After 50 ms without moves it is drawn once with RotSprite.
    let last_move = t1 + ms(4);
    assert!(!drag.poll(&document, last_move + ms(49)).unwrap());
    assert!(drag.poll(&document, last_move + ms(50)).unwrap());
    assert!(drag.refined());
    let refined = previewed(&drag.previews()[0]);
    assert_eq!(refined, fast(60.0, Quality::RotSprite));
    assert!(!drag.poll(&document, last_move + ms(200)).unwrap());

    // A new move goes back to the fast preview.
    let t2 = last_move + ms(300);
    assert!(drag.drag(&document, around(PIVOT, 60.0, 12.0), t2).unwrap());
    assert!(!drag.refined());
    assert!(drag.poll(&document, t2 + ms(50)).unwrap());
    assert!(drag.refined());

    // Committing draws what the refined preview showed.
    drag.commit(&mut document, studio.sources())
        .unwrap()
        .unwrap();
    assert_eq!(drawn(document.sprite(), 0, object), refined);

    // Esc during refinement drops the drag: nothing stays, not even an
    // override or an undo step.
    let (mut document, _, object) = studio.host(2);
    let before = document.sprite().clone();
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Rotate,
        around(PIVOT, 0.0, 10.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    drag.drag(&document, around(PIVOT, 30.0, 10.0), t0 + ms(10))
        .unwrap();
    drag.poll(&document, t0 + ms(30)).unwrap();
    drop(drag);
    assert_eq!(document.sprite(), &before);
    assert!(data_of(&document, object).frame_overrides().is_empty());
    assert!(document.undo().is_none());

    // Ctrl+Z cancels the drag first, then undoes the step before it.
    let moved = {
        let mut drag = HandleDrag::begin(
            &document,
            MOVE,
            Handle::Move,
            (3.0, 4.0),
            t0,
            studio.sources(),
        )
        .unwrap();
        drag.drag(&document, (4.0, 4.0), t0 + ms(10)).unwrap();
        drag.commit(&mut document, studio.sources())
            .unwrap()
            .unwrap();
        document.sprite().clone()
    };
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Scale,
        around(PIVOT, 0.0, 10.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    drag.drag(&document, around(PIVOT, 0.0, 20.0), t0 + ms(10))
        .unwrap();
    drop(drag);
    assert_eq!(document.sprite(), &moved);
    assert!(document.undo().is_some());
    assert_eq!(document.sprite(), &before);
    assert!(document.undo().is_none());
    assert!(document.redo().is_some());
    assert_eq!(document.sprite(), &moved);
    assert!(document.redo().is_none());
}

#[test]
fn smart_object_handle_drag_records_one_step_and_zero_delta_none() {
    let mut studio = Studio::new();
    let t0 = Instant::now();

    // A click, or a move of less than half a pixel, changes nothing, even
    // where a change would add a frame override.
    for frames in [1, 3] {
        let (mut document, _, object) = studio.host(frames);
        let before = document.sprite().clone();
        for (handle, to) in [
            (Handle::Move, None),
            (Handle::Move, Some((3.4, 3.6))),
            (Handle::Rotate, Some(around(PIVOT, 0.0, 20.0))),
            (Handle::Scale, Some(around(PIVOT, 0.0, 10.0))),
        ] {
            let start = around(PIVOT, 0.0, 10.0);
            let mut drag =
                HandleDrag::begin(&document, MOVE, handle, start, t0, studio.sources()).unwrap();
            if let Some(to) = to {
                drag.drag(&document, to, t0 + ms(10)).unwrap();
                drag.drag(&document, start, t0 + ms(20)).unwrap();
                drag.drag(&document, to, t0 + ms(30)).unwrap();
            }
            if handle == Handle::Move && to.is_some() {
                drag.drag(&document, (start.0 + 0.4, start.1 - 0.4), t0 + ms(40))
                    .unwrap();
                assert_eq!(
                    drag.status(),
                    ":pos: 2 3 :start: 2 3 :size: 3 2 :delta: 0 0"
                );
            }
            assert_eq!(
                drag.commit(&mut document, studio.sources()).unwrap(),
                None,
                "{handle:?} in {frames} frames"
            );
            assert_eq!(document.sprite(), &before);
            assert!(data_of(&document, object).frame_overrides().is_empty());
            assert!(document.undo().is_none());
        }
    }

    // Each handle commits one undo step that redo replays.
    let handles = [
        (Handle::Move, (3.0, 4.0), (6.0, 2.0)),
        (
            Handle::Rotate,
            around(PIVOT, 0.0, 10.0),
            around(PIVOT, -90.0, 10.0),
        ),
        (
            Handle::Scale,
            around(PIVOT, 0.0, 10.0),
            around(PIVOT, 0.0, 30.0),
        ),
    ];
    for (handle, start, end) in handles {
        let (mut document, _, object) = studio.host(1);
        let before = document.sprite().clone();
        let mut drag =
            HandleDrag::begin(&document, MOVE, handle, start, t0, studio.sources()).unwrap();
        for step in 1..=5u32 {
            let part = f64::from(step) / 5.0;
            let at = (
                start.0 + (end.0 - start.0) * part,
                start.1 + (end.1 - start.1) * part,
            );
            drag.drag(&document, at, t0 + ms(u64::from(step) * 10))
                .unwrap();
        }
        let status = drag.status();
        assert!(
            drag.commit(&mut document, studio.sources())
                .unwrap()
                .is_some()
        );
        let after = document.sprite().clone();
        assert_ne!(&after, &before, "{handle:?}");
        let frame = data_of(&document, object).transform().frame;
        match handle {
            Handle::Move => {
                assert_eq!(status, ":pos: 5 1 :start: 2 3 :size: 3 2 :delta: 3 -2");
                assert_eq!(frame.position, (5.0, 1.0));
            }
            Handle::Rotate => {
                assert_eq!(status, ":angle: -90.0");
                assert_eq!(frame.angle, -90.0);
            }
            Handle::Scale => {
                assert_eq!(status, ":scale: 300.00% 300.00%");
                assert_eq!(frame.scale, (3.0, 3.0));
            }
        }
        assert!(document.undo().is_some());
        assert_eq!(document.sprite(), &before);
        assert!(document.undo().is_none());
        assert!(document.redo().is_some());
        assert_eq!(document.sprite(), &after);
    }

    // On a sprite with several frames a Move changes only the active
    // frame, through its override.
    let (mut document, _, object) = studio.host(3);
    document.set_frame(1);
    let before = document.sprite().clone();
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Move,
        (3.0, 4.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    assert_eq!(handles_frame(&document), 1);
    drag.drag(&document, (5.0, 5.0), t0 + ms(10)).unwrap();
    drag.commit(&mut document, studio.sources())
        .unwrap()
        .unwrap();
    let data = data_of(&document, object);
    assert_eq!(data.transform().frame.position, (2.0, 3.0));
    assert_eq!(data.frame_override(1).unwrap().position, (4.0, 4.0));
    assert_eq!(data.frame_overrides().len(), 1);
    for frame in [0, 2] {
        assert_eq!(
            drawn(document.sprite(), frame, object),
            drawn(&before, frame, object)
        );
    }
    let (area, _) = drawn(document.sprite(), 1, object);
    assert_eq!((area.x, area.y), (4, 4));

    // On one frame, a Move shifts the layer transform and any frame 0
    // override with it.
    let (mut sprite, _, object) = studio.sprite(1);
    sprite
        .edit_layer(object, |layer| {
            let data = layer.smart_object_data_mut().unwrap();
            let mut first = data.transform().frame;
            first.position = (5.0, 4.0);
            data.set_frame_override(0, Some(first)).unwrap();
        })
        .unwrap();
    sprite
        .sync_smart_object_timeline(object, &studio.source)
        .unwrap();
    let mut document = open(sprite, object);
    let mut drag = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Move,
        (6.0, 5.0),
        t0,
        studio.sources(),
    )
    .unwrap();
    drag.drag(&document, (7.0, 7.0), t0 + ms(10)).unwrap();
    drag.commit(&mut document, studio.sources())
        .unwrap()
        .unwrap();
    let data = data_of(&document, object);
    assert_eq!(data.transform().frame.position, (3.0, 5.0));
    assert_eq!(data.frame_override(0).unwrap().position, (6.0, 6.0));
    let (area, _) = drawn(document.sprite(), 0, object);
    assert_eq!((area.x, area.y), (6, 6));
}

fn handles_frame(document: &Document) -> u16 {
    handles(document, MOVE, &viewport(1.0, 1.0), None)
        .unwrap()
        .frame
}

#[test]
fn smart_object_handle_range_uses_each_objects_base_transform() {
    let mut studio = Studio::new();
    let t0 = Instant::now();
    // Two frames; a plain layer, a group holding Smart Object B at (6, 5),
    // and the active Smart Object A at (2, 3).
    let build = |studio: &Studio| {
        let mut sprite = Sprite::empty(12, 10, Depth::Rgba).unwrap();
        sprite.append_frame(100).unwrap();
        sprite.append_frame(100).unwrap();
        let plain = sprite.add_layer(Layer::image("Plain"), 0).unwrap();
        for frame in 0..2 {
            let image = Image::blank(12, 10, Depth::Rgba, 0).unwrap();
            sprite.set_cel(frame, plain, Cel::image(image)).unwrap();
        }
        let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
        let b = studio.add(&mut sprite, "B", (6.0, 5.0), 1);
        let a = studio.add(&mut sprite, "A", (2.0, 3.0), 0);
        (open(sprite, a), plain, group, a, b)
    };
    let rotate = |studio: &mut Studio, document: &mut Document, context: Context| {
        let mut drag = HandleDrag::begin(
            document,
            context,
            Handle::Rotate,
            around(PIVOT, 0.0, 10.0),
            t0,
            studio.sources(),
        )
        .unwrap();
        drag.drag(document, around(PIVOT, 90.0, 10.0), t0 + ms(10))
            .unwrap();
        let previews: Vec<(LayerId, u16)> = drag
            .previews()
            .iter()
            .map(|preview| (preview.layer, preview.frame))
            .collect();
        drag.commit(document, studio.sources()).unwrap().unwrap();
        previews
    };
    let turned = |position: (f64, f64)| {
        SmartTransform::Rotate(90.0).frame(FrameTransform {
            position,
            ..FrameTransform::default()
        })
    };

    // A layer range over the group expands to B in every frame; the anchor
    // joins with its active cel. Each object turns from its own transform,
    // and only the active frame previews.
    let (mut document, plain, group, a, b) = build(&studio);
    let plain_before = drawn(document.sprite(), 0, plain);
    document.set_range(Some(CelRange::of_layers([group])));
    let previews = rotate(&mut studio, &mut document, MOVE);
    assert_eq!(previews.len(), 2);
    assert!(previews.contains(&(a, 0)) && previews.contains(&(b, 0)));
    let a_data = data_of(&document, a);
    assert_eq!(a_data.frame_overrides().len(), 1);
    assert_eq!(a_data.frame_override(0), Some(turned((2.0, 3.0))));
    for frame in [0, 1] {
        assert_eq!(
            data_of(&document, b).frame_override(frame),
            Some(turned((6.0, 5.0)))
        );
    }
    assert_eq!(drawn(document.sprite(), 0, plain), plain_before);
    // One undo step undoes every object.
    assert!(document.undo().is_some());
    assert!(data_of(&document, a).frame_overrides().is_empty());
    assert!(data_of(&document, b).frame_overrides().is_empty());

    // A cel range elsewhere still includes the anchor's active cel.
    let (mut document, _, _, a, b) = build(&studio);
    document.set_range(Some(CelRange::of_cels([b], [1])));
    let previews = rotate(&mut studio, &mut document, MOVE);
    assert_eq!(previews, [(a, 0)]);
    let (a_data, b_data) = (data_of(&document, a), data_of(&document, b));
    assert_eq!(a_data.frame_overrides().len(), 1);
    assert_eq!(a_data.frame_override(0), Some(turned((2.0, 3.0))));
    assert_eq!(b_data.frame_overrides().len(), 1);
    assert_eq!(b_data.frame_override(1), Some(turned((6.0, 5.0))));

    // A frame range takes every Smart Object in those frames.
    let (mut document, _, _, a, b) = build(&studio);
    document.set_frame(1);
    document.set_range(Some(CelRange::of_frames([1])));
    let previews = rotate(&mut studio, &mut document, MOVE);
    assert_eq!(previews.len(), 2);
    assert!(previews.contains(&(a, 1)) && previews.contains(&(b, 1)));
    for layer in [a, b] {
        let data = data_of(&document, layer);
        assert_eq!(data.frame_overrides().len(), 1, "{layer:?}");
        assert!(data.frame_override(1).is_some());
    }

    // The anchor selected on another frame also turns on the active one.
    let (mut document, _, _, a, _) = build(&studio);
    document.set_range(Some(CelRange::of_cels([a], [1])));
    assert_eq!(rotate(&mut studio, &mut document, MOVE), [(a, 0)]);
    for frame in [0, 1] {
        assert_eq!(
            data_of(&document, a).frame_override(frame),
            Some(turned((2.0, 3.0)))
        );
    }

    // A selected group takes all its children, even when one of them is
    // selected too; on one frame the range still writes overrides.
    let mut sprite = Sprite::empty(12, 10, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    let group = sprite.add_layer(Layer::group("Group"), 0).unwrap();
    let b = studio.add(&mut sprite, "B", (6.0, 5.0), 1);
    let c = studio.add(&mut sprite, "C", (1.0, 1.0), 1);
    let a = studio.add(&mut sprite, "A", (2.0, 3.0), 0);
    let mut document = open(sprite, a);
    document.set_range(Some(CelRange::of_layers([group, b])));
    rotate(&mut studio, &mut document, MOVE);
    for (layer, position) in [(a, (2.0, 3.0)), (b, (6.0, 5.0)), (c, (1.0, 1.0))] {
        let data = data_of(&document, layer);
        assert_eq!(data.frame_override(0), Some(turned(position)), "{layer:?}");
        assert_eq!(data.transform().frame.angle, 0.0, "{layer:?}");
    }

    // Explicit frames skip those without a cel.
    let (mut sprite, _, _, a, _) = {
        let (document, plain, group, a, b) = build(&studio);
        (document.sprite().clone(), plain, group, a, b)
    };
    assert!(sprite.clear_timeline_cel((1, a), None).unwrap());
    let mut document = open(sprite, a);
    let targets = [(a, vec![0, 1])];
    document
        .session_mut()
        .transform_smart_objects(
            TransformScope::Frames(&targets),
            SmartTransform::Rotate(90.0),
            studio.sources(),
        )
        .unwrap()
        .unwrap();
    let data = data_of(&document, a);
    assert_eq!(data.frame_override(0), Some(turned((2.0, 3.0))));
    assert_eq!(data.frame_overrides().len(), 1);

    // Moving is not offered while a range is in use.
    document.set_range(Some(CelRange::of_frames([0])));
    let begun = HandleDrag::begin(
        &document,
        MOVE,
        Handle::Move,
        (3.0, 4.0),
        t0,
        studio.sources(),
    );
    assert!(begun.is_err());

    // Without a range, or with the Timeline hidden, only the active cel
    // changes.
    for range in [false, true] {
        let (mut document, _, group, a, b) = build(&studio);
        let context = match range {
            true => {
                document.set_range(Some(CelRange::of_layers([group])));
                Context {
                    timeline_visible: false,
                    ..MOVE
                }
            }
            false => MOVE,
        };
        let previews = rotate(&mut studio, &mut document, context);
        assert_eq!(previews, [(a, 0)]);
        let a_data = data_of(&document, a);
        assert_eq!(a_data.frame_overrides().len(), 1);
        assert_eq!(a_data.frame_override(0), Some(turned((2.0, 3.0))));
        assert!(data_of(&document, b).frame_overrides().is_empty());
    }
}

#[test]
fn smart_object_handle_drag_keeps_zoom_and_scroll_available() {
    let mut studio = Studio::new();
    let t0 = Instant::now();
    for (handle, start, end) in [
        (Handle::Move, (3.0, 4.0), (5.0, 4.0)),
        (
            Handle::Rotate,
            around(PIVOT, 0.0, 10.0),
            around(PIVOT, 90.0, 10.0),
        ),
        (
            Handle::Scale,
            around(PIVOT, 0.0, 10.0),
            around(PIVOT, 0.0, 20.0),
        ),
    ] {
        let (document, _, object) = studio.host(2);
        let mut drag =
            HandleDrag::begin(&document, MOVE, handle, start, t0, studio.sources()).unwrap();
        drag.drag(&document, end, t0 + ms(10)).unwrap();
        for action in [WheelAction::Zoom, WheelAction::Scroll] {
            assert!(HandleDrag::wheel_allowed(action), "{action:?}");
        }
        for action in [WheelAction::Frame, WheelAction::Layer, WheelAction::Tool] {
            assert!(!HandleDrag::wheel_allowed(action), "{action:?}");
        }

        // Zooming or scrolling mid-drag moves the handles with the view
        // and keeps the preview.
        let preview = drag.previews()[0].clone();
        let bounds = (f64::from(preview.x), f64::from(preview.y));
        for (zoom, scroll) in [(1.0, [0.0, 0.0]), (4.0, [0.0, 0.0]), (4.0, [30.0, -20.0])] {
            let view = Viewport {
                scroll,
                ..viewport(zoom, 1.0)
            };
            let shown = handles(&document, MOVE, &view, Some(&drag)).unwrap();
            assert_eq!(shown.layer, object);
            assert_eq!(shown.body.unwrap().min, view.to_screen((12, 10), bounds));
            assert_eq!(drag.previews()[0], preview);
        }
        assert_eq!(document.frame(), 0);
        assert_eq!(document.layer(), Some(object));
    }
}
