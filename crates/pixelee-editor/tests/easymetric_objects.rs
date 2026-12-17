// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::user_data::PropertyValue;
use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Slice, SliceBounds, SliceKey, Sprite,
    UserData,
};
use pixelee_editor::Document;
use pixelee_editor::easymetric::{
    BASE, BlockSpec, DELETE_OBJECT_LABEL, DEPTH, EDIT_OBJECT_LABEL, GHOST_ALPHA, NEW_OBJECT_COLOR,
    NEW_OBJECT_LABEL, NewObject, ObjectEdit, ObjectMeta, PaintedBox, Place, Placement,
    RESIZE_OBJECTS_LABEL, ROOT_KEY, ROOT_NAME, RootProps, TEXTURE, atlas_size, band_y,
    box_face_sizes, composited_objects, delete_prompt, deleted_tip, face_image, focus_after,
    ghost_overlay, is_drawn, model_box, object_groups, object_layers, object_meta, object_name,
    object_rects, painted_box, place_block, previous_object_key, resolve_object_key,
    resolve_objects, root_props, unique_object_key,
};
use pixelee_model3d::{Face, FaceSizes};
use std::collections::BTreeMap;

/// A model 6 wide (X), 4 high (Y) and 2 deep (Z), so every axis is told apart.
const MODEL: [u32; 3] = [6, 4, 2];

fn sizes() -> FaceSizes {
    box_face_sizes(MODEL)
}

fn sheet() -> (u16, u16) {
    let sheet = sizes().layout().sheet_size();
    (sheet.w as u16, sheet.h as u16)
}

fn face_rect(face: Face, band: i32) -> Rect {
    let rect = sizes().layout().face_rect(face);
    Rect {
        y: rect.y + band,
        ..rect
    }
}

/// A set-up root model with blank Depth, Base and Texture sheets on `frames` frames.
fn root(frames: usize) -> Sprite {
    let (w, h) = sheet();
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
        let rect = face_rect(face, 0);
        let bounds = SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h));
        let mut slice = Slice::with_keys(face.slice_name(), vec![SliceKey::new(0, bounds)]);
        slice.set_color(Some(face.color()));
        sprite.add_slice(slice);
    }
    sprite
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

/// `root` with objects named `names`, made one after another.
fn with_objects(sprite: &Sprite, names: &[&str]) -> Sprite {
    let mut document = open_doc(sprite);
    for name in names {
        document.new_surface_object(&named(name)).unwrap();
    }
    document.sprite().clone()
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
        .map(|&(name, level)| (name.to_owned(), level))
        .collect()
}

fn image(sprite: &Sprite, frame: u16, layer: LayerId) -> &Image {
    match &sprite.cel(frame, layer).expect("cel").data {
        CelData::Pixels(image) => image,
        _ => panic!("not a pixel cel"),
    }
}

fn pixel(image: &Image, x: i32, y: i32) -> Rgba {
    image.pixel(x as u16, y as u16).unwrap().try_into().unwrap()
}

fn region(image: &Image, rect: Rect) -> Vec<Rgba> {
    let mut pixels = Vec::new();
    for y in 0..i32::from(rect.h) {
        for x in 0..i32::from(rect.w) {
            pixels.push(pixel(image, rect.x + x, rect.y + y));
        }
    }
    pixels
}

fn whole(image: &Image) -> Rect {
    Rect {
        x: 0,
        y: 0,
        w: image.width(),
        h: image.height(),
    }
}

/// Sets one pixel of an object's sheet face, at face coordinates.
#[allow(clippy::too_many_arguments)]
fn paint_layer(
    sprite: &mut Sprite,
    key: &str,
    texture: bool,
    frame: u16,
    face: Face,
    u: i32,
    v: i32,
    rgba: Rgba,
) {
    let layers = object_layers(sprite, key);
    let layer = if texture { layers.texture } else { layers.base }.unwrap();
    let rect = object_rects(sprite, key)[face.index()];
    let cel = sprite.cel(frame, layer).unwrap().clone();
    let CelData::Pixels(mut image) = cel.data.clone() else {
        panic!("not a pixel cel");
    };
    let x = rect.x + u - i32::from(cel.x);
    let y = rect.y + v - i32::from(cel.y);
    assert!(image.set_pixel(x as u16, y as u16, &rgba));
    sprite
        .set_cel(
            frame,
            layer,
            Cel {
                data: CelData::Pixels(image),
                ..cel
            },
        )
        .unwrap();
}

fn paint(sprite: &mut Sprite, key: &str, frame: u16, face: Face, u: i32, v: i32, rgba: Rgba) {
    paint_layer(sprite, key, false, frame, face, u, v, rgba);
}

/// Every slice as (name, frame-zero rect).
fn slices(sprite: &Sprite) -> Vec<(String, Rect)> {
    sprite
        .slices()
        .iter()
        .map(|slice| {
            let bounds = slice.key_at(0).unwrap().bounds();
            let rect = Rect {
                x: bounds.x(),
                y: bounds.y(),
                w: bounds.width() as u16,
                h: bounds.height() as u16,
            };
            (slice.name().to_owned(), rect)
        })
        .collect()
}

fn object_slices(key: &str, band: i32) -> Vec<(String, Rect)> {
    Face::ALL
        .into_iter()
        .map(|face| {
            let name = if key.is_empty() {
                face.slice_name().to_owned()
            } else {
                format!("{key}:{}", face.slice_name())
            };
            (name, face_rect(face, band))
        })
        .collect()
}

fn group_id(sprite: &Sprite, key: &str) -> LayerId {
    object_groups(sprite)
        .into_iter()
        .find(|(_, meta)| meta.key == key)
        .unwrap_or_else(|| panic!("no object {key}"))
        .0
}

fn meta_text(sprite: &Sprite, key: &str) -> String {
    let layer = sprite.layer(group_id(sprite, key)).unwrap();
    match layer
        .user_data()
        .user_properties()
        .unwrap()
        .get("easymetric")
    {
        Some(PropertyValue::String(text)) => text.clone(),
        other => panic!("meta {other:?}"),
    }
}

/// Everything listed about each object except its layer ID.
#[allow(clippy::type_complexity)]
fn summary(sprite: &Sprite) -> Vec<(String, String, ObjectMeta, bool, i32, [u32; 3], u64, usize)> {
    resolve_objects(sprite)
        .into_iter()
        .map(|o| {
            (
                o.key, o.name, o.meta, o.visible, o.band_y, o.size, o.volume, o.priority,
            )
        })
        .collect()
}

fn priorities(sprite: &Sprite) -> Vec<(String, usize)> {
    resolve_objects(sprite)
        .into_iter()
        .map(|object| (object.key, object.priority))
        .collect()
}

fn keyed(items: &[(&str, usize)]) -> Vec<(String, usize)> {
    items
        .iter()
        .map(|&(key, priority)| (key.to_owned(), priority))
        .collect()
}

