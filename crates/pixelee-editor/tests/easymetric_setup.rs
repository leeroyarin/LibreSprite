// SPDX-License-Identifier: GPL-2.0-only

use pixelee_codecs::Project;
use pixelee_core::user_data::PropertyValue;
use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Slice, SliceBounds, SliceKey,
    SmartObject, Sprite, Tileset, UserData,
};
use pixelee_editor::Document;
use pixelee_editor::easymetric::{
    BASE, BlockPlan, CONVERT_TO_GROUPS_LABEL, DEPTH, EASY_START_LABEL, SMART_OBJECTS_LABEL, Seed,
    SetupKind, TEXTURE, easy_seed_size, setup_kind, shared_layers, starter_pixel,
};
use pixelee_editor::smart_object::{FileInfo, SourceCache, SourceFiles, Sources};
use pixelee_model3d::{Face, FaceSizes};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

const SHARED: &str = "Setup Shared Easymetric Layers";
const MIGRATED: &str = "Setup Shared Easymetric Layers (UV Sheets)";

/// A fake disk that records writes and can refuse them.
#[derive(Default)]
struct Disk {
    files: RefCell<HashMap<PathBuf, (Vec<u8>, i64)>>,
    clock: Cell<i64>,
    full: Cell<bool>,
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
        self.files
            .borrow()
            .get(path)
            .map(|(bytes, _)| bytes.clone())
            .ok_or(io::ErrorKind::NotFound.into())
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.full.get() {
            return Err(io::Error::other("disk is full"));
        }
        self.clock.set(self.clock.get() + 1);
        self.files
            .borrow_mut()
            .insert(path.to_path_buf(), (bytes.to_vec(), self.clock.get()));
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

fn texture_path() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\art\Surface_Texture.aseprite"
    } else {
        "/art/Surface_Texture.aseprite"
    })
}

fn sprite(width: u16, height: u16) -> Sprite {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    sprite.append_frame(100).unwrap();
    sprite
}

fn add(sprite: &mut Sprite, name: &str, level: u16, image: Option<Image>) -> LayerId {
    let id = sprite.add_layer(Layer::image(name), level).unwrap();
    if let Some(image) = image {
        sprite.set_cel(0, id, Cel::image(image)).unwrap();
    }
    id
}

fn group(sprite: &mut Sprite, name: &str, level: u16) -> LayerId {
    sprite.add_layer(Layer::group(name), level).unwrap()
}

/// An image whose every pixel is distinct, so a moved or flipped copy is detected.
fn pattern(width: u16, height: u16, seed: u8) -> Image {
    let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    for y in 0..height {
        for x in 0..width {
            image.set_pixel(x, y, &[seed, x as u8, y as u8, 255]);
        }
    }
    image
}

