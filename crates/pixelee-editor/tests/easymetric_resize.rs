// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::user_data::PropertyValue;
use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Slice, SliceBounds, SliceKey, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::easymetric::{
    BASE, BLOCK_LAYOUT_LABEL, BlockPlan, DEPTH, EASY_START_LABEL, NewObject, OBJECT_PROPERTY,
    PaintedBox, RESIZE_FACES_LABEL, RESIZE_MODEL_LABEL, RESIZE_OBJECTS_LABEL, RESIZE_SHEET_LABEL,
    ROOT_KEY, ResizeMode, TEXTURE, UNIFY_LABEL, atlas_size, band_y, block_tip, box_face_sizes,
    model_box, model_size_prompt, model_size_tip, needs_unify, object_groups, object_layers,
    object_meta, object_rects, object_sizes, painted_box, unify_tip,
};
use pixelee_model3d::Face;

const RED: Rgba = [255, 0, 0, 255];
const GREEN: Rgba = [0, 255, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];
const YELLOW: Rgba = [255, 255, 0, 255];
const GREY: Rgba = [128, 128, 128, 255];
const CLEAR: Rgba = [0; 4];

#[derive(Clone, Copy)]
enum Sheet {
    Base,
    Texture,
    Depth,
}

/// A set-up root model of `model` size with blank Depth, Base and Texture sheets on `frames`
/// frames.
fn root(model: [u32; 3], frames: usize) -> Sprite {
    let layout = box_face_sizes(model).layout();
    let sheet = layout.sheet_size();
    let (w, h) = (sheet.w as u16, sheet.h as u16);
    let mut sprite = Sprite::empty(w, h, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    for name in [DEPTH, BASE, TEXTURE] {
        let id = sprite.add_layer(Layer::image(name), 0).unwrap();
        for frame in 0..frames as u16 {
            let blank = Image::blank(w, h, Depth::Rgba, 0).unwrap();
            sprite.set_cel(frame, id, Cel::image(blank)).unwrap();
        }
    }
    for face in Face::ALL {
        let rect = layout.face_rect(face);
        let mut slice = Slice::with_keys(face.slice_name(), vec![SliceKey::new(0, bounds(rect))]);
        slice.set_color(Some(face.color()));
        sprite.add_slice(slice);
    }
    sprite
}

fn bounds(rect: Rect) -> SliceBounds {
    SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h))
}

fn open_doc(sprite: &Sprite) -> Document {
    Document::new(Project::new(sprite.clone()))
}

fn named(name: &str) -> NewObject {
    NewObject {
        name: name.to_owned(),
        block: None,
    }
}

fn with_objects(sprite: &Sprite, names: &[&str]) -> Sprite {
    let mut document = open_doc(sprite);
    for name in names {
        document.new_surface_object(&named(name)).unwrap();
    }
    document.sprite().clone()
}

fn layer(sprite: &Sprite, key: &str, sheet: Sheet) -> LayerId {
    let layers = object_layers(sprite, key);
    match sheet {
        Sheet::Base => layers.base,
        Sheet::Texture => layers.texture,
        Sheet::Depth => layers.depth,
    }
    .unwrap()
}

/// One pixel of an object's sheet face, at face coordinates.
fn read(sprite: &Sprite, key: &str, sheet: Sheet, frame: u16, face: Face, u: i32, v: i32) -> Rgba {
    let rect = object_rects(sprite, key)[face.index()];
    assert!(
        u < i32::from(rect.w) && v < i32::from(rect.h),
        "outside {face:?}"
    );
    let cel = sprite.cel(frame, layer(sprite, key, sheet)).expect("cel");
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    let x = rect.x + u - i32::from(cel.x);
    let y = rect.y + v - i32::from(cel.y);
    image.pixel(x as u16, y as u16).unwrap().try_into().unwrap()
}