fn listed(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

fn error(result: pixelee_codecs::Result<impl Sized>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

fn group_with(sprite: &mut Sprite, name: &str, level: u16, value: PropertyValue) -> LayerId {
    let id = sprite.add_layer(Layer::group(name), level).unwrap();
    let mut data = UserData::default();
    data.set_user_property("easymetric", value).unwrap();
    sprite
        .edit_layer(id, |layer| layer.set_user_data(data))
        .unwrap();
    id
}

/// Moves a cel by (`dx`, `dy`) and crops its image, so every pixel stays in place on the canvas.
fn shift_cel(sprite: &mut Sprite, layer: LayerId, frame: u16, dx: u16, dy: u16) {
    let cel = sprite.cel(frame, layer).unwrap().clone();
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    let cropped = image
        .crop(
            Rect {
                x: i32::from(dx),
                y: i32::from(dy),
                w: image.width() - dx,
                h: image.height() - dy,
            },
            0,
        )
        .unwrap();
    let cel = Cel {
        x: cel.x + dx as i16,
        y: cel.y + dy as i16,
        data: CelData::Pixels(cropped),
        ..cel
    };
    sprite.set_cel(frame, layer, cel).unwrap();
}

/// Removes the root model's three sheets, keeping its slices.
fn drop_root_sheets(sprite: &mut Sprite) {
    for name in [DEPTH, BASE, TEXTURE] {
        let id = sprite
            .layers()
            .iter()
            .find(|layer| layer.level() == 0 && layer.name() == name)
            .unwrap()
            .id();
        sprite.remove_layer(id).unwrap();
    }
}

/// Sets the frame-zero key of the slice `name` to `rect`.
fn set_slice(sprite: &mut Sprite, name: &str, rect: Rect) {
    let index = sprite
        .slices()
        .iter()
        .position(|slice| slice.name() == name)
        .unwrap();
    let bounds = SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h));
    sprite
        .edit_slice(index, |slice| slice.set_key(SliceKey::new(0, bounds)))
        .unwrap();
}