fn solid(width: u16, height: u16, rgba: Rgba) -> Image {
    let mut image = Image::blank(width, height, Depth::Rgba, 0).unwrap();
    image.fill_pixel(&rgba);
    image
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

/// Pixels of `rect` in `image`, row by row.
fn region(image: &Image, rect: Rect) -> Vec<Rgba> {
    let mut pixels = Vec::new();
    for y in 0..i32::from(rect.h) {
        for x in 0..i32::from(rect.w) {
            pixels.push(pixel(image, rect.x + x, rect.y + y));
        }
    }
    pixels
}

fn all(image: &Image) -> Vec<Rgba> {
    region(
        image,
        Rect {
            x: 0,
            y: 0,
            w: image.width(),
            h: image.height(),
        },
    )
}

/// The frame-zero rect of each face slice, by face.
fn slice_rects(sprite: &Sprite) -> BTreeMap<Face, Rect> {
    let mut rects = BTreeMap::new();
    for slice in sprite.slices() {
        let face = Face::from_name(slice.name()).expect("face slice");
        let bounds = slice.key_at(0).unwrap().bounds();
        let rect = Rect {
            x: bounds.x(),
            y: bounds.y(),
            w: bounds.width() as u16,
            h: bounds.height() as u16,
        };
        assert!(rects.insert(face, rect).is_none(), "{face:?} twice");
    }
    rects
}

fn layout_rects(sizes: &FaceSizes) -> BTreeMap<Face, Rect> {
    let layout = sizes.layout();
    Face::ALL
        .into_iter()
        .map(|face| (face, layout.face_rect(face)))
        .collect()
}

fn sizes(list: [(u32, u32); 6]) -> FaceSizes {
    let mut sizes = FaceSizes::uniform(1, 1);
    for (face, (w, h)) in Face::ALL.into_iter().zip(list) {
        sizes.set(face, w, h);
    }
    sizes
}

/// Runs setup, checks its undo label and that undo puts the document back.
fn setup_and_undo(sprite: &Sprite, seed: Seed, label: &str) -> Sprite {
    let mut document = Document::new(Project::new(sprite.clone()));
    assert!(document.setup_six_surfaces(seed).unwrap().is_some());
    assert_eq!(document.session().undo_label(), Some(label));
    let result = document.sprite().clone();
    assert!(document.undo().is_some());
    assert!(document.sprite() == sprite, "undo restores the sprite");
    assert!(document.redo().is_some());
    assert!(*document.sprite() == result, "redo repeats the setup");
    result
}

fn object_group(sprite: &mut Sprite, name: &str, level: u16, value: PropertyValue) -> LayerId {
    let id = group(sprite, name, level);
    let mut map = BTreeMap::new();
    map.insert("easymetric".to_owned(), value);
    let mut data = UserData::default();
    data.set_property_map(0, map).unwrap();
    sprite
        .edit_layer(id, |layer| layer.set_user_data(data))
        .unwrap();
    id
}

#[test]
fn surface_setup_layer_lookup_preserves_single_layer() {
    // A lone layer becomes Surface_Base with its pixels, and only slices are added.
    let mut lone = sprite(24, 24);
    let layer = add(&mut lone, "Layer 1", 0, Some(pattern(24, 24, 7)));
    assert_eq!(setup_kind(&lone), SetupKind::Shared);
    let done = setup_and_undo(&lone, Seed::Starter, SHARED);
    assert_eq!(tree(&done), names(&[(BASE, 0)]));
    assert_eq!(done.layer(layer).unwrap().name(), BASE);
    assert_eq!(all(image(&done, 0, layer)), all(image(&lone, 0, layer)));
    assert_eq!((done.width, done.height), (24, 24));
    assert_eq!(slice_rects(&done), layout_rects(&FaceSizes::uniform(8, 12)));
    assert_eq!(
        shared_layers(&done),
        pixelee_editor::easymetric::SharedLayers {
            base: Some(layer),
            texture: None,
            depth: None
        }
    );

    // A canvas off the grid keeps each face's own pixels and drops the leftover strip.
    // A face slice with an empty frame-zero key counts as no slice.
    let mut odd = sprite(26, 25);
    let layer = add(&mut odd, "Background art", 0, Some(pattern(26, 25, 3)));
    odd.add_slice(Slice::with_keys(
        "TOP",
        vec![SliceKey::new(0, SliceBounds::new(3, 3, 0, 4))],
    ));
    let done = setup_and_undo(&odd, Seed::Starter, SHARED);
    assert_eq!((done.width, done.height), (24, 24));
    let rects = layout_rects(&FaceSizes::uniform(8, 12));
    for (face, rect) in &rects {
        assert_eq!(
            region(image(&done, 0, layer), *rect),
            region(image(&odd, 0, layer), *rect),
            "{face:?}"
        );
    }
    assert_eq!(slice_rects(&done), rects);

    // A sole layer inside an ordinary group counts.
    let mut grouped = sprite(6, 4);
    group(&mut grouped, "Folder", 0);
    let inner = add(&mut grouped, "Paint", 1, Some(pattern(6, 4, 1)));
    let done = setup_and_undo(&grouped, Seed::Starter, SHARED);
    assert_eq!(done.layer(inner).unwrap().name(), BASE);
    assert_eq!(tree(&done), names(&[("Folder", 0), (BASE, 1)]));

    // Base and base are found by name, before the other layers decide anything.
    for name in ["Base", "base"] {
        let mut named = sprite(6, 4);
        add(&mut named, "Sketch", 0, Some(pattern(6, 4, 2)));
        let base = add(&mut named, name, 0, Some(pattern(6, 4, 4)));
        let done = setup_and_undo(&named, Seed::Starter, SHARED);
        assert_eq!(tree(&done), names(&[("Sketch", 0), (BASE, 0)]));
        assert_eq!(done.layer(base).unwrap().name(), BASE);
    }

    // Exact names win; nothing is renamed or added.
    let mut exact = sprite(6, 4);
    let base = add(&mut exact, BASE, 0, Some(pattern(6, 4, 5)));
    let texture = add(&mut exact, TEXTURE, 0, None);
    add(&mut exact, "Base", 0, None);
    let done = setup_and_undo(&exact, Seed::Starter, SHARED);
    assert_eq!(tree(&done), tree(&exact));
    let shared = shared_layers(&done);
    assert_eq!((shared.base, shared.texture), (Some(base), Some(texture)));
    // With slices already in place, a second setup changes nothing and records no step.
    let mut document = Document::new(Project::new(done.clone()));
    assert!(
        document
            .setup_six_surfaces(Seed::Starter)
            .unwrap()
            .is_none()
    );
    assert_eq!(document.session().undo_label(), None);

    // Texture alone is shared too: no rename and no Base fallback.
    // Its canvas is fitted to the grid like a Base sheet's.
    let mut texture_only = sprite(7, 5);
    add(&mut texture_only, "Base", 0, None);
    let texture = add(&mut texture_only, TEXTURE, 0, Some(pattern(7, 5, 3)));
    let done = setup_and_undo(&texture_only, Seed::Starter, SHARED);
    assert_eq!(shared_layers(&done).base, None);
    assert_eq!(tree(&done), tree(&texture_only));
    assert_eq!((done.width, done.height), (6, 4));
    let rects = layout_rects(&FaceSizes::uniform(2, 2));
    for (face, rect) in &rects {
        assert_eq!(
            region(image(&done, 0, texture), *rect),
            region(image(&texture_only, 0, texture), *rect),
            "{face:?}"
        );
    }

    // No image layer at all: the sheets are built with the starter pattern, a face per canvas.
    let mut empty = sprite(4, 3);
    group(&mut empty, "Empty", 0);
    assert_eq!(setup_kind(&empty), SetupKind::Migrated);
    let done = setup_and_undo(&empty, Seed::Starter, MIGRATED);
    assert_eq!(
        tree(&done),
        names(&[("Empty", 0), (DEPTH, 0), (BASE, 0), (TEXTURE, 0)])
    );
    assert_eq!((done.width, done.height), (12, 6));

    // A lone legacy per-face layer is migrated, not renamed.
    for name in [
        "Surface_LEFT_Base",
        "Surface_Bottom_Texture",
        "Surface_BOTTOM",
    ] {
        let mut lone = sprite(5, 4);
        add(&mut lone, name, 0, Some(pattern(5, 4, 9)));
        assert_eq!(setup_kind(&lone), SetupKind::Migrated, "{name}");
    }
    let mut legacy = sprite(5, 4);
    add(&mut legacy, "Surface_FRONT", 0, Some(pattern(5, 4, 9)));
    assert_eq!(setup_kind(&legacy), SetupKind::Migrated);
    let done = setup_and_undo(&legacy, Seed::Starter, MIGRATED);
    assert_eq!(tree(&done), names(&[(DEPTH, 0), (BASE, 0), (TEXTURE, 0)]));
    let front = slice_rects(&done)[&Face::Front];
    assert_eq!(
        region(image(&done, 0, find(&done, BASE)), front),
        all(&pattern(5, 4, 9))
    );

    // Layers inside an object group belong to that object, not to the root model.
    let mut objects = sprite(6, 4);
    object_group(
        &mut objects,
        "Object: Head",
        0,
        PropertyValue::String("key=head".into()),
    );
    add(&mut objects, BASE, 1, Some(pattern(6, 4, 6)));
    add(&mut objects, TEXTURE, 1, None);
    let root = add(&mut objects, "Root art", 0, Some(pattern(6, 4, 8)));
    let shared = shared_layers(&objects);
    assert_eq!((shared.base, shared.texture), (Some(root), None));
    // A nested object hides its layers, but a sibling after it is still in the root model.
    let mut nested = sprite(6, 4);
    group(&mut nested, "Folder", 0);
    object_group(
        &mut nested,
        "Head",
        1,
        PropertyValue::String("key=head".into()),
    );
    add(&mut nested, "Inner", 2, None);
    let art = add(&mut nested, "Art", 1, None);
    assert_eq!(shared_layers(&nested).base, Some(art));
    // Only a text property makes an object.
    let mut not_object = sprite(6, 4);
    object_group(&mut not_object, "Folder", 0, PropertyValue::Bool(true));
    let base = add(&mut not_object, BASE, 1, None);
    assert_eq!(shared_layers(&not_object).base, Some(base));
    // Tilemaps cannot hold a sheet, so they do not count against a lone image layer.
    let mut tiles = sprite(6, 4);
    let tileset = Tileset::new(0, "tiles", 2, 2, Depth::Rgba).unwrap();
    let index = tiles.add_tileset(tileset).unwrap();
    tiles
        .add_layer(Layer::tilemap("Map", index as u32), 0)
        .unwrap();
    let art = add(&mut tiles, "Art", 0, None);
    assert_eq!(shared_layers(&tiles).base, Some(art));

    // Setup needs an RGB sprite with a frame.
    let mut indexed = Sprite::empty(6, 4, Depth::Indexed).unwrap();
    indexed.append_frame(100).unwrap();
    indexed.add_layer(Layer::image("Layer 1"), 0).unwrap();
    let mut document = Document::new(Project::new(indexed.clone()));
    assert_eq!(
        document
            .setup_six_surfaces(Seed::Starter)
            .unwrap_err()
            .to_string(),
        "Six Surface setup needs an RGB sprite"
    );
    assert!(*document.sprite() == indexed);
    let mut frameless = Sprite::empty(6, 4, Depth::Rgba).unwrap();
    frameless.add_layer(Layer::image("Layer 1"), 0).unwrap();
    let mut document = Document::new(Project::new(frameless));
    assert_eq!(
        document
            .setup_six_surfaces(Seed::Starter)
            .unwrap_err()
            .to_string(),
        "Six Surface setup needs a frame"
    );
}

/// Face sizes for the legacy tests: every face different, so the layout has unequal cells.
const LEGACY_SIZES: [(u16, u16); 6] = [(4, 3), (2, 5), (5, 4), (3, 2), (2, 4), (3, 3)];

#[derive(Clone, Copy, Debug)]
enum Legacy {
    /// `Surface_<F>_Base` and `Surface_<F>_Texture` image layers.
    Flat,
    /// A `Surface_<F>` group with a base child and a `Texture` child.
    Group,
    /// A `Surface_<F>_Group` group with `Surface_<F>_Base` and `Surface_<F>_Texture` children.
    GroupSuffix,
    /// A bare `Surface_<F>` image layer, Base only.
    Bare,
    /// A `Surface_<F>_Texture` group (an unpacked Texture) beside a `Surface_<F>_Base` layer.
    TextureGroup,
}

/// Builds a legacy document. `down` spells the Down face.
fn legacy(layout: Legacy, down: &str) -> Sprite {
    let mut sprite = sprite(9, 7);
    add(&mut sprite, "Notes", 0, Some(solid(9, 7, [1, 2, 3, 255])));
    for (index, face) in Face::ALL.into_iter().enumerate() {
        let name = if face == Face::Down {
            down
        } else {
            face.slice_name()
        };
        let (w, h) = LEGACY_SIZES[index];
        let base = Some(pattern(w, h, 10 + index as u8));
        let texture = Some(pattern(w, h, 100 + index as u8));
        match layout {
            Legacy::Flat => {
                add(&mut sprite, &format!("Surface_{name}_Base"), 0, base);
                add(&mut sprite, &format!("Surface_{name}_Texture"), 0, texture);
            }
            Legacy::Group => {
                group(&mut sprite, &format!("Surface_{name}"), 0);
                add(&mut sprite, "Paint", 1, base);
                add(&mut sprite, "Texture", 1, texture);
            }
            Legacy::GroupSuffix => {
                group(&mut sprite, &format!("Surface_{name}_Group"), 0);
                add(&mut sprite, &format!("Surface_{name}_Base"), 1, base);
                add(&mut sprite, &format!("Surface_{name}_Texture"), 1, texture);
            }
            Legacy::Bare => {
                add(&mut sprite, &format!("Surface_{name}"), 0, base);
            }
            Legacy::TextureGroup => {
                add(&mut sprite, &format!("Surface_{name}_Base"), 0, base);
                let canonical = face.slice_name();
                group(&mut sprite, &format!("Surface_{canonical}_Texture"), 0);
                add(&mut sprite, "Texture", 1, texture);
            }
        }
    }
    add(&mut sprite, "Top art", 0, Some(solid(9, 7, [4, 5, 6, 255])));
    sprite
}

#[test]
fn surface_setup_migrates_each_legacy_layout() {
    let expected_sizes = sizes(LEGACY_SIZES.map(|(w, h)| (u32::from(w), u32::from(h))));
    let rects = layout_rects(&expected_sizes);
    let sheet = expected_sizes.layout().sheet_size();
    for layout in [
        Legacy::Flat,
        Legacy::Group,
        Legacy::GroupSuffix,
        Legacy::Bare,
        Legacy::TextureGroup,
    ] {
        for down in ["DOWN", "BOTTOM", "Bottom"] {
            let old = legacy(layout, down);
            assert_eq!(setup_kind(&old), SetupKind::Migrated, "{layout:?} {down}");
            let done = setup_and_undo(&old, Seed::Starter, MIGRATED);
            let what = format!("{layout:?} {down}");
            assert_eq!(
                tree(&done),
                names(&[
                    ("Notes", 0),
                    ("Top art", 0),
                    (DEPTH, 0),
                    (BASE, 0),
                    (TEXTURE, 0)
                ]),
                "{what}"
            );
            assert_eq!(
                (u32::from(done.width), u32::from(done.height)),
                (sheet.w, sheet.h)
            );
            assert_eq!(slice_rects(&done), rects, "{what}");
            let base = image(&done, 0, find(&done, BASE));
            let texture = image(&done, 0, find(&done, TEXTURE));
            for (index, face) in Face::ALL.into_iter().enumerate() {
                let (w, h) = LEGACY_SIZES[index];
                let rect = rects[&face];
                assert_eq!(
                    region(base, rect),
                    all(&pattern(w, h, 10 + index as u8)),
                    "{what} {face:?} base"
                );
                let has_texture = !matches!(layout, Legacy::Bare);
                let want = if has_texture {
                    all(&pattern(w, h, 100 + index as u8))
                } else {
                    vec![[0; 4]; usize::from(w) * usize::from(h)]
                };
                assert_eq!(region(texture, rect), want, "{what} {face:?} texture");
            }
            // Depth starts blank, and pixels outside the faces are blank too.
            let depth = image(&done, 0, find(&done, DEPTH));
            assert!(all(depth).iter().all(|p| *p == [0; 4]), "{what}");
            // Unrelated layers keep their pixels and places.
            assert_eq!(
                all(image(&done, 0, find(&done, "Notes"))),
                all(&solid(9, 7, [1, 2, 3, 255]))
            );
        }
    }

    // An existing Depth sheet stays where it is and is cleared; other frames keep their cels.
    let mut old = legacy(Legacy::Flat, "DOWN");
    old.append_frame(100).unwrap();
    let depth = add(&mut old, DEPTH, 0, None);
    let mut placed = Cel::image(solid(5, 3, [128, 128, 128, 255]));
    (placed.x, placed.y) = (2, 1);
    old.set_cel(0, depth, placed).unwrap();
    old.set_cel(1, depth, Cel::image(solid(2, 2, [9, 9, 9, 255])))
        .unwrap();
    old.move_layer_before(depth, Some(find(&old, "Notes")))
        .unwrap();
    let done = setup_and_undo(&old, Seed::Starter, MIGRATED);
    assert_eq!(
        tree(&done),
        names(&[
            (DEPTH, 0),
            ("Notes", 0),
            ("Top art", 0),
            (BASE, 0),
            (TEXTURE, 0)
        ])
    );
    assert!(all(image(&done, 0, depth)).iter().all(|p| *p == [0; 4]));
    let cel = done.cel(0, depth).unwrap();
    assert_eq!((cel.x, cel.y), (0, 0));
    assert_eq!(
        (
            image(&done, 0, depth).width(),
            image(&done, 0, depth).height()
        ),
        (done.width, done.height)
    );
    assert_eq!(
        all(image(&done, 1, depth)),
        all(&solid(2, 2, [9, 9, 9, 255]))
    );

    // Face sizes come from the image, then the face slice, then the canvas.
    let mut partial = sprite(6, 5);
    add(&mut partial, "Notes", 0, None);
    add(&mut partial, "Surface_TOP_Base", 0, Some(pattern(3, 2, 1)));
    add(
        &mut partial,
        "Surface_FRONT_Texture",
        0,
        Some(pattern(4, 3, 2)),
    );
    partial.add_slice(Slice::with_keys(
        "face_back",
        vec![SliceKey::new(0, SliceBounds::new(40, 40, 2, 3))],
    ));
    let done = setup_and_undo(&partial, Seed::Starter, MIGRATED);
    let found = FaceSizes::from_sprite(&done);
    assert_eq!(
        found,
        sizes([(3, 2), (6, 5), (4, 3), (2, 3), (6, 5), (6, 5)])
    );
    // Seeding only happens when no face had a Base image.
    let base = image(&done, 0, find(&done, BASE));
    let top = slice_rects(&done)[&Face::Top];
    assert_eq!(region(base, top), all(&pattern(3, 2, 1)));
    let front = slice_rects(&done)[&Face::Front];
    assert!(region(base, front).iter().all(|p| *p == [0; 4]));
    // The existing face_back slice keeps its name and gets the new rect.
    assert!(
        done.slices()
            .iter()
            .any(|slice| slice.name() == "face_back")
    );
}

#[test]
fn surface_setup_creates_slices_and_starter_patterns() {
    // An existing face slice keeps its name, colour and other keys; the rest are created.
    let mut lone = sprite(24, 24);
    add(&mut lone, "Layer 1", 0, Some(pattern(24, 24, 1)));
    let mut front = Slice::with_keys(
        "surface_front",
        vec![
            SliceKey::new(0, SliceBounds::new(1, 1, 8, 12)),
            SliceKey::new(2, SliceBounds::new(5, 5, 3, 3)),
        ],
    );
    front.set_color(Some([1, 2, 3, 4]));
    lone.add_slice(front);
    let done = setup_and_undo(&lone, Seed::Starter, SHARED);
    assert_eq!(done.slices().len(), 6);
    let rects = layout_rects(&FaceSizes::uniform(8, 12));
    assert_eq!(slice_rects(&done), rects);
    for slice in done.slices() {
        let face = Face::from_name(slice.name()).unwrap();
        if face == Face::Front {
            assert_eq!(slice.name(), "surface_front");
            assert_eq!(slice.color(), Some([1, 2, 3, 4]));
            assert_eq!(slice.keys().len(), 2);
            assert_eq!(
                slice.key_at(2).unwrap().bounds(),
                SliceBounds::new(5, 5, 3, 3)
            );
        } else {
            assert_eq!(slice.name(), face.slice_name());
            assert_eq!(slice.color(), Some(face.color()));
            assert_eq!(slice.keys().len(), 1);
        }
    }

    // The default starter pattern on 16 × 16 faces.
    let mut blank = sprite(16, 16);
    group(&mut blank, "Empty", 0);
    let done = setup_and_undo(&blank, Seed::Starter, MIGRATED);
    let base = image(&done, 0, find(&done, BASE));
    let rects = layout_rects(&FaceSizes::uniform(16, 16));
    for face in Face::ALL {
        let rect = rects[&face];
        let mut want = Vec::new();
        for v in 0..16 {
            for u in 0..16 {
                want.push(starter_pixel(face, u, v, 16, 16));
            }
        }
        assert_eq!(region(base, rect), want, "{face:?}");
        let at = |u: i32, v: i32| pixel(base, rect.x + u, rect.y + v);
        let [r, g, b, _] = face.color();
        assert_eq!(at(0, 0), [251, 191, 36, 255]);
        assert_eq!(at(15, 15), [251, 191, 36, 255]);
        assert_eq!(at(2, 13), [251, 191, 36, 255]);
        assert_eq!(at(5, 0), [30, 41, 59, 255]);
        assert_eq!(at(15, 8), [30, 41, 59, 255]);
        assert_eq!(at(8, 15), [30, 41, 59, 255]);
        assert_eq!(at(5, 1), [r / 2 + 30, g / 2 + 30, b / 2 + 30, 255]);
        assert_eq!(at(14, 6), [r / 2 + 30, g / 2 + 30, b / 2 + 30, 255]);
    }
    let check = |face: Face, points: &[((i32, i32), [u8; 3])]| {
        let rect = rects[&face];
        for &((u, v), [r, g, b]) in points {
            assert_eq!(
                pixel(base, rect.x + u, rect.y + v),
                [r, g, b, 255],
                "{face:?} ({u}, {v})"
            );
        }
    };
    check(
        Face::Front,
        &[
            ((5, 3), [0, 229, 255]),
            ((7, 7), [148, 163, 184]),
            ((9, 9), [148, 163, 184]),
            ((8, 10), [15, 23, 42]),
            ((3, 9), [15, 23, 42]),
            ((4, 12), [71, 85, 105]),
            ((2, 7), [71, 85, 105]),
            ((3, 3), [30, 41, 59]),
            ((2, 3), [51, 65, 85]),
        ],
    );
    check(
        Face::Back,
        &[
            ((5, 4), [15, 23, 42]),
            ((7, 7), [239, 68, 68]),
            ((9, 9), [239, 68, 68]),
            ((5, 5), [45, 55, 72]),
        ],
    );
    for face in [Face::Right, Face::Left] {
        check(
            face,
            &[
                ((5, 6), [28, 25, 23]),
                ((3, 3), [93, 64, 55]),
                ((4, 5), [93, 64, 55]),
                ((3, 4), [78, 52, 46]),
            ],
        );
    }
    check(
        Face::Top,
        &[
            ((4, 8), [15, 23, 42]),
            ((4, 9), [15, 23, 42]),
            ((6, 3), [253, 224, 71]),
            ((5, 3), [109, 76, 65]),
        ],
    );
    check(
        Face::Down,
        &[
            ((3, 3), [15, 23, 42]),
            ((12, 12), [15, 23, 42]),
            ((10, 10), [15, 23, 42]),
            ((6, 6), [51, 65, 85]),
        ],
    );
    // Texture is never seeded.
    let texture = image(&done, 0, find(&done, TEXTURE));
    assert!(all(texture).iter().all(|p| *p == [0; 4]));

    // Easy seeds: 1 pixel below 16, 2 from 16, 3 from 32, by the shorter side.
    for ((w, h), seed) in [
        ((15, 15), 1),
        ((15, 40), 1),
        ((16, 16), 2),
        ((40, 16), 2),
        ((31, 31), 2),
        ((32, 32), 3),
        ((33, 40), 3),
    ] {
        assert_eq!(easy_seed_size(w, h), seed, "{w}×{h}");
        let mut blank = sprite(w as u16, h as u16);
        group(&mut blank, "Empty", 0);
        let done = setup_and_undo(&blank, Seed::Easy, MIGRATED);
        let base = image(&done, 0, find(&done, BASE));
        let rects = layout_rects(&FaceSizes::uniform(w, h));
        for face in Face::ALL {
            let rect = rects[&face];
            let (x, y) = ((w - seed) / 2, (h - seed) / 2);
            for v in 0..h {
                for u in 0..w {
                    let inside = (x..x + seed).contains(&u) && (y..y + seed).contains(&v);
                    let want = if inside { face.color() } else { [0; 4] };
                    assert_eq!(
                        pixel(base, rect.x + u as i32, rect.y + v as i32),
                        want,
                        "{w}×{h} {face:?} ({u}, {v})"
                    );
                }
            }
        }
    }

    // No seed leaves Base blank.
    let mut blank = sprite(5, 4);
    group(&mut blank, "Empty", 0);
    let done = setup_and_undo(&blank, Seed::None, MIGRATED);
    assert!(
        all(image(&done, 0, find(&done, BASE)))
            .iter()
            .all(|p| *p == [0; 4])
    );

    // Easy Start on a lone 24 × 24 layer: the model becomes 8 × 12 × 8 and each face gets one
    // pixel of the foreground colour, made opaque, at the block's place in that face.
    let mut lone = sprite(24, 24);
    add(&mut lone, "Layer 1", 0, Some(pattern(24, 24, 1)));
    let mut document = Document::new(Project::new(lone.clone()));
    document.setup_six_surfaces(Seed::Starter).unwrap();
    let ready = document.sprite().clone();
    assert!(document.easy_start(0, [10, 20, 30, 99]).unwrap().is_some());
    assert_eq!(document.session().undo_label(), Some(EASY_START_LABEL));
    let done = document.sprite().clone();
    assert_eq!((done.width, done.height), (24, 24));
    let started = sizes([(8, 8), (8, 8), (8, 12), (8, 12), (8, 12), (8, 12)]);
    assert_eq!(FaceSizes::from_sprite(&done), started);
    let rects = layout_rects(&started);
    let base = image(&done, 0, find(&done, BASE));
    for (face, (u, v)) in [
        (Face::Top, (3, 3)),
        (Face::Down, (3, 4)),
        (Face::Front, (3, 5)),
        (Face::Back, (4, 5)),
        (Face::Right, (4, 5)),
        (Face::Left, (3, 5)),
    ] {
        let rect = rects[&face];
        let mut want = vec![[0; 4]; usize::from(rect.w) * usize::from(rect.h)];
        want[v * usize::from(rect.w) + u] = [10, 20, 30, 255];
        assert_eq!(region(base, rect), want, "{face:?}");
    }
    assert!(document.undo().is_some());
    assert!(*document.sprite() == ready);

    let plan = BlockPlan::new([1; 3], [8, 12, 8]);
    assert_eq!(plan.origin, [3, 5, 3]);
    assert_eq!(BlockPlan::new([0, 300, 4], [9, 1, 7]).cell, [9, 256, 7]);
    assert_eq!(BlockPlan::new([0, 300, 4], [9, 1, 7]).block, [1, 256, 4]);
    assert_eq!(BlockPlan::new([0, 300, 4], [9, 1, 7]).origin, [4, 0, 1]);
}

#[test]
fn easy_start_keeps_pixels_outside_the_faces_and_flattens_depth() {
    // Faces of unequal size leave padding in their cells; Easy Start only touches the faces.
    let mut old = legacy(Legacy::Flat, "DOWN");
    let depth = add(&mut old, DEPTH, 0, None);
    let mut document = Document::new(Project::new(old));
    document.setup_six_surfaces(Seed::Starter).unwrap();
    // The first start resizes the faces to the model; the second keeps that layout.
    document.easy_start(0, [9, 9, 9, 255]).unwrap();
    let base = find(document.sprite(), BASE);
    let texture = find(document.sprite(), TEXTURE);
    // Paint the whole Base and Texture so the padding has pixels.
    let (w, h) = (document.sprite().width, document.sprite().height);
    for layer in [base, texture] {
        let mut sprite = document.sprite().clone();
        sprite
            .set_cel(0, layer, Cel::image(solid(w, h, [7, 7, 7, 255])))
            .unwrap();
        document.session_mut().replace_sprite(sprite).unwrap();
    }
    let sizes_before = FaceSizes::from_sprite(document.sprite());
    let model = sizes_before.model_size();
    document.easy_start(0, [200, 0, 0, 255]).unwrap();
    let done = document.sprite().clone();
    let plan = BlockPlan::new([1; 3], [model.x, model.y, model.z]);
    let rects = layout_rects(&plan.face_sizes());
    let inside = |x: i32, y: i32| {
        rects
            .values()
            .any(|r| x >= r.x && y >= r.y && x < r.x + i32::from(r.w) && y < r.y + i32::from(r.h))
    };
    for (layer, face_fill) in [
        (base, None),
        (texture, Some([0; 4])),
        (depth, Some([128, 128, 128, 255])),
    ] {
        let image = image(&done, 0, layer);
        for y in 0..i32::from(done.height) {
            for x in 0..i32::from(done.width) {
                let got = pixel(image, x, y);
                if !inside(x, y) {
                    let outside = if layer == depth {
                        [0; 4]
                    } else {
                        [7, 7, 7, 255]
                    };
                    assert_eq!(got, outside, "{layer:?} ({x}, {y})");
                } else if let Some(fill) = face_fill {
                    assert_eq!(got, fill, "{layer:?} ({x}, {y})");
                }
            }
        }
    }
    let opaque = all(image(&done, 0, base))
        .into_iter()
        .filter(|p| *p == [200, 0, 0, 255])
        .count();
    assert_eq!(opaque, 6);

    // Without sheets, Easy Start sets them up unseeded first, in the same step.
    let mut plain = sprite(6, 4);
    add(&mut plain, "A", 0, None);
    add(&mut plain, "B", 0, None);
    let mut document = Document::new(Project::new(plain.clone()));
    document.easy_start(0, [1, 2, 3, 255]).unwrap();
    assert_eq!(document.session().undo_label(), Some(EASY_START_LABEL));
    let base = image(document.sprite(), 0, find(document.sprite(), BASE));
    assert_eq!(
        all(base).iter().filter(|p| **p == [1, 2, 3, 255]).count(),
        6
    );
    assert!(document.undo().is_some());
    assert!(*document.sprite() == plain);

    // Texture alone cannot start: there is no Base to draw in.
    let mut texture_only = sprite(6, 4);
    add(&mut texture_only, TEXTURE, 0, None);
    let mut document = Document::new(Project::new(texture_only.clone()));
    assert_eq!(
        document
            .easy_start(0, [1, 2, 3, 255])
            .unwrap_err()
            .to_string(),
        "no Surface_Base layer"
    );
    assert!(*document.sprite() == texture_only);
    assert_eq!(
        document
            .easy_start(1, [1, 2, 3, 255])
            .unwrap_err()
            .to_string(),
        "missing frame"
    );
}

#[test]
fn surface_setup_variants_preserve_contents() {
    // Smart Object setup: the Texture sheet becomes a Smart Object saved at the given path.
    let old = legacy(Legacy::Flat, "DOWN");
    let disk = Disk::default();
    let mut cache = SourceCache::new();
    let mut document = Document::new(Project::new(old.clone()));
    let edit = document
        .setup_surface_smart_objects(&texture_path(), sources(&mut cache, &disk))
        .unwrap();
    assert!(edit.is_some());
    assert_eq!(document.session().undo_label(), Some(SMART_OBJECTS_LABEL));
    let smart = document.sprite().clone();
    assert_eq!(
        tree(&smart),
        names(&[
            ("Notes", 0),
            ("Top art", 0),
            (DEPTH, 0),
            (BASE, 0),
            (TEXTURE, 0)
        ])
    );
    let texture = find(&smart, TEXTURE);
    assert!(smart.layer(texture).unwrap().is_smart_object());
    assert!(disk.info(&texture_path()).is_some());
    // The Base sheet holds the faces, and the Smart Object shows the Texture sheet.
    let plain = {
        let mut document = Document::new(Project::new(old.clone()));
        document.setup_six_surfaces(Seed::Starter).unwrap();
        document.sprite().clone()
    };
    assert_eq!(
        all(image(&smart, 0, find(&smart, BASE))),
        all(image(&plain, 0, find(&plain, BASE)))
    );
    assert_eq!(
        all(image(&smart, 0, texture)),
        all(image(&plain, 0, find(&plain, TEXTURE)))
    );
    // One step undoes the setup and the conversion together.
    assert!(document.undo().is_some());
    assert!(*document.sprite() == old);
    assert!(document.redo().is_some());
    assert!(*document.sprite() == smart);

    // Convert to Groups unpacks it again as one step.
    document
        .convert_surface_smart_objects_to_groups(sources(&mut cache, &disk))
        .unwrap()
        .unwrap();
    assert_eq!(
        document.session().undo_label(),
        Some(CONVERT_TO_GROUPS_LABEL)
    );
    let grouped = document.sprite().clone();
    assert_eq!(
        tree(&grouped),
        names(&[
            ("Notes", 0),
            ("Top art", 0),
            (DEPTH, 0),
            (BASE, 0),
            (TEXTURE, 0),
            (TEXTURE, 1)
        ])
    );
    assert!(
        grouped
            .layers()
            .iter()
            .all(|layer| !layer.is_smart_object())
    );
    // The group's Texture child is the sheet, and setup still finds it.
    let shared = shared_layers(&grouped);
    let child = shared.texture.unwrap();
    assert!(!grouped.layer(child).unwrap().is_group());
    assert_eq!(
        all(image(&grouped, 0, child)),
        all(image(&plain, 0, find(&plain, TEXTURE)))
    );
    assert!(document.undo().is_some());
    assert!(*document.sprite() == smart);
    // Nothing to convert records nothing.
    let mut none = Document::new(Project::new(plain.clone()));
    assert!(
        none.convert_surface_smart_objects_to_groups(sources(&mut cache, &disk))
            .unwrap()
            .is_none()
    );
    assert_eq!(none.session().undo_label(), None);

    // Direct setup (Setup Groups) gives the plain three sheets with the same contents.
    assert_eq!(
        tree(&plain),
        names(&[
            ("Notes", 0),
            ("Top art", 0),
            (DEPTH, 0),
            (BASE, 0),
            (TEXTURE, 0)
        ])
    );
    assert!(plain.layers().iter().all(|layer| !layer.is_smart_object()));

    // A lone layer has no Texture, so only the setup runs and no file is written.
    let disk = Disk::default();
    let mut lone = sprite(6, 4);
    add(&mut lone, "Layer 1", 0, Some(pattern(6, 4, 1)));
    let mut document = Document::new(Project::new(lone.clone()));
    document
        .setup_surface_smart_objects(&texture_path(), sources(&mut cache, &disk))
        .unwrap();
    assert_eq!(tree(document.sprite()), names(&[(BASE, 0)]));
    assert!(disk.files.borrow().is_empty());
    assert!(document.undo().is_some());
    assert!(*document.sprite() == lone);

    // A failed conversion takes the setup back too and records nothing.
    let disk = Disk::default();
    disk.full.set(true);
    let mut document = Document::new(Project::new(old.clone()));
    assert!(
        document
            .setup_surface_smart_objects(&texture_path(), sources(&mut cache, &disk))
            .is_err()
    );
    assert!(*document.sprite() == old);
    assert_eq!(document.session().undo_label(), None);
}

#[test]
fn surface_setup_migration_edge_cases() {
    let mut old = sprite(6, 5);
    // Wider than a face may be: cropped to 1024 columns.
    add(&mut old, "Surface_TOP_Base", 0, Some(pattern(1030, 2, 1)));
    // Not a sheet, but its legacy name removes it.
    add(&mut old, "Surface_TOP_Group", 0, Some(pattern(6, 5, 2)));
    // Only direct children of a legacy group count.
    group(&mut old, "Surface_FRONT", 0);
    group(&mut old, "Old", 1);
    add(&mut old, "Deep", 2, Some(pattern(4, 3, 3)));
    add(&mut old, "Texture", 1, Some(pattern(4, 3, 4)));
    // A Smart Object child is the Texture, whatever its name.
    group(&mut old, "Surface_BACK", 0);
    let linked = old
        .add_layer(
            Layer::smart_object("Linked", SmartObject::new("back.ase")),
            1,
        )
        .unwrap();
    old.set_cel(0, linked, Cel::image(pattern(3, 3, 5)))
        .unwrap();
    add(&mut old, "Paint", 1, Some(pattern(3, 3, 6)));

    let done = setup_and_undo(&old, Seed::Starter, MIGRATED);
    assert_eq!(tree(&done), names(&[(DEPTH, 0), (BASE, 0), (TEXTURE, 0)]));
    assert_eq!(
        FaceSizes::from_sprite(&done),
        sizes([(1024, 2), (6, 5), (4, 3), (3, 3), (6, 5), (6, 5)])
    );
    let rects = slice_rects(&done);
    let base = image(&done, 0, find(&done, BASE));
    let texture = image(&done, 0, find(&done, TEXTURE));
    let wide = pattern(1030, 2, 1)
        .crop(
            Rect {
                x: 0,
                y: 0,
                w: 1024,
                h: 2,
            },
            0,
        )
        .unwrap();
    assert_eq!(region(base, rects[&Face::Top]), all(&wide));
    assert!(
        region(base, rects[&Face::Front])
            .iter()
            .all(|p| *p == [0; 4])
    );
    assert_eq!(region(texture, rects[&Face::Front]), all(&pattern(4, 3, 4)));
    assert_eq!(region(base, rects[&Face::Back]), all(&pattern(3, 3, 6)));
    assert_eq!(region(texture, rects[&Face::Back]), all(&pattern(3, 3, 5)));
}

#[test]
fn easy_start_keeps_other_frames_centred_on_the_model() {
    // Sheets 21 × 24 with Top and Down 8 × 8, Front and Back 8 × 12, Right and Left 5 × 12.
    let mut old = sprite(21, 24);
    old.append_frame(100).unwrap();
    let mut frame_one = Vec::new();
    for (index, name) in [DEPTH, BASE, TEXTURE].into_iter().enumerate() {
        let layer = add(&mut old, name, 0, None);
        let offset = if name == DEPTH { 1 } else { 0 };
        let mut cel = Cel::image(pattern(21 - offset, 24, 1 + index as u8));
        cel.x = offset as i16;
        old.set_cel(1, layer, cel).unwrap();
        frame_one.push((layer, offset));
    }
    for (name, rect) in [
        ("TOP", (0, 0, 8, 8)),
        ("DOWN", (0, 12, 8, 8)),
        ("FRONT", (8, 0, 8, 12)),
        ("BACK", (8, 12, 8, 12)),
        ("RIGHT", (16, 0, 5, 12)),
        ("LEFT", (16, 12, 5, 12)),
    ] {
        old.add_slice(Slice::with_keys(
            name,
            vec![SliceKey::new(
                0,
                SliceBounds::new(rect.0, rect.1, rect.2, rect.3),
            )],
        ));
    }
    let mut document = Document::new(Project::new(old.clone()));
    document.easy_start(0, [5, 5, 5, 255]).unwrap();
    let done = document.sprite().clone();
    // The model is 8 × 12 × 5, so Top and Down become 8 × 5 and the rest keep their size.
    let started = sizes([(8, 5), (8, 5), (8, 12), (8, 12), (5, 12), (5, 12)]);
    assert_eq!(FaceSizes::from_sprite(&done), started);
    assert_eq!((done.width, done.height), (21, 24));
    let rects = layout_rects(&started);
    for (layer, offset) in frame_one {
        let source = image(&old, 1, layer);
        let canvas = |x: i32, y: i32| {
            let x = x - offset as i32;
            if x < 0 || x >= i32::from(source.width()) {
                [0; 4]
            } else {
                pixel(source, x, y)
            }
        };
        let rebuilt = image(&done, 1, layer);
        assert_eq!((done.cel(1, layer).unwrap().x, rebuilt.width()), (0, 21));
        for y in 0..24 {
            for x in 0..21 {
                let face = rects.iter().find(|(_, r)| {
                    x >= r.x && y >= r.y && x < r.x + i32::from(r.w) && y < r.y + i32::from(r.h)
                });
                // Top drops 3 rows of Z: 2 from the back edge (v = 0) and 1 from the front.
                // Down maps Z the other way, so it drops 1 row from v = 0 and 2 from the end.
                let want = match face.map(|(face, _)| *face) {
                    None => [0; 4],
                    Some(Face::Top) => canvas(x, y + 2),
                    Some(Face::Down) => canvas(x, y + 1),
                    Some(_) => canvas(x, y),
                };
                assert_eq!(pixel(rebuilt, x, y), want, "{layer:?} ({x}, {y})");
            }
        }
    }
}