/// A face's pixels, row by row.
fn face(sprite: &Sprite, key: &str, sheet: Sheet, frame: u16, face: Face) -> Vec<Vec<Rgba>> {
    let rect = object_rects(sprite, key)[face.index()];
    (0..i32::from(rect.h))
        .map(|v| {
            (0..i32::from(rect.w))
                .map(|u| read(sprite, key, sheet, frame, face, u, v))
                .collect()
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn paint(
    sprite: &mut Sprite,
    key: &str,
    sheet: Sheet,
    frame: u16,
    face: Face,
    u: i32,
    v: i32,
    rgba: Rgba,
) {
    let id = layer(sprite, key, sheet);
    let rect = object_rects(sprite, key)[face.index()];
    let cel = sprite.cel(frame, id).unwrap().clone();
    let CelData::Pixels(mut image) = cel.data.clone() else {
        panic!("not a pixel cel");
    };
    let x = rect.x + u - i32::from(cel.x);
    let y = rect.y + v - i32::from(cel.y);
    assert!(
        image.pixel(x as u16, y as u16).is_some(),
        "{key} {face:?} {u},{v} at {x},{y}"
    );
    image.set_pixel(x as u16, y as u16, &rgba);
    let cel = Cel {
        data: CelData::Pixels(image),
        ..cel
    };
    sprite.set_cel(frame, id, cel).unwrap();
}

fn label(doc: &Document) -> Option<&str> {
    doc.session().undo_label()
}

fn error(result: pixelee_codecs::Result<impl Sized>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

fn canvas(sprite: &Sprite) -> (u32, u32) {
    (u32::from(sprite.width), u32::from(sprite.height))
}

fn group_id(sprite: &Sprite, key: &str) -> LayerId {
    object_groups(sprite)
        .into_iter()
        .find(|(_, meta)| meta.key == key)
        .unwrap()
        .0
}

fn meta_text(sprite: &Sprite, key: &str) -> String {
    let layer = sprite.layer(group_id(sprite, key)).unwrap();
    match layer
        .user_data()
        .user_properties()
        .unwrap()
        .get(OBJECT_PROPERTY)
    {
        Some(PropertyValue::String(text)) => text.clone(),
        other => panic!("meta {other:?}"),
    }
}

/// Gives the object `key` the faces of `size`, in its band, and the offset `offset`, like a file
/// from before the shared model size.
fn make_legacy(sprite: &mut Sprite, key: &str, size: [u32; 3], offset: [i32; 3]) {
    let band = band_y(sprite, key);
    let layout = box_face_sizes(size).layout();
    for f in Face::ALL {
        let name = format!("{key}:{}", f.slice_name());
        let index = sprite
            .slices()
            .iter()
            .position(|slice| slice.name() == name)
            .unwrap();
        let rect = layout.face_rect(f);
        let rect = Rect {
            y: rect.y + band,
            ..rect
        };
        sprite
            .edit_slice(index, |slice| slice.set_key(SliceKey::new(0, bounds(rect))))
            .unwrap();
    }
    let id = group_id(sprite, key);
    let layer = sprite.layer(id).unwrap();
    let mut meta = object_meta(layer).unwrap();
    meta.offset = offset;
    let mut data = layer.user_data().clone();
    data.set_user_property(OBJECT_PROPERTY, PropertyValue::String(meta.to_string()))
        .unwrap();
    sprite
        .edit_layer(id, |layer| layer.set_user_data(data))
        .unwrap();
}

/// A legacy layer `name` with one `w` × `h` cel at (`x`, `y`) whose top-left pixel is `marker`.
fn legacy_layer(sprite: &mut Sprite, name: &str, w: u16, h: u16, at: (i16, i16), marker: Rgba) {
    let id = sprite.add_layer(Layer::image(name), 0).unwrap();
    let mut image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
    image.set_pixel(0, 0, &marker);
    image.set_pixel(w - 1, h - 1, &marker);
    let cel = Cel {
        x: at.0,
        y: at.1,
        ..Cel::image(image)
    };
    sprite.set_cel(0, id, cel).unwrap();
}

fn cel_image(sprite: &Sprite, name: &str) -> (i16, i16, Image) {
    let layer = sprite
        .layers()
        .iter()
        .find(|layer| layer.name() == name)
        .unwrap();
    let cel = sprite.cel(0, layer.id()).unwrap();
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    (cel.x, cel.y, image.clone())
}

fn slice_rect(sprite: &Sprite, name: &str) -> Rect {
    let slice = sprite
        .slices()
        .iter()
        .find(|slice| slice.name() == name)
        .unwrap_or_else(|| panic!("no slice {name}"));
    let bounds = slice.key_at(0).unwrap().bounds();
    Rect {
        x: bounds.x(),
        y: bounds.y(),
        w: bounds.width() as u16,
        h: bounds.height() as u16,
    }
}

fn rect(x: i32, y: i32, w: u16, h: u16) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn surface_link_dims_propagates_correct_axes() {
    // Shared sheets: the face sets its two model sides and every face follows (Keep).
    let mut base = root([6, 4, 2], 1);
    paint(&mut base, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 0, RED);
    paint(&mut base, ROOT_KEY, Sheet::Base, 0, Face::Back, 0, 0, GREEN);
    let mut doc = open_doc(&base);
    assert!(
        doc.link_surface_dims(ROOT_KEY, Face::Front, 8, 5)
            .unwrap()
            .is_some()
    );
    assert_eq!(label(&doc), Some(RESIZE_SHEET_LABEL));
    assert_eq!(
        object_sizes(doc.sprite(), ROOT_KEY),
        box_face_sizes([8, 5, 2])
    );
    assert_eq!(canvas(doc.sprite()), atlas_size(doc.sprite()));
    // X 6 → 8 shifts by 1 on both sides; Y 4 → 5 adds the row at the bottom.
    let s = doc.sprite();
    assert_eq!(read(s, ROOT_KEY, Sheet::Base, 0, Face::Front, 1, 0), RED);
    assert_eq!(read(s, ROOT_KEY, Sheet::Base, 0, Face::Back, 1, 0), GREEN);
    assert_eq!(read(s, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 0), CLEAR);

    // TOP and DOWN set X and Z, RIGHT and LEFT set Z and Y; the third side is kept.
    let cases = [
        (Face::Top, 3, 7, [3, 5, 7]),
        (Face::Down, 4, 1, [4, 5, 1]),
        (Face::Right, 6, 2, [4, 2, 6]),
        (Face::Left, 3, 9, [4, 9, 3]),
        (Face::Back, 5, 6, [5, 6, 3]),
    ];
    for (f, w, h, model) in cases {
        doc.link_surface_dims(ROOT_KEY, f, w, h).unwrap().unwrap();
        assert_eq!(
            object_sizes(doc.sprite(), ROOT_KEY),
            box_face_sizes(model),
            "{f:?}"
        );
        assert_eq!(model_box(doc.sprite()), model);
    }
    // Sides clamp to 1..=256.
    doc.link_surface_dims(ROOT_KEY, Face::Right, 0, 300)
        .unwrap()
        .unwrap();
    assert_eq!(model_box(doc.sprite()), [5, 256, 1]);
    // The same size again changes nothing.
    assert!(
        doc.link_surface_dims(ROOT_KEY, Face::Left, 1, 256)
            .unwrap()
            .is_none()
    );
    // Each step undoes on its own.
    for _ in 0..7 {
        assert!(doc.undo().is_some());
    }
    assert!(*doc.sprite() == base);

    // With objects, every object follows, from either scope, as "Resize Easymetric Objects".
    let objects = with_objects(&root([6, 4, 2], 1), &["A"]);
    let mut doc = open_doc(&objects);
    doc.link_surface_dims("A", Face::Top, 2, 5)
        .unwrap()
        .unwrap();
    assert_eq!(label(&doc), Some(RESIZE_OBJECTS_LABEL));
    for key in [ROOT_KEY, "A"] {
        assert_eq!(object_sizes(doc.sprite(), key), box_face_sizes([2, 4, 5]));
    }
    assert_eq!(canvas(doc.sprite()), atlas_size(doc.sprite()));
    assert_eq!(
        error(doc.link_surface_dims("Nope", Face::Top, 2, 2)),
        "no such object"
    );

    // A legacy object is unified in the same step.
    let mut legacy = objects.clone();
    make_legacy(&mut legacy, "A", [2, 2, 2], [1, 0, 0]);
    let mut doc = open_doc(&legacy);
    doc.link_surface_dims(ROOT_KEY, Face::Front, 7, 4)
        .unwrap()
        .unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert_eq!(model_box(doc.sprite()), [7, 4, 2]);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == legacy);

    // Legacy per-face layers: slices are resized in place, cels at their top left.
    let mut faces = Sprite::empty(10, 8, Depth::Rgba).unwrap();
    faces.append_frame(100).unwrap();
    legacy_layer(&mut faces, "Surface_FRONT_Base", 6, 6, (2, 1), RED);
    legacy_layer(&mut faces, "Surface_RIGHT_Base", 4, 6, (0, 0), BLUE);
    legacy_layer(&mut faces, DEPTH, 10, 8, (0, 0), GREY);
    let mut slice = Slice::with_keys(
        "surface_front",
        vec![SliceKey::new(0, bounds(rect(2, 1, 6, 6)))],
    );
    slice.set_color(None);
    faces.add_slice(slice);
    let mut doc = open_doc(&faces);
    doc.link_surface_dims(ROOT_KEY, Face::Front, 5, 3)
        .unwrap()
        .unwrap();
    assert_eq!(label(&doc), Some(RESIZE_FACES_LABEL));
    let s = doc.sprite();
    // X 5 and Y 3 from FRONT; Z 4 from the RIGHT layer's cel.
    assert_eq!(slice_rect(s, "surface_front"), rect(2, 1, 5, 3));
    assert_eq!(slice_rect(s, "TOP"), rect(0, 0, 5, 4));
    assert_eq!(slice_rect(s, "DOWN"), rect(0, 0, 5, 4));
    assert_eq!(slice_rect(s, "BACK"), rect(0, 0, 5, 3));
    assert_eq!(slice_rect(s, "RIGHT"), rect(0, 0, 4, 3));
    assert_eq!(slice_rect(s, "LEFT"), rect(0, 0, 4, 3));
    assert_eq!(s.slices().len(), 6);
    assert_eq!(canvas(s), (10, 8));
    let (x, y, front) = cel_image(s, "Surface_FRONT_Base");
    assert_eq!(((x, y), front.width(), front.height()), ((2, 1), 5, 3));
    assert_eq!(
        <[u8; 4]>::try_from(front.pixel(0, 0).unwrap()).unwrap(),
        RED
    );
    assert_eq!(front.to_bytes().chunks(4).filter(|p| p[3] != 0).count(), 1);
    let (_, _, right) = cel_image(s, "Surface_RIGHT_Base");
    assert_eq!((right.width(), right.height()), (4, 3));
    let (_, _, depth) = cel_image(s, DEPTH);
    assert_eq!((depth.width(), depth.height()), (5, 4));
    // The canvas grows to hold a wider face, and never shrinks.
    doc.link_surface_dims(ROOT_KEY, Face::Top, 12, 2)
        .unwrap()
        .unwrap();
    assert_eq!(canvas(doc.sprite()), (14, 8));
    assert_eq!(slice_rect(doc.sprite(), "surface_front"), rect(2, 1, 12, 3));
    doc.link_surface_dims(ROOT_KEY, Face::Top, 1, 1)
        .unwrap()
        .unwrap();
    assert_eq!(canvas(doc.sprite()), (14, 8));
    assert!(doc.undo().is_some());
    assert!(doc.undo().is_some());
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == faces);
    // A face without a slice grows the canvas too.
    let mut doc = open_doc(&faces);
    doc.link_surface_dims(ROOT_KEY, Face::Right, 11, 2)
        .unwrap()
        .unwrap();
    assert_eq!(canvas(doc.sprite()), (11, 11));
    assert_eq!(slice_rect(doc.sprite(), "RIGHT"), rect(0, 0, 11, 2));
}

#[test]
fn surface_resize_keeps_or_stretches_all_frames() {
    let mut base = with_objects(&root([8, 4, 2], 2), &["A"]);
    paint(&mut base, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 0, RED);
    paint(&mut base, ROOT_KEY, Sheet::Base, 0, Face::Back, 0, 0, GREEN);
    paint(
        &mut base,
        ROOT_KEY,
        Sheet::Texture,
        1,
        Face::Front,
        0,
        0,
        BLUE,
    );
    paint(&mut base, ROOT_KEY, Sheet::Depth, 0, Face::Left, 1, 0, GREY);
    paint(&mut base, "A", Sheet::Base, 1, Face::Front, 7, 3, YELLOW);
    let texture = layer(&base, ROOT_KEY, Sheet::Texture);
    assert!(base.clear_timeline_cel((0, texture), None).unwrap());

    // Keep, odd growth: the new column is at the high X index in every view.
    let mut doc = open_doc(&base);
    doc.resize_surface_model([9, 4, 2], ResizeMode::Keep)
        .unwrap()
        .unwrap();
    assert_eq!(label(&doc), Some(RESIZE_MODEL_LABEL));
    let s = doc.sprite().clone();
    for key in [ROOT_KEY, "A"] {
        assert_eq!(object_sizes(&s, key), box_face_sizes([9, 4, 2]));
    }
    assert_eq!(canvas(&s), atlas_size(&s));
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 0), RED);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Front, 8, 0), CLEAR);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Back, 1, 0), GREEN);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Back, 0, 0), CLEAR);
    assert_eq!(
        read(&s, ROOT_KEY, Sheet::Texture, 1, Face::Front, 0, 0),
        BLUE
    );
    assert_eq!(read(&s, ROOT_KEY, Sheet::Depth, 0, Face::Left, 1, 0), GREY);
    assert_eq!(read(&s, "A", Sheet::Base, 1, Face::Front, 7, 3), YELLOW);
    assert!(s.cel(0, texture).is_none());

    // Keep, odd shrink: the low X index goes, so 8 → 9 → 8 moves the drawing one index down.
    doc.resize_surface_model([8, 4, 2], ResizeMode::Keep)
        .unwrap()
        .unwrap();
    let s = doc.sprite().clone();
    assert!(
        face(&s, ROOT_KEY, Sheet::Base, 0, Face::Front)[0]
            .iter()
            .all(|p| *p == CLEAR)
    );
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Back, 1, 0), GREEN);
    assert_eq!(read(&s, "A", Sheet::Base, 1, Face::Front, 6, 3), YELLOW);
    assert!(doc.undo().is_some());
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == base);

    // Keep, even growth: centred, on every view and frame.
    doc.resize_surface_model([8, 8, 2], ResizeMode::Keep)
        .unwrap()
        .unwrap();
    let s = doc.sprite().clone();
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 2), RED);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Back, 0, 2), GREEN);
    assert_eq!(
        read(&s, ROOT_KEY, Sheet::Texture, 1, Face::Front, 0, 2),
        BLUE
    );
    assert_eq!(read(&s, ROOT_KEY, Sheet::Depth, 0, Face::Left, 1, 2), GREY);
    assert_eq!(read(&s, "A", Sheet::Base, 1, Face::Front, 7, 5), YELLOW);
    assert!(doc.undo().is_some());

    // Stretch samples in model space, so opposite faces duplicate the same model pixels.
    let mut slab = base.clone();
    paint(&mut slab, ROOT_KEY, Sheet::Base, 0, Face::Left, 0, 0, RED);
    paint(&mut slab, ROOT_KEY, Sheet::Base, 0, Face::Left, 1, 0, BLUE);
    paint(&mut slab, ROOT_KEY, Sheet::Base, 0, Face::Right, 0, 0, BLUE);
    paint(&mut slab, ROOT_KEY, Sheet::Base, 0, Face::Right, 1, 0, RED);
    paint(&mut slab, "A", Sheet::Base, 1, Face::Left, 0, 3, GREEN);
    paint(&mut slab, ROOT_KEY, Sheet::Base, 0, Face::Down, 0, 0, BLUE);
    paint(&mut slab, ROOT_KEY, Sheet::Base, 0, Face::Down, 0, 1, RED);
    let mut doc = open_doc(&slab);
    doc.resize_surface_model([8, 4, 3], ResizeMode::Stretch)
        .unwrap()
        .unwrap();
    let s = doc.sprite().clone();
    assert_eq!(
        face(&s, ROOT_KEY, Sheet::Base, 0, Face::Left)[0],
        [RED, BLUE, BLUE]
    );
    assert_eq!(
        face(&s, ROOT_KEY, Sheet::Base, 0, Face::Right)[0],
        [BLUE, BLUE, RED]
    );
    // DOWN runs Z backwards on v.
    let down: Vec<Rgba> = face(&s, ROOT_KEY, Sheet::Base, 0, Face::Down)
        .iter()
        .map(|row| row[0])
        .collect();
    assert_eq!(down, [BLUE, BLUE, RED]);
    assert_eq!(
        face(&s, "A", Sheet::Base, 1, Face::Left)[3],
        [GREEN, CLEAR, CLEAR]
    );
    // Unchanged axes sample one to one.
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 0), RED);
    assert_eq!(
        read(&s, ROOT_KEY, Sheet::Texture, 1, Face::Front, 0, 0),
        BLUE
    );
    assert_eq!(read(&s, ROOT_KEY, Sheet::Depth, 0, Face::Left, 1, 0), GREY);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Depth, 0, Face::Left, 2, 0), GREY);
    assert!(s.cel(0, texture).is_none());
    // Odd growth doubles the middle pixel; shrinking keeps the ends.
    doc.resize_surface_model([8, 4, 2], ResizeMode::Stretch)
        .unwrap()
        .unwrap();
    assert_eq!(
        face(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Left)[0],
        [RED, BLUE]
    );
    let mut row = open_doc(&base);
    let mut stripes = row.sprite().clone();
    for u in 0..8 {
        let c = [u as u8 * 10, 0, 0, 255];
        paint(&mut stripes, ROOT_KEY, Sheet::Base, 0, Face::Front, u, 1, c);
    }
    row = open_doc(&stripes);
    row.resize_surface_model([9, 4, 2], ResizeMode::Stretch)
        .unwrap()
        .unwrap();
    let got: Vec<u8> = face(row.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Front)[1]
        .iter()
        .map(|p| p[0] / 10)
        .collect();
    assert_eq!(got, [0, 1, 2, 3, 4, 4, 5, 6, 7]);

    // A slab stretched to a cube fills every pixel.
    let mut thin = root([8, 8, 2], 1);
    for v in 0..8 {
        for u in 0..2 {
            paint(&mut thin, ROOT_KEY, Sheet::Base, 0, Face::Left, u, v, RED);
        }
    }
    let mut doc = open_doc(&thin);
    doc.resize_surface_model([8, 8, 8], ResizeMode::Stretch)
        .unwrap()
        .unwrap();
    let left = face(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Left);
    assert_eq!(left.len(), 8);
    assert!(
        left.iter()
            .all(|row| row.len() == 8 && row.iter().all(|p| *p == RED))
    );
    assert!(
        face(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Right)
            .iter()
            .flatten()
            .all(|p| *p == CLEAR)
    );

    // Sides clamp to 1..=256; the current size is a no-op.
    let mut doc = open_doc(&base);
    doc.resize_surface_model([0, 300, 2], ResizeMode::Keep)
        .unwrap()
        .unwrap();
    assert_eq!(model_box(doc.sprite()), [1, 256, 2]);
    assert!(
        doc.resize_surface_model([1, 256, 2], ResizeMode::Stretch)
            .unwrap()
            .is_none()
    );
    // A canvas that does not fit is restored even at the same size.
    let mut wide = base.clone();
    wide.width += 3;
    let mut doc = open_doc(&wide);
    doc.resize_surface_model([8, 4, 2], ResizeMode::Keep)
        .unwrap()
        .unwrap();
    assert!(*doc.sprite() != wide);
    assert_eq!(canvas(doc.sprite()), atlas_size(&base));

    // A legacy object is unified in the same step.
    let mut legacy = with_objects(&root([4, 4, 4], 1), &["Head"]);
    make_legacy(&mut legacy, "Head", [2, 2, 2], [1, 4, 1]);
    let mut doc = open_doc(&legacy);
    doc.resize_surface_model([4, 6, 4], ResizeMode::Keep)
        .unwrap()
        .unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == legacy);
    // Only the size changed: unify alone already gives 4 × 6 × 4, so this is not a no-op.
    assert!(
        doc.resize_surface_model([4, 4, 4], ResizeMode::Keep)
            .unwrap()
            .is_some()
    );

    assert_eq!(
        model_size_prompt(3, [8, 8, 8], [8, 4, 2]),
        [
            "Resize all 3 objects to 8 x 8 x 8 (was 8 x 4 x 2)?",
            "Stretch: every view's drawing is scaled to the new size.",
            "Keep pixels: drawings stay their size, centred; the rest is empty.",
        ]
    );
    assert_eq!(
        model_size_prompt(1, [1, 2, 3], [4, 5, 6])[0],
        "Resize the model to 1 x 2 x 3 (was 4 x 5 x 6)?"
    );
    assert_eq!(
        model_size_tip([8, 8, 8], ResizeMode::Stretch),
        "Model size 8 x 8 x 8 (stretched)"
    );
    assert_eq!(
        model_size_tip([1, 2, 3], ResizeMode::Keep),
        "Model size 1 x 2 x 3 (pixels kept)"
    );
}