#[test]
fn surface_object_model_round_trips() {
    // The stored texts.
    let meta = ObjectMeta::parse("key=Head;o=1,-2,3;rank=4;order=7");
    assert_eq!(
        meta,
        ObjectMeta {
            key: "Head".into(),
            offset: [1, -2, 3],
            rank: 4,
            order: 7
        }
    );
    assert_eq!(meta.to_string(), "key=Head;o=1,-2,3;rank=4;order=7");
    let lax = ObjectMeta::parse("key=a=b;junk;foo=1;rank=x;order=12abc;o= 4, 5");
    assert_eq!(lax.key, "a=b");
    assert_eq!((lax.rank, lax.order, lax.offset), (0, 12, [4, 5, 0]));
    assert_eq!(ObjectMeta::parse("o=5").offset, [5, 0, 0]);
    assert_eq!(ObjectMeta::parse("o=1,x,3").offset, [1, 0, 0]);
    assert_eq!(ObjectMeta::parse("o=1;o=2,2,2;o=7").offset, [7, 0, 0]);
    assert_eq!(ObjectMeta::parse("key=A;key=B").key, "B");
    let signs = ObjectMeta::parse("rank= -3;order=+5");
    assert_eq!((signs.rank, signs.order), (-3, 5));
    let huge = ObjectMeta::parse("rank=99999999999;order=-99999999999");
    assert_eq!((huge.rank, huge.order), (i32::MAX, i32::MIN));
    assert!(!ObjectMeta::parse("rank=2;key=;").is_valid());
    assert!(ObjectMeta::parse("key=k").is_valid());
    assert_eq!(ObjectMeta::parse(""), ObjectMeta::default());
    assert_eq!(ObjectMeta::default().rank, -1);
    for (text, rank, hidden) in [
        ("rank=2;hidden=1", 2, true),
        ("rank=-4;hidden=7", -4, true),
        ("rank=3;hidden=0", 3, false),
        ("rank=2", 2, false),
        ("rank=1;hidden=x", 1, false),
        ("rank=1;shown=1", 1, false),
        (" rank=2", -1, false),
        ("hidden=1;rank=2", -1, false),
        ("rank=x;hidden=1", -1, false),
    ] {
        assert_eq!(RootProps::parse(text), RootProps { rank, hidden }, "{text}");
    }
    assert_eq!(RootProps::default().to_string(), "rank=-1;hidden=0");

    // Keys.
    let base = root(2);
    let mut keys = base.clone();
    assert_eq!(unique_object_key(&keys, "Object 1"), "Object1");
    assert_eq!(unique_object_key(&keys, "root"), "root2");
    assert_eq!(unique_object_key(&keys, ""), "Object");
    assert_eq!(unique_object_key(&keys, "é: !"), "Object");
    assert_eq!(unique_object_key(&keys, "a-b_c 9é"), "a-b_c9");
    keys = with_objects(&keys, &["Object 3", "Object 3", "Head"]);
    assert_eq!(unique_object_key(&keys, "Object 3"), "Object33");
    assert_eq!(unique_object_key(&keys, "Object3 2"), "Object322");
    assert_eq!(unique_object_key(&keys, "Head"), "Head2");

    // A new object: a group with three sheets, its slices in a new band, and a taller canvas.
    let mut source = base.clone();
    for face in Face::ALL {
        paint(
            &mut source,
            ROOT_KEY,
            0,
            face,
            0,
            0,
            [9, face.index() as u8, 1, 255],
        );
    }
    let root_base = object_layers(&source, ROOT_KEY).base.unwrap();
    let mut document = open_doc(&source);
    let (key, _) = document.new_surface_object(&named("Head")).unwrap();
    assert_eq!(key, "Head");
    assert_eq!(document.session().undo_label(), Some(NEW_OBJECT_LABEL));
    let made = document.sprite().clone();
    let (w, h) = sheet();
    assert_eq!((made.width, made.height), (w, 2 * h));
    assert_eq!(atlas_size(&made), (u32::from(w), 2 * u32::from(h)));
    assert_eq!(
        tree(&made),
        names(&[
            (DEPTH, 0),
            (BASE, 0),
            (TEXTURE, 0),
            ("Object: Head", 0),
            (DEPTH, 1),
            (BASE, 1),
            (TEXTURE, 1),
        ])
    );
    assert_eq!(meta_text(&made, "Head"), "key=Head;o=0,0,0;rank=-1;order=1");
    let mut expected = object_slices(ROOT_KEY, 0);
    expected.extend(object_slices("Head", i32::from(h)));
    assert_eq!(slices(&made), expected);
    for slice in &made.slices()[6..] {
        let face = Face::ALL
            .into_iter()
            .find(|face| slice.name().ends_with(face.slice_name()))
            .unwrap();
        assert_eq!(slice.color(), Some(face.color()));
    }
    assert_eq!(band_y(&made, "Head"), i32::from(h));
    let head = object_layers(&made, "Head");
    let group = made.layers()[3].id();
    let children: Vec<_> = made.layers()[4..].iter().map(Layer::id).collect();
    assert_eq!(
        [head.depth, head.base, head.texture],
        [Some(children[0]), Some(children[1]), Some(children[2])]
    );
    for frame in 0..2 {
        for &layer in &children {
            let cel = made.cel(frame, layer).unwrap();
            assert_eq!((cel.x, cel.y), (0, 0));
            let sheet = image(&made, frame, layer);
            assert_eq!((sheet.width(), sheet.height()), (w, 2 * h));
            assert!(region(sheet, whole(sheet)).iter().all(|p| *p == [0; 4]));
        }
    }
    // The root keeps its faces at the top of the taller sheet.
    let before = image(&source, 0, root_base);
    let after = image(&made, 0, root_base);
    assert_eq!((after.width(), after.height()), (w, 2 * h));
    for face in Face::ALL {
        let rect = face_rect(face, 0);
        assert_eq!(region(after, rect), region(before, rect));
    }
    let objects = resolve_objects(&made);
    assert_eq!(objects.len(), 2);
    assert_eq!(
        (objects[0].key.as_str(), objects[0].name.as_str()),
        ("", ROOT_NAME)
    );
    assert_eq!(objects[0].group, None);
    assert_eq!((objects[0].band_y, objects[0].meta.order), (0, 0));
    assert_eq!(
        (objects[1].key.as_str(), objects[1].name.as_str()),
        ("Head", "Head")
    );
    assert_eq!(objects[1].group, Some(group));
    assert_eq!(objects[1].band_y, i32::from(h));
    assert_eq!(objects[1].size, MODEL);
    assert_eq!(objects[1].meta.offset, [0; 3]);
    assert_eq!(model_box(&made), MODEL);

    // One undo takes it all back.
    assert!(document.undo().is_some());
    assert!(*document.sprite() == source);
    assert!(document.redo().is_some());
    assert!(*document.sprite() == made);

    // A second object of the same name gets its own key, order and band.
    let (second, _) = document.new_surface_object(&named("Head")).unwrap();
    assert_eq!(second, "Head2");
    let two = document.sprite().clone();
    assert_eq!(
        meta_text(&two, "Head2"),
        "key=Head2;o=0,0,0;rank=-1;order=2"
    );
    assert_eq!(band_y(&two, "Head2"), 2 * i32::from(h));
    assert_eq!(two.height, 3 * h);
    assert_eq!(object_name(&two, "Head2").as_deref(), Some("Head"));
    assert_eq!(object_name(&two, ROOT_KEY).as_deref(), Some(ROOT_NAME));
    assert_eq!(object_name(&two, "Nope"), None);

    // Saved and reopened, the objects read back the same.
    let mut saved = document;
    saved
        .set_surface_object(
            ROOT_KEY,
            &ObjectEdit {
                rank: Some(3),
                visible: Some(false),
                name: None,
            },
        )
        .unwrap();
    let saved = saved.sprite().clone();
    let bytes = Project::new(saved.clone()).to_bytes("ase").unwrap().primary;
    let reopened = Project::from_bytes("ase", bytes).unwrap().sprite;
    assert_eq!(tree(&reopened), tree(&saved));
    assert_eq!(slices(&reopened), slices(&saved));
    assert_eq!(summary(&reopened), summary(&saved));
    assert_eq!(
        root_props(&reopened),
        RootProps {
            rank: 3,
            hidden: true
        }
    );
    assert_eq!(meta_text(&reopened, "Head2"), meta_text(&saved, "Head2"));

    // Object groups are top-level groups whose text has a key.
    let mut odd = base.clone();
    group_with(
        &mut odd,
        "Object: Keyless",
        0,
        PropertyValue::String("rank=1".into()),
    );
    group_with(&mut odd, "Object: Number", 0, PropertyValue::I32(1));
    let outer = group_with(
        &mut odd,
        "Object: Outer",
        0,
        PropertyValue::String("key=Out".into()),
    );
    group_with(
        &mut odd,
        "Object: Inner",
        1,
        PropertyValue::String("key=In".into()),
    );
    // The first image child of each name is the object's sheet; others are ignored.
    let out_base = odd.add_layer(Layer::image(BASE), 1).unwrap();
    odd.add_layer(Layer::image(BASE), 1).unwrap();
    odd.add_layer(Layer::group("Deeper"), 1).unwrap();
    odd.add_layer(Layer::image(TEXTURE), 2).unwrap();
    odd.add_layer(Layer::group(DEPTH), 1).unwrap();
    let picture = odd.add_layer(Layer::image("Object: Image"), 0).unwrap();
    let mut data = UserData::default();
    data.set_user_property("easymetric", PropertyValue::String("key=Img".into()))
        .unwrap();
    odd.edit_layer(picture, |layer| layer.set_user_data(data))
        .unwrap();
    // A root-level layer after the object is not its child.
    odd.add_layer(Layer::image(TEXTURE), 0).unwrap();
    let found = object_groups(&odd);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].0, found[0].1.key.as_str()), (outer, "Out"));
    let inner = odd
        .layers()
        .iter()
        .find(|l| l.name() == "Object: Inner")
        .unwrap();
    assert_eq!(object_meta(inner), None);
    assert_eq!(object_meta(odd.layer(picture).unwrap()), None);
    let out = object_layers(&odd, "Out");
    assert_eq!(
        (out.base, out.texture, out.depth),
        (Some(out_base), None, None)
    );
    let none = object_layers(&odd, "Missing");
    assert_eq!((none.base, none.texture, none.depth), (None, None, None));

    // Objects are sorted by order, then by place in the stack.
    let mut sorted = base.clone();
    group_with(
        &mut sorted,
        "Object: B",
        0,
        PropertyValue::String("key=B;order=2".into()),
    );
    group_with(
        &mut sorted,
        "Object: A",
        0,
        PropertyValue::String("key=A;order=1".into()),
    );
    group_with(
        &mut sorted,
        "Object: C",
        0,
        PropertyValue::String("key=C;order=2".into()),
    );
    let order: Vec<_> = object_groups(&sorted)
        .into_iter()
        .map(|(_, meta)| meta.key)
        .collect();
    assert_eq!(order, ["A", "B", "C"]);
    assert_eq!(
        meta_text(&with_objects(&sorted, &["D"]), "D"),
        "key=D;o=0,0,0;rank=-1;order=3"
    );

    // A sprite without a root Base is set up first, as its own step.
    let mut empty = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    empty.append_frame(100).unwrap();
    let mut fresh = Document::new(Project::new(empty.clone()));
    let (key, _) = fresh.new_surface_object(&NewObject::default()).unwrap();
    assert_eq!(key, "Object");
    assert_eq!(
        object_name(fresh.sprite(), "Object").as_deref(),
        Some("Object")
    );
    assert!(fresh.undo().is_some());
    assert_eq!(
        fresh.session().undo_label(),
        Some("Setup Shared Easymetric Layers (UV Sheets)")
    );
    assert!(object_layers(fresh.sprite(), ROOT_KEY).base.is_some());
    assert!(fresh.undo().is_some());
    assert!(*fresh.sprite() == empty);

    // A lone layer is the root Base and keeps its name.
    let mut lone = Sprite::empty(18, 8, Depth::Rgba).unwrap();
    lone.append_frame(100).unwrap();
    lone.add_layer(Layer::image("Layer 1"), 0).unwrap();
    let mut doc = Document::new(Project::new(lone));
    doc.new_surface_object(&named("Hat")).unwrap();
    assert_eq!(doc.sprite().layers()[0].name(), "Layer 1");

    // Without a root Base, or on an indexed sprite, nothing is added.
    let mut textured = Sprite::empty(8, 8, Depth::Rgba).unwrap();
    textured.append_frame(100).unwrap();
    textured.add_layer(Layer::image(TEXTURE), 0).unwrap();
    let mut doc = Document::new(Project::new(textured));
    assert_eq!(
        error(doc.new_surface_object(&named("Hat"))),
        "the document has no Surface_Base (Object 1) to add objects to"
    );
    assert!(object_groups(doc.sprite()).is_empty());
    let mut indexed = Sprite::empty(8, 8, Depth::Indexed).unwrap();
    indexed.append_frame(100).unwrap();
    indexed.add_layer(Layer::image("Layer 1"), 0).unwrap();
    let mut doc = Document::new(Project::new(indexed.clone()));
    assert_eq!(
        error(doc.new_surface_object(&named("Hat"))),
        "Six Surface objects need an RGB sprite"
    );
    assert!(*doc.sprite() == indexed);

    // Slices left behind by a group removed some other way do not shadow a reused key.
    let mut orphaned = made.clone();
    orphaned.remove_layer(group).unwrap();
    let mut doc = open_doc(&orphaned);
    let (key, _) = doc.new_surface_object(&named("Head")).unwrap();
    assert_eq!(key, "Head");
    let heads = slices(doc.sprite())
        .into_iter()
        .filter(|(name, _)| name.starts_with("Head:"))
        .count();
    assert_eq!(heads, 6);

    // More stored-text edge cases.
    assert_eq!(ObjectMeta::parse("o=1 2,3").offset, [1, 0, 0]);
    assert_eq!(ObjectMeta::parse("o=1,,3").offset, [1, 0, 0]);
    assert_eq!(
        ObjectMeta::parse("rank=1234567890123456789012345").rank,
        i32::MAX
    );
    assert_eq!(
        RootProps::parse("rank=1;xhidden=1"),
        RootProps {
            rank: 1,
            hidden: false
        }
    );

    // A group renamed without the prefix shows its whole name.
    let mut plain = with_objects(&base, &["Hat"]);
    let hat = group_id(&plain, "Hat");
    plain
        .edit_layer(hat, |layer| layer.set_name("Plain"))
        .unwrap();
    assert_eq!(object_name(&plain, "Hat").as_deref(), Some("Plain"));
    assert_eq!(resolve_object_key(&plain, "Plain").as_deref(), Some("Hat"));

    // Children of a later group are not the object's sheets.
    let mut later = base.clone();
    group_with(
        &mut later,
        "Object: Out",
        0,
        PropertyValue::String("key=Out".into()),
    );
    later.add_layer(Layer::image(BASE), 1).unwrap();
    later.add_layer(Layer::group("Other"), 0).unwrap();
    later.add_layer(Layer::image(TEXTURE), 1).unwrap();
    assert_eq!(object_layers(&later, "Out").texture, None);

    // An object whose faces differ from the root's (not yet unified) keeps its own sizes.
    let mut uneven = with_objects(&base, &["A"]);
    let (w, h) = sheet();
    let band = i32::from(h);
    let mut own = sizes();
    own.set(Face::Front, 7, 4);
    own.set(Face::Down, 9, 2);
    let layout = own.layout();
    for face in [Face::Front, Face::Down] {
        let rect = layout.face_rect(face);
        set_slice(
            &mut uneven,
            &format!("A:{}", face.slice_name()),
            Rect {
                y: rect.y + band,
                ..rect
            },
        );
    }
    let a_sizes = pixelee_editor::easymetric::object_sizes(&uneven, "A");
    assert_eq!(
        (a_sizes.get(Face::Front).w, a_sizes.get(Face::Down).w),
        (7, 9)
    );
    let a = resolve_objects(&uneven)
        .into_iter()
        .find(|o| o.key == "A")
        .unwrap();
    assert_eq!(a.size, [9, 4, 2]);
    let wide = layout.sheet_size().w.max(u32::from(w));
    assert!(wide > u32::from(w));
    assert_eq!(atlas_size(&uneven), (wide, 2 * u32::from(h)));

    // A face without its slice falls back to its cell in the object's band.
    let mut missing = with_objects(&base, &["A"]);
    let index = missing
        .slices()
        .iter()
        .position(|slice| slice.name() == "A:FRONT")
        .unwrap();
    missing.remove_slice(index).unwrap();
    assert_eq!(
        object_rects(&missing, "A")[Face::Front.index()],
        face_rect(Face::Front, band)
    );

    // Setup on a document with objects leaves a pixel between the root's faces alone.
    let mut gap = with_objects(&base, &["A"]);
    let rects: Vec<Rect> = Face::ALL.map(|face| face_rect(face, 0)).to_vec();
    let free = (0..i32::from(h))
        .flat_map(|y| (0..i32::from(w)).map(move |x| (x, y)))
        .find(|&(x, y)| {
            !rects.iter().any(|r| {
                x >= r.x && x < r.x + i32::from(r.w) && y >= r.y && y < r.y + i32::from(r.h)
            })
        })
        .expect("the layout leaves a gap");
    let root_base = object_layers(&gap, ROOT_KEY).base.unwrap();
    let mut sheet_image = image(&gap, 0, root_base).clone();
    sheet_image.set_pixel(free.0 as u16, free.1 as u16, &[1, 2, 3, 255]);
    gap.set_cel(0, root_base, Cel::image(sheet_image)).unwrap();
    let mut doc = open_doc(&gap);
    assert!(
        doc.setup_six_surfaces(pixelee_editor::easymetric::Seed::None)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        pixel(image(doc.sprite(), 0, root_base), free.0, free.1),
        [1, 2, 3, 255]
    );

    // A root that lost its sheets is set up again, and the objects keep their band below it.
    let mut bare = with_objects(&base, &["A"]);
    drop_root_sheets(&mut bare);
    let a_base = object_layers(&bare, "A").base.unwrap();
    let mut doc = open_doc(&bare);
    doc.setup_six_surfaces(pixelee_editor::easymetric::Seed::None)
        .unwrap();
    let set_up = doc.sprite();
    assert_eq!((set_up.width, set_up.height), (w, 2 * h));
    assert_eq!(band_y(set_up, "A"), band);
    assert_eq!(object_layers(set_up, "A").base, Some(a_base));
    assert!(object_layers(set_up, ROOT_KEY).base.is_some());
    let a_slices: Vec<_> = slices(set_up)
        .into_iter()
        .filter(|(name, _)| name.starts_with("A:"))
        .collect();
    assert_eq!(a_slices, object_slices("A", band));

    // Easy Start trims a canvas larger than the sheets need.
    let mut wide = base.clone();
    wide.width += 3;
    let mut doc = open_doc(&wide);
    doc.easy_start(0, [9, 9, 9, 255]).unwrap();
    assert_eq!((doc.sprite().width, doc.sprite().height), (w, h));

    // A reused key gets fresh slices: one key and the face colour.
    let mut stale = made.clone();
    stale.remove_layer(group).unwrap();
    let top = stale
        .slices()
        .iter()
        .position(|slice| slice.name() == "Head:TOP")
        .unwrap();
    stale
        .edit_slice(top, |slice| {
            slice.set_color(None);
            slice.set_key(SliceKey::new(2, SliceBounds::new(0, 0, 1, 1)));
        })
        .unwrap();
    let mut doc = open_doc(&stale);
    doc.new_surface_object(&named("Head")).unwrap();
    let fresh_top = doc
        .sprite()
        .slices()
        .iter()
        .find(|slice| slice.name() == "Head:TOP")
        .unwrap();
    assert_eq!(fresh_top.color(), Some(Face::Top.color()));
    assert_eq!(
        fresh_top.key_at(2).unwrap().bounds(),
        fresh_top.key_at(0).unwrap().bounds()
    );
}