#[test]
fn surface_layout_unify_and_resize_are_undoable() {
    // With objects, a hand-resized canvas returns to the atlas at unchanged sizes.
    let mut objects = with_objects(&root([6, 4, 2], 1), &["A"]);
    paint(&mut objects, "A", Sheet::Base, 0, Face::Front, 2, 1, RED);
    let mut hand = objects.clone();
    hand.width += 4;
    hand.height += 2;
    let mut doc = open_doc(&hand);
    doc.reconcile_surface_canvas().unwrap().unwrap();
    assert_eq!(label(&doc), Some(RESIZE_OBJECTS_LABEL));
    assert!(*doc.sprite() == objects);
    assert!(doc.reconcile_surface_canvas().unwrap().is_none());
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == hand);

    // Without objects, the model scales by the canvas ratios and keeps its pixels centred.
    let mut cube = root([8, 12, 8], 1);
    assert_eq!(canvas(&cube), (24, 24));
    paint(&mut cube, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 0, RED);
    let mut hand = cube.clone();
    (hand.width, hand.height) = (30, 30);
    let mut doc = open_doc(&hand);
    doc.reconcile_surface_canvas().unwrap().unwrap();
    assert_eq!(label(&doc), Some(RESIZE_SHEET_LABEL));
    assert_eq!(model_box(doc.sprite()), [10, 15, 10]);
    assert_eq!(
        object_sizes(doc.sprite(), ROOT_KEY),
        box_face_sizes([10, 15, 10])
    );
    assert_eq!(canvas(doc.sprite()), (30, 30));
    assert_eq!(
        read(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Front, 1, 1),
        RED
    );
    assert!(doc.reconcile_surface_canvas().unwrap().is_none());
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == hand);
    // Rounded to the nearest size: 8 × 26/24 is 8.67.
    let mut hand = cube.clone();
    hand.width = 26;
    let mut doc = open_doc(&hand);
    doc.reconcile_surface_canvas().unwrap().unwrap();
    assert_eq!(model_box(doc.sprite()), [9, 12, 9]);
    // A small change that rounds to the same size only restores the canvas.
    let mut hand = cube.clone();
    hand.width = 25;
    let mut doc = open_doc(&hand);
    doc.reconcile_surface_canvas().unwrap().unwrap();
    assert!(*doc.sprite() == cube);
    // A wider canvas scales X and Z alike, so the model stays a box.
    let slab = root([8, 12, 4], 1);
    assert_eq!(canvas(&slab), (20, 24));
    let mut hand = slab.clone();
    hand.width = 30;
    let mut doc = open_doc(&hand);
    doc.reconcile_surface_canvas().unwrap().unwrap();
    assert_eq!(
        object_sizes(doc.sprite(), ROOT_KEY),
        box_face_sizes([12, 12, 6])
    );
    // Without sheets nothing is reconciled.
    let mut bare = Sprite::empty(10, 10, Depth::Rgba).unwrap();
    bare.append_frame(100).unwrap();
    legacy_layer(&mut bare, "Surface_FRONT_Base", 4, 4, (0, 0), RED);
    legacy_layer(&mut bare, "Surface_TOP_Base", 4, 4, (0, 0), RED);
    assert!(
        open_doc(&bare)
            .reconcile_surface_canvas()
            .unwrap()
            .is_none()
    );

    // Unify: the union of the boxes, Y up for offsets, each drawing moved and never scaled.
    let mut legacy = with_objects(&root([4, 4, 4], 1), &["Head"]);
    make_legacy(&mut legacy, "Head", [2, 2, 2], [1, 4, 1]);
    paint(
        &mut legacy,
        ROOT_KEY,
        Sheet::Base,
        0,
        Face::Front,
        0,
        0,
        RED,
    );
    paint(&mut legacy, ROOT_KEY, Sheet::Base, 0, Face::Back, 0, 0, RED);
    for f in Face::ALL {
        paint(&mut legacy, "Head", Sheet::Base, 0, f, 0, 0, GREEN);
    }
    paint(
        &mut legacy,
        "Head",
        Sheet::Depth,
        0,
        Face::Front,
        1,
        1,
        GREY,
    );
    assert!(needs_unify(&legacy));
    let mut doc = open_doc(&legacy);
    let (model, edit) = doc.unify_surface_objects().unwrap();
    assert_eq!(model, Some([4, 6, 4]));
    assert!(edit.is_some());
    assert_eq!(label(&doc), Some(UNIFY_LABEL));
    let s = doc.sprite().clone();
    assert!(!needs_unify(&s));
    assert_eq!(model_box(&s), [4, 6, 4]);
    for key in [ROOT_KEY, "Head"] {
        assert_eq!(object_sizes(&s, key), box_face_sizes([4, 6, 4]));
    }
    assert_eq!(canvas(&s), atlas_size(&s));
    assert!(meta_text(&s, "Head").contains(";o=0,0,0;"));
    // The root sits at the bottom of the union: origin (0, 2, 0).
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 2), RED);
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 0, Face::Back, 0, 2), RED);
    // Head at origin (1, 0, 1); flipped axes mirror the shift.
    let expected = [
        (Face::Top, 1, 1),
        (Face::Down, 1, 1),
        (Face::Front, 1, 0),
        (Face::Back, 1, 0),
        (Face::Right, 1, 0),
        (Face::Left, 1, 0),
    ];
    for (f, u, v) in expected {
        let pixels = face(&s, "Head", Sheet::Base, 0, f);
        let drawn: Vec<(usize, usize)> = pixels
            .iter()
            .enumerate()
            .flat_map(|(y, row)| {
                row.iter()
                    .enumerate()
                    .filter(|(_, p)| **p == GREEN)
                    .map(move |(x, _)| (x, y))
            })
            .collect();
        assert_eq!(drawn, [(u, v)], "{f:?}");
    }
    assert_eq!(read(&s, "Head", Sheet::Depth, 0, Face::Front, 2, 1), GREY);
    // The painted box keeps its shape and moves by the origin.
    let mut before = legacy.clone();
    let mut after = s.clone();
    for f in Face::ALL {
        if !matches!(f, Face::Front | Face::Right) {
            for sprite in [&mut before, &mut after] {
                let rect = object_rects(sprite, "Head")[f.index()];
                for v in 0..i32::from(rect.h) {
                    for u in 0..i32::from(rect.w) {
                        paint(sprite, "Head", Sheet::Base, 0, f, u, v, CLEAR);
                    }
                }
            }
        }
    }
    assert_eq!(
        painted_box(&before, "Head", 0),
        Some(PaintedBox {
            lo: [0, 0, 1],
            hi: [1, 1, 2]
        })
    );
    assert_eq!(
        painted_box(&after, "Head", 0),
        Some(PaintedBox {
            lo: [1, 0, 2],
            hi: [2, 1, 3]
        })
    );
    // Nothing left to unify; one undo restores sizes, offsets, bands and pixels.
    assert_eq!(doc.unify_surface_objects().unwrap(), (None, None));
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == legacy);
    assert_eq!(
        unify_tip([4, 6, 4]),
        "Objects now share one 4 x 6 x 4 model space (undo to revert)"
    );

    // A negative offset grows the union down and to the left.
    let mut low = with_objects(&root([4, 4, 4], 1), &["Feet"]);
    make_legacy(&mut low, "Feet", [2, 2, 2], [-1, -2, -1]);
    paint(&mut low, ROOT_KEY, Sheet::Base, 0, Face::Front, 0, 0, RED);
    paint(&mut low, ROOT_KEY, Sheet::Base, 0, Face::Left, 0, 0, BLUE);
    paint(&mut low, "Feet", Sheet::Base, 0, Face::Front, 0, 0, GREEN);
    let mut doc = open_doc(&low);
    assert_eq!(doc.unify_surface_objects().unwrap().0, Some([5, 6, 5]));
    assert_eq!(
        read(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Left, 1, 0),
        BLUE
    );
    assert_eq!(
        read(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Front, 1, 0),
        RED
    );
    assert_eq!(
        read(doc.sprite(), "Feet", Sheet::Base, 0, Face::Front, 0, 4),
        GREEN
    );

    // An offset alone, or sizes alone, need unifying.
    let mut offset = with_objects(&root([4, 4, 4], 1), &["A"]);
    assert!(!needs_unify(&offset));
    make_legacy(&mut offset, "A", [4, 4, 4], [0, 1, 0]);
    assert!(needs_unify(&offset));
    let mut doc = open_doc(&offset);
    assert_eq!(doc.unify_surface_objects().unwrap().0, Some([4, 5, 4]));
    // Resizing to the size the faces already have still unifies.
    let mut doc = open_doc(&offset);
    doc.resize_surface_model([4, 4, 4], ResizeMode::Keep)
        .unwrap()
        .unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert_eq!(model_box(doc.sprite()), [4, 4, 4]);
    // A union past 256 is clamped.
    let mut far = with_objects(&root([4, 4, 4], 1), &["A"]);
    make_legacy(&mut far, "A", [2, 2, 2], [300, 0, 0]);
    let mut doc = open_doc(&far);
    assert_eq!(doc.unify_surface_objects().unwrap().0, Some([256, 4, 4]));
    let mut sized = with_objects(&root([4, 4, 4], 1), &["A"]);
    make_legacy(&mut sized, "A", [4, 4, 3], [0, 0, 0]);
    assert!(needs_unify(&sized));
    let mut doc = open_doc(&sized);
    assert_eq!(doc.unify_surface_objects().unwrap().0, Some([4, 4, 4]));
    assert!(meta_text(doc.sprite(), "A").contains(";o=0,0,0;"));

    // New and Delete Object unify inside their own step.
    let mut doc = open_doc(&legacy);
    doc.new_surface_object(&named("N")).unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert_eq!(model_box(doc.sprite()), [4, 6, 4]);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == legacy);
    let mut two = legacy.clone();
    let mut doc = open_doc(&two);
    doc.new_surface_object(&named("N")).unwrap();
    two = doc.sprite().clone();
    make_legacy(&mut two, "N", [1, 1, 1], [0, 0, 0]);
    let mut doc = open_doc(&two);
    doc.delete_surface_object("N").unwrap();
    assert_eq!(model_box(doc.sprite()), [4, 6, 4]);
    assert!(!needs_unify(doc.sprite()));
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == two);
    let mut pair = with_objects(&root([4, 4, 4], 1), &["Head", "B"]);
    make_legacy(&mut pair, "Head", [2, 2, 2], [1, 4, 1]);
    let mut doc = open_doc(&pair);
    doc.delete_surface_object("B").unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert_eq!(model_box(doc.sprite()), [4, 6, 4]);

    // The reconcile unifies legacy objects too.
    let mut hand = legacy.clone();
    hand.width += 2;
    let mut doc = open_doc(&hand);
    doc.reconcile_surface_canvas().unwrap().unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert_eq!(model_box(doc.sprite()), [4, 6, 4]);
    assert_eq!(canvas(doc.sprite()), atlas_size(doc.sprite()));

    // Removing the last group and its slices staying: the canvas returns to the root sheet.
    let mut orphan = objects.clone();
    orphan.remove_layer(group_id(&objects, "A")).unwrap();
    let mut doc = open_doc(&orphan);
    doc.reconcile_surface_canvas().unwrap().unwrap();
    assert_eq!(label(&doc), Some(RESIZE_OBJECTS_LABEL));
    assert_eq!(model_box(doc.sprite()), [6, 4, 2]);
    assert_eq!(canvas(doc.sprite()), atlas_size(&root([6, 4, 2], 1)));
    assert_eq!(doc.sprite().slices().len(), 6);
}