#[test]
fn surface_object_priority_and_ghost_visibility() {
    let base = root(2);
    let mut sprite = with_objects(&base, &["A", "B", "C"]);
    // Unpainted objects have the whole box as volume and go by creation order.
    assert_eq!(
        priorities(&sprite),
        keyed(&[("", 0), ("A", 1), ("B", 2), ("C", 3)])
    );
    let objects = resolve_objects(&sprite);
    assert!(objects.iter().all(|object| object.volume == 48));
    assert!(objects.iter().all(|object| object.size == MODEL));

    // A smaller drawn volume is in front; frame 1 does not count.
    paint(&mut sprite, "A", 0, Face::Front, 2, 1, [255, 0, 0, 255]);
    paint(&mut sprite, "C", 0, Face::Front, 0, 0, [0, 255, 0, 255]);
    paint(&mut sprite, "C", 0, Face::Front, 1, 0, [0, 255, 0, 255]);
    paint(&mut sprite, "B", 1, Face::Front, 0, 0, [0, 0, 255, 255]);
    let objects = resolve_objects(&sprite);
    assert_eq!(
        objects.iter().map(|o| o.volume).collect::<Vec<_>>(),
        [48, 2, 48, 4]
    );
    assert_eq!(
        priorities(&sprite),
        keyed(&[("", 0), ("A", 3), ("B", 1), ("C", 2)])
    );

    // Manual ranks are in front of automatic ones, a higher rank in front of a lower one, and
    // equal ranks fall back to volume and then order.
    let mut document = open_doc(&sprite);
    let rank = |rank| ObjectEdit {
        rank: Some(rank),
        ..ObjectEdit::default()
    };
    document.set_surface_object("B", &rank(0)).unwrap();
    assert_eq!(document.session().undo_label(), Some(EDIT_OBJECT_LABEL));
    assert_eq!(
        meta_text(document.sprite(), "B"),
        "key=B;o=0,0,0;rank=0;order=2"
    );
    assert_eq!(
        priorities(document.sprite()),
        keyed(&[("", 0), ("A", 2), ("B", 3), ("C", 1)])
    );
    document.set_surface_object(ROOT_KEY, &rank(0)).unwrap();
    assert_eq!(
        priorities(document.sprite()),
        keyed(&[("", 2), ("A", 1), ("B", 3), ("C", 0)])
    );
    document.set_surface_object(ROOT_KEY, &rank(15)).unwrap();
    document.set_surface_object("B", &rank(9)).unwrap();
    assert_eq!(
        priorities(document.sprite()),
        keyed(&[("", 3), ("A", 1), ("B", 2), ("C", 0)])
    );
    document.set_surface_object("B", &rank(-5)).unwrap();
    assert_eq!(
        priorities(document.sprite()),
        keyed(&[("", 3), ("A", 2), ("B", 0), ("C", 1)])
    );
    document.set_surface_object("A", &rank(3)).unwrap();
    document.set_surface_object("C", &rank(3)).unwrap();
    assert_eq!(
        priorities(document.sprite()),
        keyed(&[("", 3), ("A", 2), ("B", 0), ("C", 1)])
    );
    document.set_surface_object("C", &rank(4)).unwrap();
    assert_eq!(
        priorities(document.sprite()),
        keyed(&[("", 3), ("A", 1), ("B", 0), ("C", 2)])
    );
    assert_eq!(
        root_props(document.sprite()),
        RootProps {
            rank: 15,
            hidden: false
        }
    );

    // Hiding: the root's flag is stored on the sprite, a group's is its eye. Both are undone.
    let shown = document.sprite().clone();
    document
        .set_surface_object(
            ROOT_KEY,
            &ObjectEdit {
                visible: Some(false),
                name: Some("Ignored".into()),
                ..ObjectEdit::default()
            },
        )
        .unwrap();
    assert_eq!(
        document
            .sprite()
            .user_data
            .user_properties()
            .unwrap()
            .get("easymetric_root"),
        Some(&PropertyValue::String("rank=15;hidden=1".into()))
    );
    assert!(!resolve_objects(document.sprite())[0].visible);
    assert_eq!(
        object_name(document.sprite(), ROOT_KEY).as_deref(),
        Some(ROOT_NAME)
    );
    let group = group_id(document.sprite(), "B");
    document
        .set_surface_object(
            "B",
            &ObjectEdit {
                visible: Some(false),
                name: Some("Hat".into()),
                rank: None,
            },
        )
        .unwrap();
    let hidden = document.sprite().clone();
    let layer = hidden.layer(group).unwrap();
    assert!(!layer.visible());
    assert_eq!(layer.name(), "Object: Hat");
    assert_eq!(meta_text(&hidden, "B"), "key=B;o=0,0,0;rank=-5;order=2");
    let b = resolve_objects(&hidden)
        .into_iter()
        .find(|o| o.key == "B")
        .unwrap();
    assert_eq!((b.name.as_str(), b.visible), ("Hat", false));
    assert_eq!(resolve_object_key(&hidden, "Hat").as_deref(), Some("B"));
    document
        .set_surface_object(
            "B",
            &ObjectEdit {
                name: Some(String::new()),
                visible: Some(true),
                rank: None,
            },
        )
        .unwrap();
    assert_eq!(
        document.sprite().layer(group).unwrap().name(),
        "Object: Hat"
    );
    assert!(document.sprite().layer(group).unwrap().visible());
    assert!(document.undo().is_some());
    assert!(*document.sprite() == hidden);
    assert!(document.undo().is_some());
    assert!(document.undo().is_some());
    assert!(*document.sprite() == shown);
    assert_eq!(
        error(document.set_surface_object("Nope", &rank(1))),
        "no such object"
    );

    // Editing the root without changes still stores its settings once.
    let mut plain = Document::new(Project::new(base.clone()));
    assert!(
        plain
            .set_surface_object(ROOT_KEY, &ObjectEdit::default())
            .unwrap()
            .is_some()
    );
    assert_eq!(
        plain
            .sprite()
            .user_data
            .user_properties()
            .unwrap()
            .get("easymetric_root"),
        Some(&PropertyValue::String("rank=-1;hidden=0".into()))
    );
    assert!(
        plain
            .set_surface_object(ROOT_KEY, &ObjectEdit::default())
            .unwrap()
            .is_none()
    );
    let mut numeric = base.clone();
    numeric
        .user_data
        .set_user_property("easymetric_root", PropertyValue::I32(3))
        .unwrap();
    assert_eq!(root_props(&numeric), RootProps::default());

    // The composite leaves out hidden and empty objects; a lone root is always drawn.
    assert_eq!(
        composited_objects(&hidden, 0)
            .into_iter()
            .map(|o| o.key)
            .collect::<Vec<_>>(),
        ["A", "C"]
    );
    let mut lone = base.clone();
    lone.user_data
        .set_user_property(
            "easymetric_root",
            PropertyValue::String("rank=-1;hidden=1".into()),
        )
        .unwrap();
    assert_eq!(composited_objects(&lone, 0).len(), 1);
    assert_eq!(resolve_objects(&lone)[0].priority, 0);
    let mut faint = with_objects(&base, &["F"]);
    paint(&mut faint, "F", 0, Face::Top, 0, 0, [1, 2, 3, 16]);
    assert!(!is_drawn(&faint, "F", 0));
    paint_layer(&mut faint, "F", true, 0, Face::Left, 1, 3, [1, 2, 3, 17]);
    assert!(is_drawn(&faint, "F", 0));
    assert!(!is_drawn(&faint, "F", 1));
    assert!(!is_drawn(&faint, ROOT_KEY, 0));

    // A face is Base with Texture drawn over it.
    let mut layered = with_objects(&base, &["L"]);
    paint(&mut layered, "L", 0, Face::Right, 0, 0, [255, 0, 0, 255]);
    paint_layer(
        &mut layered,
        "L",
        true,
        0,
        Face::Right,
        0,
        0,
        [0, 0, 255, 128],
    );
    paint_layer(
        &mut layered,
        "L",
        true,
        0,
        Face::Right,
        1,
        0,
        [0, 0, 255, 128],
    );
    paint(&mut layered, "L", 0, Face::Right, 0, 1, [10, 20, 30, 255]);
    let right = face_image(&layered, "L", 0, Face::Right).unwrap();
    assert_eq!((right.width(), right.height()), (2, 4));
    assert_eq!(pixel(&right, 0, 0), [127, 0, 128, 255]);
    assert_eq!(pixel(&right, 1, 0), [0, 0, 255, 128]);
    assert_eq!(pixel(&right, 0, 1), [10, 20, 30, 255]);
    assert_eq!(pixel(&right, 1, 1), [0; 4]);
    assert!(face_image(&layered, "Nope", 0, Face::Right).is_none());

    // The faded overlay shows the first other object drawn where the focused face is not.
    let mut focused = Image::blank(3, 1, Depth::Rgba, 0).unwrap();
    focused.set_pixel(0, 0, &[1, 1, 1, 17]);
    focused.set_pixel(1, 0, &[1, 1, 1, 16]);
    let mut front = Image::blank(3, 1, Depth::Rgba, 0).unwrap();
    front.set_pixel(0, 0, &[9, 9, 9, 255]);
    front.set_pixel(1, 0, &[10, 20, 30, 16]);
    front.set_pixel(2, 0, &[70, 80, 90, 17]);
    let mut behind = Image::blank(3, 1, Depth::Rgba, 0).unwrap();
    behind.fill_pixel(&[40, 50, 60, 255]);
    let overlay = ghost_overlay(&focused, &[front, behind]);
    assert_eq!(
        region(&overlay, whole(&overlay)),
        [[0; 4], [40, 50, 60, GHOST_ALPHA], [70, 80, 90, GHOST_ALPHA]]
    );
    assert_eq!(GHOST_ALPHA, 90);

    // A negative rank other than -1 is still automatic: volume decides.
    let mut auto = open_doc(&sprite);
    auto.set_surface_object("A", &rank(-5)).unwrap();
    assert_eq!(
        priorities(auto.sprite()),
        keyed(&[("", 0), ("A", 3), ("B", 1), ("C", 2)])
    );

    // A hidden object stays out of the composite even when drawn.
    let mut drawn = hidden.clone();
    paint(&mut drawn, "B", 0, Face::Front, 5, 3, [7, 7, 7, 255]);
    assert!(is_drawn(&drawn, "B", 0));
    assert_eq!(
        composited_objects(&drawn, 0)
            .into_iter()
            .map(|o| o.key)
            .collect::<Vec<_>>(),
        ["A", "C"]
    );

    // Both layers semi-transparent: alphas combine and colours are rounded.
    let mut soft = with_objects(&base, &["S"]);
    paint(&mut soft, "S", 0, Face::Top, 0, 0, [255, 0, 0, 128]);
    paint_layer(&mut soft, "S", true, 0, Face::Top, 0, 0, [0, 0, 255, 128]);
    let top = face_image(&soft, "S", 0, Face::Top).unwrap();
    assert_eq!(pixel(&top, 0, 0), [85, 0, 171, 191]);

    // A cel drawn at an offset is read in place.
    let mut shifted = with_objects(&base, &["O"]);
    paint(&mut shifted, "O", 0, Face::Right, 1, 2, [4, 5, 6, 255]);
    paint(&mut shifted, "O", 0, Face::Front, 5, 3, [4, 5, 6, 1]);
    let before_box = painted_box(&shifted, "O", 0).unwrap();
    assert_eq!((before_box.lo, before_box.hi), ([5, 2, 0], [6, 4, 1]));
    let before_face = face_image(&shifted, "O", 0, Face::Right).unwrap();
    let o_base = object_layers(&shifted, "O").base.unwrap();
    shift_cel(&mut shifted, o_base, 0, 1, 2);
    assert_eq!(painted_box(&shifted, "O", 0), Some(before_box));
    let after_face = face_image(&shifted, "O", 0, Face::Right).unwrap();
    assert_eq!(
        region(&after_face, whole(&after_face)),
        region(&before_face, whole(&before_face))
    );

    // Sheets that are not RGBA are not read.
    let mut indexed = Sprite::empty(18, 8, Depth::Indexed).unwrap();
    indexed.append_frame(100).unwrap();
    let layer = indexed.add_layer(Layer::image("Layer 1"), 0).unwrap();
    let mut ink = Image::blank(18, 8, Depth::Indexed, 0).unwrap();
    ink.fill_pixel(&[3]);
    indexed.set_cel(0, layer, Cel::image(ink)).unwrap();
    assert!(face_image(&indexed, ROOT_KEY, 0, Face::Front).is_none());
    assert_eq!(painted_box(&indexed, ROOT_KEY, 0), None);
}

#[test]
fn surface_delete_updates_focus_and_all_frames() {
    let base = root(2);
    let mut sprite = with_objects(&base, &["A", "B", "C"]);
    for frame in 0..2 {
        paint(&mut sprite, "B", frame, Face::Back, 1, 2, [5, 6, 7, 255]);
        paint(
            &mut sprite,
            "C",
            frame,
            Face::Down,
            3,
            1,
            [8, 9, frame as u8, 255],
        );
    }
    let (w, h) = sheet();
    let band = i32::from(h);
    let b_layers: Vec<_> = {
        let group = group_id(&sprite, "B");
        let index = sprite
            .layers()
            .iter()
            .position(|l| l.id() == group)
            .unwrap();
        sprite.layers()[index..index + 4]
            .iter()
            .map(Layer::id)
            .collect()
    };
    let c_faces: Vec<_> = (0..2)
        .map(|frame| {
            Face::ALL.map(|face| {
                let face = face_image(&sprite, "C", frame, face).unwrap();
                region(&face, whole(&face))
            })
        })
        .collect();
    let all = listed(&["", "A", "B", "C"]);
    let mut document = open_doc(&sprite);

    // The root and unknown keys are refused.
    assert_eq!(
        error(document.delete_surface_object(ROOT_KEY)),
        "Object 1 cannot be deleted"
    );
    assert_eq!(error(document.delete_surface_object("Q")), "no such object");
    assert!(*document.sprite() == sprite);

    // Deleting B takes its layers on every frame and its slices; C moves up into its band.
    document.delete_surface_object("B").unwrap();
    assert_eq!(document.session().undo_label(), Some(DELETE_OBJECT_LABEL));
    let after = document.sprite().clone();
    for id in &b_layers {
        assert!(after.layer(*id).is_none());
        assert!((0..2).all(|frame| after.cel(frame, *id).is_none()));
    }
    let mut expected = object_slices(ROOT_KEY, 0);
    expected.extend(object_slices("A", band));
    expected.extend(object_slices("C", 2 * band));
    assert_eq!(slices(&after), expected);
    assert_eq!((after.width, after.height), (w, 3 * h));
    for frame in 0..2u16 {
        for face in Face::ALL {
            let image = face_image(&after, "C", frame, face).unwrap();
            assert_eq!(
                region(&image, whole(&image)),
                c_faces[usize::from(frame)][face.index()]
            );
        }
    }
    assert_eq!(meta_text(&after, "C"), "key=C;o=0,0,0;rank=-1;order=3");
    assert_eq!(
        meta_text(&with_objects(&after, &["D"]), "D"),
        "key=D;o=0,0,0;rank=-1;order=4"
    );

    // The focus falls back to the object listed before the deleted one.
    assert_eq!(focus_after(&after, &all, "B"), "A");
    assert_eq!(focus_after(&after, &all, "C"), "C");
    assert_eq!(focus_after(&after, &all, ROOT_KEY), "");
    assert_eq!(previous_object_key(&after, &all, "Q"), "C");
    assert_eq!(previous_object_key(&after, &all, "C"), "A");
    assert_eq!(previous_object_key(&after, &all, ""), "");
    let name = object_name(&sprite, "B").unwrap();
    let previous = object_name(&after, &focus_after(&after, &all, "B")).unwrap();
    assert_eq!(
        delete_prompt(&name, &previous),
        [
            "Delete \"B\" and everything drawn in it (all frames)?".to_owned(),
            "You will be on \"A\" afterwards. Undo (Ctrl+Z) brings it back.".to_owned(),
        ]
    );
    assert_eq!(
        deleted_tip(&name, &previous),
        "Deleted \"B\"; now on \"A\" (undo to restore)"
    );
    document.delete_surface_object("A").unwrap();
    assert_eq!(focus_after(document.sprite(), &all, "A"), "");
    assert_eq!(focus_after(document.sprite(), &all, "B"), "");
    assert_eq!(previous_object_key(document.sprite(), &all, "Q"), "C");

    // Deleting the last object trims the canvas to the root sheet and keeps the root.
    document.delete_surface_object("C").unwrap();
    let trimmed = document.sprite().clone();
    assert_eq!((trimmed.width, trimmed.height), (w, h));
    assert_eq!(slices(&trimmed), object_slices(ROOT_KEY, 0));
    assert_eq!(tree(&trimmed), tree(&base));
    assert_eq!(previous_object_key(&trimmed, &all, "Q"), "");

    // Undo brings every step back exactly.
    for _ in 0..3 {
        assert!(document.undo().is_some());
    }
    assert!(*document.sprite() == sprite);

    // Undoing a creation leaves the focus on the object before it.
    let mut doc = open_doc(&with_objects(&base, &["A"]));
    doc.new_surface_object(&named("N")).unwrap();
    let shown = listed(&["", "A", "N"]);
    assert_eq!(focus_after(doc.sprite(), &shown, "N"), "N");
    assert!(doc.undo().is_some());
    assert_eq!(focus_after(doc.sprite(), &shown, "N"), "A");

    // A group removed in the timeline leaves its slices and band until reconciled.
    let mut removed = sprite.clone();
    removed.remove_layer(group_id(&sprite, "B")).unwrap();
    let mut extra = Slice::with_keys(
        "B:NOTE",
        vec![SliceKey::new(0, SliceBounds::new(0, 0, 1, 1))],
    );
    extra.set_color(None);
    removed.add_slice(extra);
    assert_eq!(atlas_size(&removed), (u32::from(w), 4 * u32::from(h)));
    let mut doc = open_doc(&removed);
    assert!(doc.reconcile_surface_objects().unwrap().is_some());
    assert_eq!(doc.session().undo_label(), Some(RESIZE_OBJECTS_LABEL));
    let fixed = doc.sprite().clone();
    let mut expected = object_slices(ROOT_KEY, 0);
    expected.extend(object_slices("A", band));
    expected.extend(object_slices("C", 2 * band));
    expected.push((
        "B:NOTE".to_owned(),
        Rect {
            x: 0,
            y: 0,
            w: 1,
            h: 1,
        },
    ));
    let mut got = slices(&fixed);
    got.sort_by(|a, b| a.0.cmp(&b.0));
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(got, expected);
    assert_eq!((fixed.width, fixed.height), (w, 3 * h));
    let image = face_image(&fixed, "C", 1, Face::Down).unwrap();
    assert_eq!(
        region(&image, whole(&image)),
        c_faces[1][Face::Down.index()]
    );
    assert!(doc.reconcile_surface_objects().unwrap().is_none());

    // Only the slices of the removed object go; a lone orphan slice is enough to change.
    let mut orphan = with_objects(&base, &["A"]);
    let a_group = group_id(&orphan, "A");
    let mut stray = Slice::with_keys(
        "Z:TOP",
        vec![SliceKey::new(0, SliceBounds::new(0, 0, 1, 1))],
    );
    stray.set_color(None);
    orphan.add_slice(stray);
    let mut doc = open_doc(&orphan);
    assert!(doc.reconcile_surface_objects().unwrap().is_some());
    assert_eq!(slices(doc.sprite()), slices(&with_objects(&base, &["A"])));

    // The last group removed: the canvas goes back to the root sheet, at the root's sizes.
    orphan.remove_layer(a_group).unwrap();
    let mut doc = open_doc(&orphan);
    assert!(doc.reconcile_surface_objects().unwrap().is_some());
    assert_eq!((doc.sprite().width, doc.sprite().height), (w, h));
    assert_eq!(slices(doc.sprite()), object_slices(ROOT_KEY, 0));

    // Removing the newest group only shrinks the canvas.
    let mut last = sprite.clone();
    last.remove_layer(group_id(&sprite, "C")).unwrap();
    let mut doc = open_doc(&last);
    assert!(doc.reconcile_surface_objects().unwrap().is_some());
    assert_eq!((doc.sprite().width, doc.sprite().height), (w, 3 * h));
    assert!(
        open_doc(&sprite)
            .reconcile_surface_objects()
            .unwrap()
            .is_none()
    );

    // Objects still close their bands when the root has lost its sheets.
    let mut rootless = with_objects(&base, &["A", "B"]);
    drop_root_sheets(&mut rootless);
    let mut doc = open_doc(&rootless);
    doc.delete_surface_object("A").unwrap();
    assert_eq!(band_y(doc.sprite(), "B"), band);
    assert_eq!((doc.sprite().width, doc.sprite().height), (w, 2 * h));
}