#[test]
fn surface_block_layout_centers_and_preserves_state() {
    let mut base = root([6, 4, 2], 2);
    paint(&mut base, ROOT_KEY, Sheet::Base, 1, Face::Front, 0, 0, RED);
    paint(
        &mut base,
        ROOT_KEY,
        Sheet::Texture,
        0,
        Face::Top,
        0,
        0,
        BLUE,
    );
    let color = [200, 10, 20, 100];
    let plan = BlockPlan::new([1, 2, 7], [8, 8, 22]);
    assert_eq!((plan.cell, plan.origin), ([8, 8, 22], [3, 3, 7]));
    // Undersized cells grow to the block, and every side is at most 256.
    let grown = BlockPlan::new([3, 300, 5], [0, 8, 300]);
    assert_eq!(
        (grown.cell, grown.block, grown.origin),
        ([3, 256, 256], [3, 256, 5], [0, 0, 125])
    );
    let mut doc = open_doc(&base);
    doc.surface_block_layout(ROOT_KEY, 0, &plan, color)
        .unwrap()
        .unwrap();
    assert_eq!(label(&doc), Some(BLOCK_LAYOUT_LABEL));
    let s = doc.sprite().clone();
    assert_eq!(object_sizes(&s, ROOT_KEY), plan.face_sizes());
    assert_eq!(canvas(&s), atlas_size(&s));
    // Ranges per face: flipped axes use cell - origin - block, so the odd pixel is high in model
    // space on every view.
    let expected = [
        (Face::Top, 3..4, 7..14),
        (Face::Down, 3..4, 8..15),
        (Face::Front, 3..4, 3..5),
        (Face::Back, 4..5, 3..5),
        (Face::Right, 8..15, 3..5),
        (Face::Left, 7..14, 3..5),
    ];
    for (f, us, vs) in expected {
        let pixels = face(&s, ROOT_KEY, Sheet::Base, 0, f);
        for (v, row) in pixels.iter().enumerate() {
            for (u, p) in row.iter().enumerate() {
                let inside = us.contains(&(u as i32)) && vs.contains(&(v as i32));
                assert_eq!(*p, if inside { color } else { CLEAR }, "{f:?} {u},{v}");
            }
        }
        assert!(
            face(&s, ROOT_KEY, Sheet::Texture, 0, f)
                .iter()
                .flatten()
                .all(|p| *p == CLEAR)
        );
        assert!(
            face(&s, ROOT_KEY, Sheet::Depth, 0, f)
                .iter()
                .flatten()
                .all(|p| *p == GREY)
        );
    }
    assert_eq!(
        painted_box(&s, ROOT_KEY, 0),
        Some(PaintedBox {
            lo: [3, 3, 7],
            hi: [4, 5, 14]
        })
    );
    // Other frames are only resized: X 6 → 8 and Y 4 → 8 centre the old pixel.
    assert_eq!(read(&s, ROOT_KEY, Sheet::Base, 1, Face::Front, 1, 2), RED);
    assert!(
        face(&s, ROOT_KEY, Sheet::Depth, 1, Face::Front)
            .iter()
            .flatten()
            .all(|p| *p == CLEAR)
    );
    // The resize and the fill are one step.
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == base);
    assert_eq!(block_tip(&plan), "Block 1x2x7 in cells 8x8x22");

    // At the same cell size only the faces change: pixels outside them and other frames stay.
    let mut laid = s.clone();
    let rects = object_rects(&laid, ROOT_KEY);
    let outside = (0..laid.height as i32)
        .flat_map(|y| (0..laid.width as i32).map(move |x| (x, y)))
        .find(|&(x, y)| {
            !rects.iter().any(|r| {
                (r.x..r.x + i32::from(r.w)).contains(&x) && (r.y..r.y + i32::from(r.h)).contains(&y)
            })
        })
        .expect("a pixel outside the faces");
    let base_id = layer(&laid, ROOT_KEY, Sheet::Base);
    let mut cel = laid.cel(0, base_id).unwrap().clone();
    if let CelData::Pixels(image) = &mut cel.data {
        assert!(image.set_pixel(outside.0 as u16, outside.1 as u16, &YELLOW));
    }
    laid.set_cel(0, base_id, cel).unwrap();
    let mut doc = open_doc(&laid);
    let plan2 = BlockPlan::new([8, 8, 22], [8, 8, 22]);
    doc.surface_block_layout(ROOT_KEY, 0, &plan2, GREEN)
        .unwrap()
        .unwrap();
    let after = doc.sprite().clone();
    let CelData::Pixels(image) = &after.cel(0, base_id).unwrap().data else {
        panic!("not a pixel cel");
    };
    assert_eq!(
        <[u8; 4]>::try_from(image.pixel(outside.0 as u16, outside.1 as u16).unwrap()).unwrap(),
        YELLOW
    );
    assert!(
        face(&after, ROOT_KEY, Sheet::Base, 0, Face::Right)
            .iter()
            .flatten()
            .all(|p| *p == GREEN)
    );
    for id in [
        base_id,
        layer(&after, ROOT_KEY, Sheet::Texture),
        layer(&after, ROOT_KEY, Sheet::Depth),
    ] {
        assert!(after.cel(1, id) == laid.cel(1, id));
    }
    assert!(after.slices() == laid.slices());
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == laid);

    // With objects, every model takes the cell, and only the scoped object is painted.
    let objects = with_objects(&root([6, 4, 2], 1), &["A"]);
    let mut doc = open_doc(&objects);
    doc.surface_block_layout("A", 0, &plan, color)
        .unwrap()
        .unwrap();
    let s = doc.sprite().clone();
    for key in [ROOT_KEY, "A"] {
        assert_eq!(object_sizes(&s, key), plan.face_sizes());
    }
    assert_eq!(
        band_y(&s, "A"),
        plan.face_sizes().layout().sheet_size().h as i32
    );
    assert_eq!(
        painted_box(&s, "A", 0),
        Some(PaintedBox {
            lo: [3, 3, 7],
            hi: [4, 5, 14]
        })
    );
    assert_eq!(painted_box(&s, ROOT_KEY, 0), None);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == objects);

    // A legacy object is unified in the same step.
    let mut legacy = with_objects(&root([4, 4, 4], 1), &["Head"]);
    make_legacy(&mut legacy, "Head", [2, 2, 2], [1, 4, 1]);
    let mut doc = open_doc(&legacy);
    doc.surface_block_layout("Head", 0, &BlockPlan::new([1; 3], [4, 6, 4]), RED)
        .unwrap()
        .unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == legacy);

    // Errors.
    let mut doc = open_doc(&base);
    assert_eq!(
        error(doc.surface_block_layout(ROOT_KEY, 2, &plan, color)),
        "missing frame"
    );
    assert_eq!(
        error(doc.surface_block_layout("Nope", 0, &plan, color)),
        "no such object"
    );
    let mut texture_only = Sprite::empty(12, 8, Depth::Rgba).unwrap();
    texture_only.append_frame(100).unwrap();
    legacy_layer(&mut texture_only, TEXTURE, 12, 8, (0, 0), RED);
    let mut doc = open_doc(&texture_only);
    assert_eq!(
        error(doc.surface_block_layout(ROOT_KEY, 0, &plan, color)),
        "no Surface_Base layer"
    );
    assert!(*doc.sprite() == texture_only);

    // Easy Start makes the colour opaque.
    let mut doc = open_doc(&base);
    doc.easy_start(0, [9, 8, 7, 10]).unwrap().unwrap();
    assert_eq!(label(&doc), Some(EASY_START_LABEL));
    assert_eq!(
        read(doc.sprite(), ROOT_KEY, Sheet::Base, 0, Face::Front, 2, 1),
        [9, 8, 7, 255]
    );
    assert_eq!(
        painted_box(doc.sprite(), ROOT_KEY, 0),
        Some(PaintedBox {
            lo: [2, 1, 0],
            hi: [3, 2, 1]
        })
    );
    // and unifies first.
    let mut doc = open_doc(&legacy);
    doc.easy_start(0, RED).unwrap().unwrap();
    assert!(!needs_unify(doc.sprite()));
    assert_eq!(model_box(doc.sprite()), [4, 6, 4]);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == legacy);
}