#[test]
fn surface_new_object_respects_bounds_and_frame() {
    let base = root(3);
    let mut sprite = with_objects(&base, &["Ref"]);

    // Names of the place choices.
    for (name, place) in [
        ("above", Place::Above),
        ("top", Place::Above),
        ("below", Place::Below),
        ("bottom", Place::Below),
        ("right", Place::Right),
        ("left", Place::Left),
        ("front", Place::Front),
        ("back", Place::Back),
        ("center", Place::Center),
        ("Above", Place::Center),
        ("", Place::Center),
    ] {
        assert_eq!(Place::from_name(name), place, "{name}");
    }

    // With nothing drawn, the block is placed against the whole model.
    let placed = |sprite: &Sprite, block, place| place_block(sprite, "Ref", 0, block, place);
    let fit = |block, origin, fits| Placement {
        block,
        origin,
        fits,
    };
    assert_eq!(
        placed(&sprite, [2, 2, 2], Place::Center),
        fit([2, 2, 2], [2, 1, 0], true)
    );
    assert_eq!(
        placed(&sprite, [3, 1, 1], Place::Center),
        fit([3, 1, 1], [1, 1, 0], true)
    );
    assert_eq!(
        placed(&sprite, [2, 2, 2], Place::Above),
        fit([2, 2, 2], [2, 0, 0], false)
    );
    assert_eq!(
        placed(&sprite, [2, 2, 1], Place::Below),
        fit([2, 2, 1], [2, 2, 0], false)
    );
    assert_eq!(
        placed(&sprite, [8, 1, 1], Place::Center),
        fit([6, 1, 1], [0, 1, 0], false)
    );
    assert_eq!(
        placed(&sprite, [1, 5, 1], Place::Center),
        fit([1, 4, 1], [2, 0, 0], false)
    );
    assert_eq!(
        placed(&sprite, [1, 1, 1], Place::Front),
        fit([1, 1, 1], [2, 1, 1], false)
    );
    assert_eq!(
        placed(&sprite, [1, 1, 1], Place::Back),
        fit([1, 1, 1], [2, 1, 0], false)
    );

    // A drawn reference: its box comes from every drawn face, through the flips.
    assert_eq!(painted_box(&sprite, "Ref", 0), None);
    paint(&mut sprite, "Ref", 0, Face::Front, 2, 1, [1, 2, 3, 255]);
    assert_eq!(
        painted_box(&sprite, "Ref", 0),
        Some(PaintedBox {
            lo: [2, 1, 0],
            hi: [3, 2, 2]
        })
    );
    assert_eq!(
        placed(&sprite, [1, 1, 1], Place::Right),
        fit([1, 1, 1], [3, 1, 0], true)
    );
    assert_eq!(
        placed(&sprite, [2, 1, 1], Place::Left),
        fit([2, 1, 1], [0, 1, 0], true)
    );
    assert_eq!(
        placed(&sprite, [3, 1, 1], Place::Left),
        fit([3, 1, 1], [0, 1, 0], false)
    );
    assert_eq!(
        placed(&sprite, [2, 1, 1], Place::Center),
        fit([2, 1, 1], [1, 1, 0], true)
    );
    assert_eq!(
        placed(&sprite, [1, 1, 1], Place::Above),
        fit([1, 1, 1], [2, 0, 0], true)
    );
    assert_eq!(
        placed(&sprite, [1, 2, 1], Place::Below),
        fit([1, 2, 1], [2, 2, 0], true)
    );
    assert_eq!(
        placed(&sprite, [1, 1, 1], Place::Center),
        fit([1, 1, 1], [2, 1, 0], true)
    );
    let mut faces = sprite.clone();
    paint(&mut faces, "Ref", 0, Face::Right, 0, 3, [1, 2, 3, 255]);
    let right = painted_box(&faces, "Ref", 0).unwrap();
    assert_eq!((right.lo, right.hi), ([2, 1, 1], [3, 4, 2]));
    paint(&mut faces, "Ref", 0, Face::Top, 4, 0, [1, 2, 3, 255]);
    paint(&mut faces, "Ref", 0, Face::Back, 0, 0, [1, 2, 3, 255]);
    let mixed = painted_box(&faces, "Ref", 0).unwrap();
    assert_eq!((mixed.lo, mixed.hi), ([2, 0, 0], [6, 4, 2]));
    assert_eq!(mixed.volume(), 32);
    let mut sides = sprite.clone();
    paint(&mut sides, "Ref", 0, Face::Down, 1, 0, [1, 2, 3, 255]);
    paint(&mut sides, "Ref", 0, Face::Left, 0, 0, [1, 2, 3, 255]);
    let sides = painted_box(&sides, "Ref", 0).unwrap();
    assert_eq!((sides.lo, sides.hi), ([1, 0, 0], [3, 2, 2]));
    let mut down = base.clone();
    paint(&mut down, ROOT_KEY, 0, Face::Down, 0, 1, [1, 2, 3, 255]);
    let down = painted_box(&down, ROOT_KEY, 0).unwrap();
    assert_eq!((down.lo, down.hi), ([0, 0, 0], [1, 4, 1]));
    assert_eq!(painted_box(&sprite, "Ref", 1), None);
    assert_eq!(painted_box(&sprite, "Ref", 7), None);
    assert_eq!(painted_box(&sprite, "Nope", 0), None);
    assert_eq!(
        PaintedBox {
            lo: [3, 0, 0],
            hi: [1, 2, 2]
        }
        .volume(),
        0
    );

    // The reference is found by key, group name or display name; the root by its aliases.
    let mut named_sprite = with_objects(&sprite, &["Hat", "Ref"]);
    let hat = group_id(&named_sprite, "Hat");
    named_sprite
        .edit_layer(hat, |layer| layer.set_name("Object: Ref2"))
        .unwrap();
    for (text, key) in [
        ("", Some("")),
        ("Object 1", Some("")),
        ("root", Some("")),
        ("Ref", Some("Ref")),
        ("Object: Ref", Some("Ref")),
        ("Hat", Some("Hat")),
        ("Ref2", Some("Hat")),
        ("Object: Ref2", Some("Hat")),
        ("Missing", None),
    ] {
        assert_eq!(
            resolve_object_key(&named_sprite, text).as_deref(),
            key,
            "{text}"
        );
    }

    // The block is painted on its frame only, clamped to the last frame, in an opaque colour.
    let spec = NewObject {
        name: "Box".into(),
        block: Some(BlockSpec {
            size: [2, 1, 1],
            origin: [1, 2, 0],
            frame: 9,
            color: [200, 10, 20, 7],
        }),
    };
    let mut document = open_doc(&sprite);
    let (key, _) = document.new_surface_object(&spec).unwrap();
    assert_eq!(document.session().undo_label(), Some(NEW_OBJECT_LABEL));
    let made = document.sprite().clone();
    let band = 2 * i32::from(sheet().1);
    let layers = object_layers(&made, &key);
    let color = [200, 10, 20, 255];
    let front = face_rect(Face::Front, band);
    let base_image = image(&made, 2, layers.base.unwrap());
    for v in 0..4 {
        for u in 0..6 {
            let inside = (1..3).contains(&u) && v == 2;
            let want = if inside { color } else { [0; 4] };
            assert_eq!(
                pixel(base_image, front.x + u, front.y + v),
                want,
                "front {u},{v}"
            );
        }
    }
    let back = face_rect(Face::Back, band);
    for u in 0..6 {
        let want = if (3..5).contains(&u) { color } else { [0; 4] };
        assert_eq!(pixel(base_image, back.x + u, back.y + 2), want, "back {u}");
    }
    assert_eq!(
        painted_box(&made, &key, 2),
        Some(PaintedBox {
            lo: [1, 2, 0],
            hi: [3, 3, 1]
        })
    );
    let depth = image(&made, 2, layers.depth.unwrap());
    for face in Face::ALL {
        let rect = face_rect(face, band);
        assert!(
            region(depth, rect)
                .iter()
                .all(|p| *p == [128, 128, 128, 255])
        );
        assert!(
            region(depth, face_rect(face, 0))
                .iter()
                .all(|p| *p == [0; 4])
        );
    }
    for frame in 0..2 {
        for layer in [layers.base, layers.texture, layers.depth] {
            let sheet = image(&made, frame, layer.unwrap());
            assert!(region(sheet, whole(sheet)).iter().all(|p| *p == [0; 4]));
        }
    }
    let texture = image(&made, 2, layers.texture.unwrap());
    assert!(region(texture, whole(texture)).iter().all(|p| *p == [0; 4]));
    // The reference object is untouched.
    let reference = object_layers(&made, "Ref").base.unwrap();
    let before = object_layers(&sprite, "Ref").base.unwrap();
    for face in Face::ALL {
        let rect = face_rect(face, i32::from(sheet().1));
        assert_eq!(
            region(image(&made, 0, reference), rect),
            region(image(&sprite, 0, before), rect)
        );
    }
    assert!(document.undo().is_some());
    assert!(*document.sprite() == sprite);

    // Sizes are clamped to 1..=model and origins into the model.
    let clamped = NewObject {
        name: "Clamp".into(),
        block: Some(BlockSpec {
            size: [0, 9, 1],
            origin: [-3, 0, 5],
            ..BlockSpec::default()
        }),
    };
    let (key, _) = document.new_surface_object(&clamped).unwrap();
    assert_eq!(
        painted_box(document.sprite(), &key, 0),
        Some(PaintedBox {
            lo: [0, 0, 1],
            hi: [1, 4, 2]
        })
    );
    let defaults = BlockSpec::default();
    assert_eq!(
        (
            defaults.size,
            defaults.origin,
            defaults.frame,
            defaults.color
        ),
        ([8; 3], [0; 3], 0, NEW_OBJECT_COLOR)
    );
    assert_eq!(NEW_OBJECT_COLOR, [34, 32, 52, 255]);
    let (key, _) = document
        .new_surface_object(&NewObject {
            name: "Default".into(),
            block: Some(BlockSpec::default()),
        })
        .unwrap();
    let full = painted_box(document.sprite(), &key, 0).unwrap();
    assert_eq!((full.lo, full.hi), ([0; 3], [6, 4, 2]));
    let front = object_rects(document.sprite(), &key)[Face::Front.index()];
    let layer = object_layers(document.sprite(), &key).base.unwrap();
    assert_eq!(
        pixel(image(document.sprite(), 0, layer), front.x, front.y),
        NEW_OBJECT_COLOR
    );

    // A root whose faces do not match its box is conformed with the new object, in one step.
    let mut uneven = base.clone();
    let top = uneven
        .slices()
        .iter()
        .position(|slice| slice.name() == "TOP")
        .unwrap();
    let rect = face_rect(Face::Top, 0);
    uneven
        .edit_slice(top, |slice| {
            slice.set_key(SliceKey::new(
                0,
                SliceBounds::new(rect.x, rect.y, u32::from(rect.w), 3),
            ))
        })
        .unwrap();
    let mut doc = open_doc(&uneven);
    doc.new_surface_object(&named("Even")).unwrap();
    let rects: BTreeMap<_, _> = Face::ALL
        .into_iter()
        .map(|face| (face, object_rects(doc.sprite(), ROOT_KEY)[face.index()]))
        .collect();
    let want: BTreeMap<_, _> = Face::ALL
        .into_iter()
        .map(|face| (face, face_rect(face, 0)))
        .collect();
    assert_eq!(rects, want);
    assert!(doc.undo().is_some());
    assert!(*doc.sprite() == uneven);

    // A block cut to the model while its origin is already 0 does not fit.
    let mut narrow = with_objects(&base, &["Ref"]);
    paint(&mut narrow, "Ref", 0, Face::Front, 4, 1, [1, 2, 3, 255]);
    paint(&mut narrow, "Ref", 0, Face::Front, 5, 1, [1, 2, 3, 255]);
    assert_eq!(
        placed(&narrow, [10, 1, 1], Place::Center),
        fit([6, 1, 1], [0, 1, 0], false)
    );
}
