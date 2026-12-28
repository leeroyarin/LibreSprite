// SPDX-License-Identifier: GPL-2.0-only

use std::cell::{Cell as Counter, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use pixelee_codecs::Project;
use pixelee_core::user_data::PropertyValue;
use pixelee_core::{Cel, CelData, Depth, Image, Layer, LayerId, Rgba, Slice, SliceBounds};
use pixelee_core::{SliceKey, Sprite};
use pixelee_editor::easymetric::{
    BASE, BlockPlan, BlockSpec, DELETE_ROOT_ERROR, DEPTH, DepthStroke, DepthTool, FLIP_H_LABEL,
    FLIP_V_LABEL, FaceGrid, ISO_DEPTH, ISO_DIFFUSE, NewObject, OBJECT_PROPERTY, ObjectEdit, Place,
    PreviewFloat, ROOT_KEY, ResizeMode, SHADES_ERROR, SOURCES_ERROR, Seed, StudioRequest,
    SurfaceEnv, SurfaceExport, SurfaceReply, TEXTURE, band_y, box_face_sizes, ghost_hints,
    model_box, needs_unify, object_groups, object_layers, object_meta, object_rects, painted_box,
    place_block, preview_stats, resolve_objects, surface_obj_bundle, surface_state,
};
use pixelee_editor::smart_object::{FileInfo, SourceCache, SourceFiles, Sources};
use pixelee_editor::{Button, Document};
use pixelee_model3d::Face;

const RED: Rgba = [200, 60, 40, 255];
const BLUE: Rgba = [40, 90, 200, 255];
/// The default colour of a new block.
const GREY: Rgba = [34, 32, 52, 255];

type Outcome = pixelee_codecs::Result<Option<SurfaceReply>>;

fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn act_with(document: &mut Document, pairs: &[(&str, &str)], env: SurfaceEnv<'_>) -> Outcome {
    document.run_surface_action(&params(pairs), env)
}

fn act(document: &mut Document, pairs: &[(&str, &str)]) -> Outcome {
    act_with(document, pairs, SurfaceEnv::default())
}

fn ui() -> SurfaceEnv<'static> {
    SurfaceEnv {
        ui_available: true,
        ..SurfaceEnv::default()
    }
}

fn reply(outcome: Outcome) -> SurfaceReply {
    outcome.expect("action failed").expect("no action")
}

fn error(outcome: Outcome) -> String {
    match outcome {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

fn open_doc(sprite: &Sprite) -> Document {
    Document::new(Project::new(sprite.clone()))
}

fn blank(width: u16, height: u16, frames: usize) -> Sprite {
    let mut sprite = Sprite::empty(width, height, Depth::Rgba).unwrap();
    for _ in 0..frames {
        sprite.append_frame(100).unwrap();
    }
    sprite
}

/// A set-up root model of `model` size with blank Depth, Base and Texture sheets.
fn root(model: [u32; 3], frames: usize) -> Sprite {
    let layout = box_face_sizes(model).layout();
    let sheet = layout.sheet_size();
    let (w, h) = (sheet.w as u16, sheet.h as u16);
    let mut sprite = blank(w, h, frames);
    for name in [DEPTH, BASE, TEXTURE] {
        let id = sprite.add_layer(Layer::image(name), 0).unwrap();
        for frame in 0..frames as u16 {
            let image = Image::blank(w, h, Depth::Rgba, 0).unwrap();
            sprite.set_cel(frame, id, Cel::image(image)).unwrap();
        }
    }
    for face in Face::ALL {
        let rect = layout.face_rect(face);
        let bounds = SliceBounds::new(rect.x, rect.y, u32::from(rect.w), u32::from(rect.h));
        sprite.add_slice(Slice::with_keys(
            face.slice_name(),
            vec![SliceKey::new(0, bounds)],
        ));
    }
    sprite
}

fn with_objects(sprite: &Sprite, names: &[&str]) -> Sprite {
    let mut document = open_doc(sprite);
    for name in names {
        let spec = NewObject {
            name: (*name).to_owned(),
            block: None,
        };
        document.new_surface_object(&spec).unwrap();
    }
    document.sprite().clone()
}

fn group_id(sprite: &Sprite, key: &str) -> LayerId {
    object_groups(sprite)
        .into_iter()
        .find(|(_, meta)| meta.key == key)
        .unwrap()
        .0
}

/// Gives the object `key` the faces of `size` and the offset `offset`, like a file from before
/// the shared model size.
fn make_legacy(sprite: &mut Sprite, key: &str, size: [u32; 3], offset: [i32; 3]) {
    let band = band_y(sprite, key);
    let layout = box_face_sizes(size).layout();
    for face in Face::ALL {
        let name = format!("{key}:{}", face.slice_name());
        let index = sprite
            .slices()
            .iter()
            .position(|slice| slice.name() == name)
            .unwrap();
        let rect = layout.face_rect(face);
        let bounds = SliceBounds::new(rect.x, rect.y + band, u32::from(rect.w), u32::from(rect.h));
        sprite
            .edit_slice(index, |slice| slice.set_key(SliceKey::new(0, bounds)))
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

fn sheet(sprite: &Sprite, key: &str, name: &str) -> LayerId {
    let layers = object_layers(sprite, key);
    match name {
        BASE => layers.base,
        TEXTURE => layers.texture,
        _ => layers.depth,
    }
    .unwrap()
}

/// Sets one pixel of an object's sheet face, at face coordinates.
fn paint(
    sprite: &mut Sprite,
    key: &str,
    name: &str,
    frame: u16,
    face: Face,
    at: (i32, i32),
    rgba: Rgba,
) {
    let id = sheet(sprite, key, name);
    let rect = object_rects(sprite, key)[face.index()];
    let cel = sprite.cel(frame, id).unwrap().clone();
    let CelData::Pixels(mut image) = cel.data.clone() else {
        panic!("not a pixel cel");
    };
    let x = rect.x + at.0 - i32::from(cel.x);
    let y = rect.y + at.1 - i32::from(cel.y);
    assert!(
        image.set_pixel(x as u16, y as u16, &rgba),
        "outside the cel"
    );
    sprite
        .set_cel(
            frame,
            id,
            Cel {
                data: CelData::Pixels(image),
                ..cel
            },
        )
        .unwrap();
}

/// One pixel of an object's sheet face; clear outside the cel.
fn read(sprite: &Sprite, key: &str, name: &str, frame: u16, face: Face, at: (i32, i32)) -> Rgba {
    let rect = object_rects(sprite, key)[face.index()];
    let Some(cel) = sprite.cel(frame, sheet(sprite, key, name)) else {
        return [0; 4];
    };
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    let x = rect.x + at.0 - i32::from(cel.x);
    let y = rect.y + at.1 - i32::from(cel.y);
    match (u16::try_from(x), u16::try_from(y)) {
        (Ok(x), Ok(y)) => image.pixel(x, y).map_or([0; 4], |p| p.try_into().unwrap()),
        _ => [0; 4],
    }
}

fn rank(sprite: &Sprite, key: &str) -> i32 {
    resolve_objects(sprite)
        .into_iter()
        .find(|info| info.key == key)
        .unwrap()
        .meta
        .rank
}

/// Runs `pairs` on one copy of `sprite` and `direct` on another, and compares the results.
fn same_as(sprite: &Sprite, pairs: &[(&str, &str)], direct: impl FnOnce(&mut Document)) {
    let mut acted = open_doc(sprite);
    reply(act(&mut acted, pairs));
    let mut expected = open_doc(sprite);
    direct(&mut expected);
    assert!(
        acted.sprite() == expected.sprite(),
        "{pairs:?} differs from the direct call"
    );
}

#[test]
fn headless_surface_actions_resolve_object_and_unify() {
    let base = with_objects(&root([4, 4, 4], 1), &["Tree", "Rock"]);
    let tree_group = base
        .layer(group_id(&base, "Tree"))
        .unwrap()
        .name()
        .to_owned();
    // Each way of naming an object targets it; the root has its own names.
    for (target, key) in [
        ("Tree", "Tree"),
        (tree_group.as_str(), "Tree"),
        ("Rock", "Rock"),
        ("Object 1", ROOT_KEY),
        ("root", ROOT_KEY),
        ("", ROOT_KEY),
    ] {
        let mut document = open_doc(&base);
        reply(act(
            &mut document,
            &[("action", "setObject"), ("object", target), ("rank", "3")],
        ));
        assert_eq!(rank(document.sprite(), key), 3, "{target}");
    }
    let mut document = open_doc(&base);
    reply(act(
        &mut document,
        &[("action", "setObject"), ("rank", "5")],
    ));
    assert_eq!(
        rank(document.sprite(), ROOT_KEY),
        5,
        "no object is the root"
    );
    assert_eq!(rank(document.sprite(), "Tree"), rank(&base, "Tree"));

    // A legacy file: Rock has its own size and offset.
    let mut legacy = base.clone();
    make_legacy(&mut legacy, "Rock", [2, 2, 2], [3, 0, 0]);
    assert!(needs_unify(&legacy));
    // An unknown name changes nothing, not even the migration.
    let mut document = open_doc(&legacy);
    assert_eq!(
        error(act(
            &mut document,
            &[("action", "modelSize"), ("object", "Nope")]
        )),
        "no object named Nope"
    );
    assert!(document.sprite() == &legacy);
    // Reading actions see the file as it is.
    for action in ["state", "previewStats", "setObject", "focusObject"] {
        let mut document = open_doc(&legacy);
        reply(act(&mut document, &[("action", action)]));
        assert!(needs_unify(document.sprite()), "{action} unified");
    }
    // The six size-changing actions migrate.
    for pairs in [
        &[("action", "newObject")][..],
        &[("action", "modelSize")],
        &[("action", "unifyObjects")],
        &[("action", "linkDims"), ("width", "4"), ("height", "4")],
        &[
            ("action", "blockLayout"),
            ("width", "2"),
            ("height", "2"),
            ("depth", "2"),
        ],
        &[("action", "deleteObject"), ("object", "Tree")],
    ] {
        let mut document = open_doc(&legacy);
        reply(act(&mut document, pairs));
        assert!(!needs_unify(document.sprite()), "{pairs:?} did not unify");
    }
    // newObject and modelSize read the unified model: missing sides keep it, and the block is
    // placed in it.
    let mut document = open_doc(&legacy);
    reply(act(&mut document, &[("action", "modelSize")]));
    assert_eq!(model_box(document.sprite()), [5, 4, 4]);
    same_as(
        &legacy,
        &[("action", "newObject"), ("block", "true")],
        |d| {
            d.unify_surface_objects().unwrap();
            let placed = place_block(d.sprite(), ROOT_KEY, 0, [8; 3], Place::Center);
            let spec = NewObject {
                block: Some(BlockSpec {
                    size: placed.block,
                    origin: placed.origin,
                    frame: 0,
                    color: GREY,
                }),
                ..NewObject::default()
            };
            d.new_surface_object(&spec).unwrap();
        },
    );
    // unifyObjects reports what it did, and writes it to `out`.
    let mut document = open_doc(&legacy);
    let out = PathBuf::from("unified.json");
    let first = reply(act(
        &mut document,
        &[("action", "unifyObjects"), ("out", "unified.json")],
    ));
    let text = r#"{"changed":true,"modelSize":[5,4,4]}"#;
    assert_eq!(first.json.as_deref(), Some(text));
    assert_eq!(first.files, vec![(out, text.as_bytes().to_vec())]);
    assert!(!first.print);
    assert_eq!(model_box(document.sprite()), [5, 4, 4]);
    let again = reply(act(&mut document, &[("action", "unifyObjects")]));
    assert_eq!(
        again.json.as_deref(),
        Some(r#"{"changed":false,"modelSize":[0,0,0]}"#)
    );
    assert!(again.files.is_empty());
    // No action does nothing; an unknown one is refused.
    let mut document = open_doc(&base);
    assert!(act(&mut document, &[("object", "Tree")]).unwrap().is_none());
    assert_eq!(
        error(act(&mut document, &[("action", "explode")])),
        "unknown EasymetricStudio action: explode"
    );
    assert_eq!(
        error(act(
            &mut document,
            &[("action", "modelSize"), ("width", "wide")]
        )),
        "width must be a number"
    );
    assert!(document.sprite() == &base);
}

#[test]
fn headless_surface_object_actions_use_legacy_options() {
    let mut model = root([4, 4, 4], 2);
    paint(&mut model, ROOT_KEY, BASE, 0, Face::Front, (0, 0), RED);
    // modelSize: missing sides keep the model, Keep is the default, and sides clamp to 1..256.
    same_as(&model, &[("action", "modelSize"), ("width", "8")], |d| {
        d.resize_surface_model([8, 4, 4], ResizeMode::Keep).unwrap();
    });
    same_as(
        &model,
        &[("action", "modelSize"), ("width", "8"), ("mode", "stretch")],
        |d| {
            d.resize_surface_model([8, 4, 4], ResizeMode::Stretch)
                .unwrap();
        },
    );
    same_as(
        &model,
        &[
            ("action", "modelSize"),
            ("depth", "0"),
            ("height", "2.9"),
            ("mode", "Stretch"),
        ],
        |d| {
            d.resize_surface_model([4, 2, 1], ResizeMode::Keep).unwrap();
        },
    );

    // newObject: name Object, no block, and the optional block's legacy defaults.
    same_as(&model, &[("action", "newObject")], |d| {
        d.new_surface_object(&NewObject::default()).unwrap();
    });
    let block = |sprite: &Sprite, size: [u32; 3], place: Place, frame: u16, color: Rgba| {
        let placed = place_block(sprite, ROOT_KEY, frame, size, place);
        BlockSpec {
            size: placed.block,
            origin: placed.origin,
            frame,
            color,
        }
    };
    let grey = GREY;
    same_as(
        &model,
        &[
            ("action", "newObject"),
            ("name", "Box"),
            ("block", "true"),
            ("ox", "3"),
            ("oz", "1"),
        ],
        |d| {
            let spec = NewObject {
                name: "Box".to_owned(),
                block: Some(block(d.sprite(), [8; 3], Place::Center, 0, grey)),
            };
            d.new_surface_object(&spec).unwrap();
        },
    );
    // The block sizes and their aliases; bw wins over width.
    let sized = |d: &mut Document| {
        let spec = NewObject {
            block: Some(block(d.sprite(), [1, 3, 2], Place::Center, 0, grey)),
            ..NewObject::default()
        };
        d.new_surface_object(&spec).unwrap();
    };
    same_as(
        &model,
        &[
            ("action", "newObject"),
            ("block", "true"),
            ("width", "1"),
            ("height", "3"),
            ("depth", "2"),
        ],
        sized,
    );
    same_as(
        &model,
        &[
            ("action", "newObject"),
            ("block", "true"),
            ("bw", "1"),
            ("width", "4"),
            ("bh", "3"),
            ("bd", "2"),
        ],
        sized,
    );
    // Every placement is next to what the target has painted.
    let mut painted = root([8, 8, 8], 1);
    let mut document = open_doc(&painted);
    document
        .surface_block_layout(ROOT_KEY, 0, &BlockPlan::new([2; 3], [8; 3]), RED)
        .unwrap();
    painted = document.sprite().clone();
    for (name, place) in [
        ("above", Place::Above),
        ("below", Place::Below),
        ("right", Place::Right),
        ("left", Place::Left),
        ("front", Place::Front),
        ("back", Place::Back),
        ("center", Place::Center),
    ] {
        same_as(
            &painted,
            &[
                ("action", "newObject"),
                ("block", "true"),
                ("bw", "1"),
                ("bh", "1"),
                ("bd", "1"),
                ("place", name),
                ("r", "1"),
                ("g", "2"),
                ("b", "300"),
            ],
            |d| {
                let spec = NewObject {
                    block: Some(block(d.sprite(), [1; 3], place, 0, [1, 2, 255, 255])),
                    ..NewObject::default()
                };
                d.new_surface_object(&spec).unwrap();
            },
        );
    }
    // The block goes on frame 0 unless `frame` says otherwise, counted from 0.
    for (frame, painted_on) in [(None, 0), (Some("1"), 1)] {
        let mut document = open_doc(&model);
        let mut pairs = vec![("action", "newObject"), ("block", "true"), ("name", "F")];
        if let Some(frame) = frame {
            pairs.push(("frame", frame));
        }
        reply(act(&mut document, &pairs));
        let sprite = document.sprite();
        assert!(painted_box(sprite, "F", painted_on).is_some());
        assert!(painted_box(sprite, "F", 1 - painted_on).is_none());
    }

    // setObject: rank, visibility and name; a missing or empty value keeps it.
    let objects = with_objects(&model, &["Tree"]);
    let set = |pairs: &[(&str, &str)]| {
        let mut document = open_doc(&objects);
        let mut all = vec![("action", "setObject"), ("object", "Tree")];
        all.extend_from_slice(pairs);
        reply(act(&mut document, &all));
        document.sprite().clone()
    };
    let direct = |edit: ObjectEdit| {
        let mut document = open_doc(&objects);
        document.set_surface_object("Tree", &edit).unwrap();
        document.sprite().clone()
    };
    for (pairs, edit) in [
        (
            &[("rank", "4")][..],
            ObjectEdit {
                rank: Some(4),
                ..ObjectEdit::default()
            },
        ),
        (
            &[("rank", "-1")],
            ObjectEdit {
                rank: Some(-1),
                ..ObjectEdit::default()
            },
        ),
        (&[("rank", "-2")], ObjectEdit::default()),
        (
            &[("visible", "false")],
            ObjectEdit {
                visible: Some(false),
                ..ObjectEdit::default()
            },
        ),
        (
            &[("visible", "no")],
            ObjectEdit {
                visible: Some(true),
                ..ObjectEdit::default()
            },
        ),
        (
            &[("name", "Bush")],
            ObjectEdit {
                name: Some("Bush".to_owned()),
                ..ObjectEdit::default()
            },
        ),
        (&[("name", "")], ObjectEdit::default()),
    ] {
        assert!(set(pairs) == direct(edit), "{pairs:?}");
    }

    // The root cannot be deleted, and refusing it does not migrate a legacy file; another object
    // can be deleted.
    let mut legacy = objects.clone();
    make_legacy(&mut legacy, "Tree", [2, 2, 2], [3, 0, 0]);
    let mut document = open_doc(&legacy);
    assert_eq!(
        error(act(&mut document, &[("action", "deleteObject")])),
        DELETE_ROOT_ERROR
    );
    assert!(document.sprite() == &legacy);
    let mut document = open_doc(&objects);
    assert_eq!(
        error(act(&mut document, &[("action", "deleteObject")])),
        DELETE_ROOT_ERROR
    );
    assert!(document.sprite() == &objects);
    reply(act(
        &mut document,
        &[("action", "deleteObject"), ("object", "Tree")],
    ));
    assert!(object_groups(document.sprite()).is_empty());

    // Focus goes to an open studio only.
    let mut document = open_doc(&objects);
    let focus = [("action", "focusObject"), ("object", "Tree")];
    assert_eq!(reply(act(&mut document, &focus)).request, None);
    assert_eq!(
        reply(act_with(&mut document, &focus, ui())).request,
        Some(StudioRequest::Focus("Tree".to_owned()))
    );
    assert!(document.sprite() == &objects);
    let created = reply(act_with(
        &mut document,
        &[("action", "newObject"), ("name", "Leaf")],
        ui(),
    ));
    assert_eq!(
        created.request,
        Some(StudioRequest::Focus("Leaf".to_owned()))
    );
}

#[test]
fn headless_surface_parameters_keep_their_documented_defaults() {
    let mut model = root([4, 5, 6], 2);
    paint(&mut model, ROOT_KEY, BASE, 0, Face::Front, (0, 0), RED);
    // Numbers may carry spaces; infinities and NaN are not numbers; missing sides keep the model.
    let wider = |mode: ResizeMode| {
        move |d: &mut Document| {
            d.resize_surface_model([8, 5, 6], mode).unwrap();
        }
    };
    same_as(
        &model,
        &[("action", "modelSize"), ("width", " 8 ")],
        wider(ResizeMode::Keep),
    );
    same_as(
        &model,
        &[("action", "modelSize"), ("width", "8"), ("mode", "keep")],
        wider(ResizeMode::Keep),
    );
    let mut document = open_doc(&model);
    for number in ["inf", "-infinity", "NaN"] {
        assert_eq!(
            error(act(
                &mut document,
                &[("action", "modelSize"), ("width", number)]
            )),
            "width must be a number"
        );
    }
    // An empty `out` prints instead.
    let state = reply(act(&mut document, &[("action", "state"), ("out", "")]));
    assert!(state.print && state.files.is_empty());
    assert!(document.sprite() == &model);

    // newObject: `block` must be `true`; a block larger than the model shrinks to it; no focus
    // without a studio.
    same_as(
        &model,
        &[("action", "newObject"), ("block", "false")],
        |d| {
            d.new_surface_object(&NewObject::default()).unwrap();
        },
    );
    same_as(
        &model,
        &[("action", "newObject"), ("block", "true"), ("bw", "9")],
        |d| {
            let placed = place_block(d.sprite(), ROOT_KEY, 0, [9, 8, 8], Place::Center);
            assert_eq!(placed.block, [4, 5, 6]);
            let spec = NewObject {
                block: Some(BlockSpec {
                    size: placed.block,
                    origin: placed.origin,
                    frame: 0,
                    color: GREY,
                }),
                ..NewObject::default()
            };
            d.new_surface_object(&spec).unwrap();
        },
    );
    let created = reply(act(&mut document, &[("action", "newObject")]));
    assert_eq!(created.request, None);

    // setObject: rank -1 is automatic; a missing `visible` keeps a hidden object hidden.
    let mut objects = open_doc(&with_objects(&model, &["Tree"]));
    let edit = ObjectEdit {
        rank: Some(4),
        visible: Some(false),
        ..ObjectEdit::default()
    };
    objects.set_surface_object("Tree", &edit).unwrap();
    let objects = objects.sprite().clone();
    for (pairs, rank) in [
        (&[("rank", "-1")][..], Some(-1)),
        (&[("rank", "2")], Some(2)),
    ] {
        let mut all = vec![("action", "setObject"), ("object", "Tree")];
        all.extend_from_slice(pairs);
        same_as(&objects, &all, |d| {
            let edit = ObjectEdit {
                rank,
                ..ObjectEdit::default()
            };
            d.set_surface_object("Tree", &edit).unwrap();
        });
    }

    // blockLayout: a 22 × 21 × 22 block in cells of its size, opaque, on frame 0; or as asked.
    let big = root([30, 30, 30], 2);
    same_as(&big, &[("action", "blockLayout")], |d| {
        let plan = BlockPlan::new([22, 21, 22], [22, 21, 22]);
        d.surface_block_layout(ROOT_KEY, 0, &plan, GREY).unwrap();
    });
    same_as(
        &big,
        &[
            ("action", "blockLayout"),
            ("width", "2"),
            ("height", "3"),
            ("depth", "4"),
            ("cellH", "5"),
            ("a", "100"),
            ("frame", "1"),
        ],
        |d| {
            let plan = BlockPlan::new([2, 3, 4], [2, 5, 4]);
            let [r, g, b, _] = GREY;
            d.surface_block_layout(ROOT_KEY, 1, &plan, [r, g, b, 100])
                .unwrap();
        },
    );
}

/// A fake disk for Smart Object sources.
#[derive(Default)]
struct Disk {
    files: RefCell<HashMap<PathBuf, Vec<u8>>>,
}

impl SourceFiles for Disk {
    fn info(&self, path: &Path) -> Option<FileInfo> {
        self.files.borrow().get(path).map(|bytes| FileInfo {
            is_file: true,
            length: bytes.len() as u64,
            modified: Some((1, 0)),
        })
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .borrow()
            .get(path)
            .cloned()
            .ok_or(io::ErrorKind::NotFound.into())
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.files
            .borrow_mut()
            .insert(path.to_path_buf(), bytes.to_vec());
        Ok(())
    }
}

#[test]
fn headless_surface_setup_depth_and_flip_dispatch() {
    // The five setups.
    let empty = blank(72, 60, 1);
    for (action, seed) in [
        ("setupSurfaces", Seed::Starter),
        ("setupGroups", Seed::Starter),
        ("setupSurfacesEasy", Seed::Easy),
    ] {
        same_as(&empty, &[("action", action)], |d| {
            d.setup_six_surfaces(seed).unwrap();
        });
    }
    let mut document = open_doc(&empty);
    for action in ["setupSmartObjects", "convertToGroups"] {
        assert_eq!(
            error(act(&mut document, &[("action", action)])),
            SOURCES_ERROR
        );
    }
    let disk = Disk::default();
    let mut cache = SourceCache::default();
    let temp = Path::new("temp");
    let env = SurfaceEnv {
        sources: Some(Sources {
            cache: &mut cache,
            files: &disk,
            host_folder: None,
        }),
        temp: Some((temp, 42)),
        ..SurfaceEnv::default()
    };
    reply(act_with(
        &mut document,
        &[("action", "setupSmartObjects")],
        env,
    ));
    let path = temp.join("Surface_Texture_42.aseprite");
    let texture = sheet(document.sprite(), ROOT_KEY, TEXTURE);
    let layer = document.sprite().layer(texture).unwrap();
    assert_eq!(
        layer
            .smart_object_data()
            .map(|object| Path::new(object.filepath()).to_path_buf()),
        Some(path.clone())
    );
    assert!(disk.files.borrow().contains_key(&path));
    let env = SurfaceEnv {
        sources: Some(Sources {
            cache: &mut cache,
            files: &disk,
            host_folder: None,
        }),
        ..SurfaceEnv::default()
    };
    reply(act_with(
        &mut document,
        &[("action", "convertToGroups")],
        env,
    ));
    assert!(
        document
            .sprite()
            .layers()
            .iter()
            .all(|layer| !layer.is_smart_object())
    );

    // Depth from Base is generated on frame 0 of the target.
    let mut model = with_objects(&root([6, 6, 6], 2), &["Tree"]);
    let mut document = open_doc(&model);
    for key in [ROOT_KEY, "Tree"] {
        for frame in 0..2 {
            document
                .surface_block_layout(key, frame, &BlockPlan::new([4; 3], [6; 3]), RED)
                .unwrap();
        }
    }
    model = document.sprite().clone();
    same_as(&model, &[("action", "generateDepthFromBase")], |d| {
        d.generate_depth_from_base(ROOT_KEY, 0).unwrap();
    });
    same_as(
        &model,
        &[("action", "generateDepthFromBase"), ("object", "Tree")],
        |d| {
            d.generate_depth_from_base("Tree", 0).unwrap();
        },
    );

    // depthDab: one Depth Brush dab on frame 0, Front at 0,0 with radius 0 by default.
    let dab = |key: &'static str, face: Face, at: (i32, i32), size: u16, button: Button| {
        move |d: &mut Document| {
            let rect = object_rects(d.sprite(), key)[face.index()];
            let stroke = DepthStroke {
                tool: DepthTool::Brush,
                face,
                frame: 0,
                button,
                size,
                square: false,
                foreground: [255; 4],
                background: [0, 0, 0, 255],
            };
            let point = (rect.x + at.0, rect.y + at.1);
            d.depth_stroke(key, &stroke, &[point]).unwrap();
        }
    };
    same_as(
        &model,
        &[("action", "depthDab")],
        dab(ROOT_KEY, Face::Front, (0, 0), 1, Button::Primary),
    );
    same_as(
        &model,
        &[
            ("action", "depthDab"),
            ("face", "TOP"),
            ("u", "2"),
            ("v", "3"),
            ("radius", "1"),
            ("mode", "minus"),
        ],
        dab(ROOT_KEY, Face::Top, (2, 3), 3, Button::Secondary),
    );
    same_as(
        &model,
        &[
            ("action", "depthDab"),
            ("object", "Tree"),
            ("face", "Bottom"),
            ("u", "1"),
            ("v", "1"),
            ("radius", "99"),
            ("mode", "plus"),
        ],
        dab("Tree", Face::Down, (1, 1), 63, Button::Primary),
    );
    same_as(
        &model,
        &[
            ("action", "depthDab"),
            ("u", "2"),
            ("v", "2"),
            ("radius", "-3"),
        ],
        dab(ROOT_KEY, Face::Front, (2, 2), 1, Button::Primary),
    );

    // flipFace: Top and horizontal by default, on the active frame unless `frame` (from 1).
    let mut flips = model.clone();
    for frame in 0..2 {
        paint(&mut flips, ROOT_KEY, BASE, frame, Face::Top, (0, 0), BLUE);
        paint(&mut flips, "Tree", BASE, frame, Face::Left, (0, 0), BLUE);
    }
    let flip = |key: &'static str, face: Face, horizontal: bool, frame: u16| {
        move |d: &mut Document| {
            d.flip_surface_face(key, face, horizontal, frame).unwrap();
        }
    };
    same_as(
        &flips,
        &[("action", "flipFace")],
        flip(ROOT_KEY, Face::Top, true, 0),
    );
    same_as(
        &flips,
        &[
            ("action", "flipFace"),
            ("axis", "v"),
            ("frame", "2"),
            ("face", "left"),
            ("object", "Tree"),
        ],
        flip("Tree", Face::Left, false, 1),
    );
    same_as(
        &flips,
        &[
            ("action", "flipFace"),
            ("frame", "0"),
            ("axis", "x"),
            ("face", "nowhere"),
        ],
        flip(ROOT_KEY, Face::Top, true, 0),
    );
    // `down` is Down's slice name and `Bottom` its display name; nothing is painted there.
    for name in ["down", "Bottom"] {
        same_as(
            &flips,
            &[("action", "flipFace"), ("face", name)],
            flip(ROOT_KEY, Face::Down, true, 0),
        );
    }
    let mut acted = open_doc(&flips);
    let active = SurfaceEnv {
        frame: 1,
        ..SurfaceEnv::default()
    };
    reply(act_with(&mut acted, &[("action", "flipFace")], active));
    let mut expected = open_doc(&flips);
    expected
        .flip_surface_face(ROOT_KEY, Face::Top, true, 1)
        .unwrap();
    assert!(acted.sprite() == expected.sprite(), "the active frame");

    // linkDims: Top, 32 × 32 by default.
    let small = root([4, 4, 4], 1);
    same_as(&small, &[("action", "linkDims")], |d| {
        d.link_surface_dims(ROOT_KEY, Face::Top, 32, 32).unwrap();
    });
    same_as(
        &small,
        &[
            ("action", "linkDims"),
            ("face", "FRONT"),
            ("width", "5"),
            ("height", "300"),
        ],
        |d| {
            d.link_surface_dims(ROOT_KEY, Face::Front, 5, 256).unwrap();
        },
    );
}

#[test]
fn surface_face_flips_mirror_sheets_in_one_step() {
    let mut model = root([4, 4, 4], 2);
    for name in [BASE, TEXTURE, DEPTH] {
        paint(&mut model, ROOT_KEY, name, 0, Face::Front, (0, 1), RED);
    }
    paint(&mut model, ROOT_KEY, BASE, 0, Face::Top, (0, 0), BLUE);
    let mut document = open_doc(&model);
    document
        .flip_surface_face(ROOT_KEY, Face::Front, true, 0)
        .unwrap()
        .expect("a step");
    assert_eq!(document.session().undo_label(), Some(FLIP_H_LABEL));
    let sprite = document.sprite();
    for name in [BASE, TEXTURE, DEPTH] {
        assert_eq!(
            read(sprite, ROOT_KEY, name, 0, Face::Front, (3, 1)),
            RED,
            "{name}"
        );
        assert_eq!(
            read(sprite, ROOT_KEY, name, 0, Face::Front, (0, 1)),
            [0; 4],
            "{name}"
        );
    }
    assert_eq!(
        read(sprite, ROOT_KEY, BASE, 0, Face::Top, (0, 0)),
        BLUE,
        "other faces stay"
    );
    document
        .flip_surface_face(ROOT_KEY, Face::Front, false, 0)
        .unwrap();
    assert_eq!(document.session().undo_label(), Some(FLIP_V_LABEL));
    assert_eq!(
        read(document.sprite(), ROOT_KEY, BASE, 0, Face::Front, (3, 2)),
        RED
    );
    document.undo();
    document.undo();
    assert!(document.sprite() == &model, "each flip is one step");

    // A small cel grows to the canvas first; a frame with no cel changes nothing.
    let mut small = model.clone();
    let base = sheet(&small, ROOT_KEY, BASE);
    let front = object_rects(&small, ROOT_KEY)[Face::Front.index()];
    let mut image = Image::blank(1, 1, Depth::Rgba, 0).unwrap();
    image.set_pixel(0, 0, &RED);
    let cel = Cel {
        x: front.x as i16,
        y: front.y as i16,
        ..Cel::image(image)
    };
    small.set_cel(1, base, cel).unwrap();
    let mut document = open_doc(&small);
    document
        .flip_surface_face(ROOT_KEY, Face::Front, true, 1)
        .unwrap();
    let cel = document.sprite().cel(1, base).unwrap();
    assert_eq!((cel.x, cel.y), (0, 0));
    assert_eq!(
        read(document.sprite(), ROOT_KEY, BASE, 1, Face::Front, (3, 0)),
        RED
    );
    let mut document = open_doc(&model);
    assert!(
        document
            .flip_surface_face(ROOT_KEY, Face::Top, true, 9)
            .unwrap()
            .is_none()
    );
    // A cel that covers the face keeps its place, even away from 0,0; one that misses a side
    // grows to the canvas.
    let back = object_rects(&model, ROOT_KEY)[Face::Back.index()];
    let (w, h) = (model.width, model.height);
    let right = (back.x + i32::from(back.w)) as u16;
    for (x, y, cw, ch, u, kept) in [
        (1, 1, w - 1, h - 1, 0, (1, 1)),
        (back.x + 1, 0, w - back.x as u16 - 1, h, 1, (0, 0)),
        (0, 0, right - 1, h, 0, (0, 0)),
    ] {
        let mut sprite = model.clone();
        let mut image = Image::blank(cw, ch, Depth::Rgba, 0).unwrap();
        assert!(image.set_pixel((back.x + u - x) as u16, (back.y - y) as u16, &RED));
        let cel = Cel {
            x: x as i16,
            y: y as i16,
            ..Cel::image(image)
        };
        sprite.set_cel(1, base, cel).unwrap();
        let mut document = open_doc(&sprite);
        document
            .flip_surface_face(ROOT_KEY, Face::Back, true, 1)
            .unwrap();
        let sprite = document.sprite();
        let cel = sprite.cel(1, base).unwrap();
        assert_eq!((cel.x, cel.y), kept, "{x},{y}");
        let to = i32::from(back.w) - 1 - u;
        assert_eq!(
            read(sprite, ROOT_KEY, BASE, 1, Face::Back, (to, 0)),
            RED,
            "{x},{y}"
        );
    }
}

#[test]
fn headless_surface_export_bake_and_state() {
    let mut model = root([4, 4, 4], 2);
    paint(&mut model, ROOT_KEY, BASE, 0, Face::Front, (1, 1), RED);
    paint(&mut model, ROOT_KEY, BASE, 1, Face::Front, (2, 2), BLUE);
    // exportObj needs `out`; its frame counts from 1.
    let mut document = open_doc(&model);
    assert!(
        reply(act(&mut document, &[("action", "exportObj")]))
            .files
            .is_empty()
    );
    let out = Path::new("export").join("model.obj");
    for (frame, index) in [(None, 0), (Some("2"), 1)] {
        let mut pairs = vec![("action", "exportObj"), ("out", out.to_str().unwrap())];
        if let Some(frame) = frame {
            pairs.push(("frame", frame));
        }
        let files = reply(act(&mut document, &pairs)).files;
        let options = SurfaceExport {
            frame: index,
            ..SurfaceExport::default()
        };
        let bundle = surface_obj_bundle(&model, &out, &options).unwrap();
        assert_eq!(
            files,
            vec![
                (bundle.obj_path, bundle.obj.into_bytes()),
                (bundle.mtl_path, bundle.mtl.into_bytes()),
                (bundle.png_path, bundle.png),
            ]
        );
    }
    for frame in ["0", "3"] {
        assert_eq!(
            error(act(
                &mut document,
                &[("action", "exportObj"), ("out", "a.obj"), ("frame", frame)]
            )),
            "The frame is outside the sprite"
        );
    }
    assert!(document.sprite() == &model);

    // Both bake names, with yaw 45 and pitch 30 by default.
    for action in ["bake3D", "render3D"] {
        same_as(&model, &[("action", action)], |d| {
            d.bake_surface_render(45, 30).unwrap();
        });
        same_as(
            &model,
            &[("action", action), ("yaw", "180"), ("pitch", "0")],
            |d| {
                d.bake_surface_render(180, 0).unwrap();
            },
        );
    }
    let mut document = open_doc(&model);
    reply(act(&mut document, &[("action", "bake3D")]));
    let names: Vec<&str> = document.sprite().layers().iter().map(Layer::name).collect();
    assert!(names.contains(&ISO_DIFFUSE) && names.contains(&ISO_DEPTH));

    // state: the document state with the Easymetric sections, printed without `out`.
    let objects = with_objects(&model, &["Tree"]);
    let mut document = open_doc(&objects);
    let env = SurfaceEnv {
        frame: 1,
        filename: "model.aseprite",
        ..SurfaceEnv::default()
    };
    let state = reply(act_with(&mut document, &[("action", "state")], env));
    let expected = surface_state(&objects, ROOT_KEY, 1, None, "model.aseprite", false).to_json();
    assert_eq!(state.json.as_deref(), Some(expected.as_str()));
    assert!(state.print && state.files.is_empty());
    for part in [
        r#""version":1,"uiAvailable":false,"sprite":{"width":"#,
        r#""frame":1,"filename":"model.aseprite"}"#,
        r#""faces":{"BACK":{"base":{"hash":""#,
        r#""ghost":{"cols":[],"rows":[]}"#,
        r#""hasDepthLayer":true,"hasSurfaces":true"#,
        r#""modelSize":[4,4,4]"#,
        r#""key":"Tree","name":"Tree","offset":[0,0,0]"#,
        r#""studio":{"open":false}"#,
    ] {
        assert!(expected.contains(part), "{part} in {expected}");
    }
    let front = object_rects(&objects, ROOT_KEY)[Face::Front.index()];
    let uv = format!(r#""uv":[{},{},{},{}]"#, front.x, front.y, front.w, front.h);
    assert!(expected.contains(&uv), "{uv}");
    let with_out = reply(act(
        &mut document,
        &[("action", "state"), ("object", "Tree"), ("out", "s.json")],
    ));
    let text = surface_state(&objects, "Tree", 0, None, "", false).to_json();
    assert_eq!(
        with_out.files,
        vec![(PathBuf::from("s.json"), text.clone().into_bytes())]
    );
    assert_eq!(with_out.json, Some(text));
    assert!(!with_out.print);
    // The state shows the red pixel on Front of frame 0 only.
    let opaque = |key: &str, frame: u16| {
        let json = surface_state(&objects, key, frame, None, "", false).to_json();
        let at = json.find(r#""FRONT":{"base":"#).unwrap();
        json[at..]
            .split(r#""opaque":"#)
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap()
            .to_owned()
    };
    assert_eq!(opaque(ROOT_KEY, 0), "1");
    assert_eq!(opaque("Tree", 0), "0");
    // Ghost hints for the red pixel: columns of some faces, rows of others.
    let grids = [FaceGrid {
        on: false,
        ..FaceGrid::default()
    }; 6];
    let hints = ghost_hints(&objects, ROOT_KEY, [0; 6], &grids, [false; 3]);
    assert!(
        Face::ALL
            .into_iter()
            .any(|face| hints.col_missing(face) != hints.row_missing(face))
    );
    let json = surface_state(&objects, ROOT_KEY, 0, None, "", false).to_json();
    for face in Face::ALL {
        let entry = &json[json
            .find(&format!(r#""{}":{{"#, face.slice_name()))
            .unwrap()..];
        let list = |cells: Vec<u32>| format!("{cells:?}").replace(' ', "");
        let ghost = format!(
            r#""ghost":{{"cols":{},"rows":{}}}"#,
            list(hints.col_missing(face)),
            list(hints.row_missing(face))
        );
        assert!(entry.contains(&ghost), "{ghost} in {entry}");
    }
    // Each object's group and offset; frames past the end read the last one.
    let tree_group = objects.layer(group_id(&objects, "Tree")).unwrap().name();
    assert!(
        json.contains(&format!(r#""group":"{tree_group}""#)),
        "{json}"
    );
    let mut legacy = objects.clone();
    make_legacy(&mut legacy, "Tree", [2, 2, 2], [3, 0, 0]);
    let json = surface_state(&legacy, ROOT_KEY, 0, None, "", false).to_json();
    assert!(json.contains(r#""offset":[3,0,0]"#), "{json}");
    let last = surface_state(&objects, ROOT_KEY, 1, None, "", false).to_json();
    assert_eq!(
        surface_state(&objects, ROOT_KEY, 9, None, "", false).to_json(),
        last
    );
    assert!(last.contains(r#""FRONT":{"base":"#));
    // Sheets without a cel on the frame have no stats; no sheets, no surfaces.
    let mut gap = root([4, 4, 4], 1);
    gap.append_frame(100).unwrap();
    let json = surface_state(&gap, ROOT_KEY, 1, None, "", false).to_json();
    assert!(json.contains(r#""BACK":{"ghost":"#), "{json}");
    let json = surface_state(&blank(8, 8, 1), ROOT_KEY, 0, None, "", false).to_json();
    assert!(json.contains(r#""hasSurfaces":false"#), "{json}");

    // previewFloat: an open studio pops, docks or toggles; headless it does nothing.
    let mut document = open_doc(&model);
    assert_eq!(
        reply(act(
            &mut document,
            &[("action", "previewFloat"), ("mode", "pop")]
        ))
        .request,
        None
    );
    for (mode, expected) in [
        (Some("pop"), PreviewFloat::Pop),
        (Some("dock"), PreviewFloat::Dock),
        (Some("toggle"), PreviewFloat::Toggle),
        (Some("float"), PreviewFloat::Toggle),
        (None, PreviewFloat::Toggle),
    ] {
        let mut pairs = vec![("action", "previewFloat")];
        if let Some(mode) = mode {
            pairs.push(("mode", mode));
        }
        assert_eq!(
            reply(act_with(&mut document, &pairs, ui())).request,
            Some(StudioRequest::PreviewFloat(expected))
        );
    }
    assert!(document.sprite() == &model);
}

/// The JSON number or string after `"key":`.
fn field<'a>(json: &'a str, key: &str) -> &'a str {
    let start = json
        .find(&format!("\"{key}\":"))
        .unwrap_or_else(|| panic!("{key}"))
        + key.len()
        + 3;
    let rest = &json[start..];
    let end = rest.find([',', '}']).unwrap();
    rest[..end].trim_matches('"')
}

fn fnv64(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for pixel in bytes.chunks_exact(4) {
        hash ^= u64::from(u32::from_le_bytes(pixel.try_into().unwrap()));
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[test]
fn headless_preview_stats_reports_metrics() {
    let mut document = open_doc(&with_objects(&root([6, 6, 6], 1), &["Tree"]));
    for (key, origin, color) in [(ROOT_KEY, [0; 3], RED), ("Tree", [4; 3], BLUE)] {
        let plan = BlockPlan::at([2; 3], origin, [6; 3]);
        document.surface_block_layout(key, 0, &plan, color).unwrap();
    }
    let model = document.sprite().clone();
    let ticks = Counter::new(0.0);
    let clock = || {
        ticks.set(ticks.get() + 1.0);
        ticks.get()
    };
    let env = SurfaceEnv {
        clock: &clock,
        ..SurfaceEnv::default()
    };
    let raw = PathBuf::from("diffuse.rgba");
    let stats = reply(act_with(
        &mut document,
        &[("action", "previewStats"), ("raw", "diffuse.rgba")],
        env,
    ));
    let json = stats.json.unwrap();
    assert!(stats.print, "no out prints");
    assert!(json.starts_with(r#"{"cutoutPx":"#), "{json}");
    // One clock tick between each reading.
    assert_eq!(field(&json, "extractMs"), "1");
    assert_eq!(field(&json, "volumeMs"), "1");
    assert_eq!(field(&json, "renderMs"), "3");
    assert_eq!(field(&json, "shades"), "0");
    let (w, h): (usize, usize) = (
        field(&json, "outW").parse().unwrap(),
        field(&json, "outH").parse().unwrap(),
    );
    assert_eq!(stats.files.len(), 1);
    let (path, bytes) = &stats.files[0];
    assert_eq!(path, &raw);
    assert_eq!(bytes.len(), w * h * 4);
    assert_eq!(field(&json, "hash"), fnv64(bytes));
    assert!(
        bytes.chunks_exact(4).any(|pixel| pixel[3] > 0),
        "the model shows"
    );
    let objects = &json[json.find(r#""objects":"#).unwrap()..];
    assert!(
        objects.starts_with(r#""objects":[{"key":"","px":"#),
        "{objects}"
    );
    assert!(objects.contains(r#"{"key":"Tree","px":"#));
    let px: Vec<u64> = objects
        .split(r#""px":"#)
        .skip(1)
        .map(|part| part.split('}').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(px.len(), 2);
    assert!(px.iter().all(|&px| px > 0) && px.iter().sum::<u64>() <= (w * h) as u64);
    field(&json, "cutoutPx")
        .parse::<u32>()
        .expect("cut texels hit");
    assert!(document.sprite() == &model, "previewStats changes nothing");

    // `out` takes the text instead of the console; shades band the light.
    let out = reply(act(
        &mut document,
        &[
            ("action", "previewStats"),
            ("out", "stats.json"),
            ("shades", "3"),
        ],
    ));
    let banded = out.json.unwrap();
    assert!(!out.print);
    assert_eq!(
        out.files,
        vec![(PathBuf::from("stats.json"), banded.clone().into_bytes())]
    );
    assert_eq!(field(&banded, "shades"), "3");
    assert_ne!(field(&banded, "hash"), field(&json, "hash"));
    assert_eq!(field(&banded, "extractMs"), "0", "no clock, no time");
    for shades in ["2", "8"] {
        reply(act(
            &mut document,
            &[("action", "previewStats"), ("shades", shades)],
        ));
    }
    for shades in ["1", "9", "-1"] {
        assert_eq!(
            error(act(
                &mut document,
                &[("action", "previewStats"), ("shades", shades)]
            )),
            SHADES_ERROR
        );
    }
    // Other angles change the picture.
    let turned = reply(act(
        &mut document,
        &[("action", "previewStats"), ("yaw", "180"), ("pitch", "0")],
    ));
    assert_ne!(field(&turned.json.unwrap(), "hash"), field(&json, "hash"));
    let yawed = reply(act(
        &mut document,
        &[("action", "previewStats"), ("yaw", "180")],
    ));
    let direct = preview_stats(&model, 0, 180, 30, 0, &|| 0.0);
    assert_eq!(field(&yawed.json.unwrap(), "hash"), fnv64(&direct.raw));
}

#[test]
fn headless_preview_stats_chooses_documented_frame() {
    let mut document = open_doc(&root([6, 6, 6], 2));
    document
        .surface_block_layout(ROOT_KEY, 0, &BlockPlan::new([2; 3], [6; 3]), RED)
        .unwrap();
    document
        .surface_block_layout(ROOT_KEY, 1, &BlockPlan::new([4, 2, 4], [6; 3]), BLUE)
        .unwrap();
    let hash = |document: &mut Document, frame: Option<&str>| {
        let mut pairs = vec![("action", "previewStats")];
        if let Some(frame) = frame {
            pairs.push(("frame", frame));
        }
        let json = reply(act(document, &pairs)).json.unwrap();
        field(&json, "hash").to_owned()
    };
    let first = hash(&mut document, None);
    assert_eq!(
        hash(&mut document, Some("1")),
        first,
        "frame 1 is the default"
    );
    assert_ne!(
        hash(&mut document, Some("2")),
        first,
        "frame 2 is the second frame"
    );
    // The active frame does not matter.
    let env = SurfaceEnv {
        frame: 1,
        ..SurfaceEnv::default()
    };
    let json = reply(act_with(&mut document, &[("action", "previewStats")], env))
        .json
        .unwrap();
    assert_eq!(field(&json, "hash"), first);
    for frame in ["0", "3"] {
        assert_eq!(
            error(act(
                &mut document,
                &[("action", "previewStats"), ("frame", frame)]
            )),
            "The frame is outside the sprite"
        );
    }
}

/// 32-bit FNV-1a over the pixels, as `easymetric_golden.lua` hashed them.
fn fnv32(sprite: &Sprite, name: &str) -> String {
    let layer = sprite
        .layers()
        .iter()
        .find(|layer| layer.name() == name)
        .unwrap()
        .id();
    let CelData::Pixels(image) = &sprite.cel(0, layer).unwrap().data else {
        panic!("not a pixel cel");
    };
    let mut hash: u32 = 0x811c_9dc5;
    for pixel in image.to_bytes().chunks_exact(4) {
        hash = (hash ^ u32::from_le_bytes(pixel.try_into().unwrap())).wrapping_mul(16_777_619);
    }
    format!("{hash:08x}")
}

/// The golden line: the face UVs, then the baked Diffuse/Depth hashes at three views.
fn golden(document: &mut Document) -> String {
    let json = reply(act(document, &[("action", "state")])).json.unwrap();
    let faces = Face::ALL
        .into_iter()
        .map(|face| {
            let key = format!(r#""{}":{{"#, face.slice_name());
            let entry = &json[json.find(&key).unwrap()..];
            let uv = &entry[entry.find(r#""uv":["#).unwrap() + 6..];
            format!("{}={}", face.slice_name(), &uv[..uv.find(']').unwrap()])
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut line = format!("faces[{faces}]");
    for (yaw, pitch, name) in [
        ("45", "30", "bake45"),
        ("0", "0", "bake0"),
        ("180", "0", "bake180"),
    ] {
        let mut baked = Document::new(Project::new(document.sprite().clone()));
        reply(act(
            &mut baked,
            &[("action", "bake3D"), ("yaw", yaw), ("pitch", pitch)],
        ));
        let sprite = baked.sprite();
        line += &format!(
            " {name}={}/{}",
            fnv32(sprite, ISO_DIFFUSE),
            fnv32(sprite, ISO_DEPTH)
        );
    }
    line
}

#[test]
fn surface_headless_goldens_capture_canonical_models() {
    // The cross: a painted cross on Front and a block on Top. Setup now sizes each face from a
    // blank canvas, so a 24 × 30 sprite gives the 72 × 60 sheet the golden file recorded.
    let mut cross = open_doc(&blank(24, 30, 1));
    reply(act(&mut cross, &[("action", "setupSurfaces")]));
    let mut sprite = cross.sprite().clone();
    let base = sheet(&sprite, ROOT_KEY, BASE);
    let cel = sprite.cel(0, base).unwrap().clone();
    let CelData::Pixels(old) = &cel.data else {
        panic!("not a pixel cel");
    };
    assert_eq!((sprite.width, sprite.height), (72, 60));
    let mut image = Image::blank(72, 60, Depth::Rgba, 0).unwrap();
    image.blit(old, i32::from(cel.x), i32::from(cel.y)).unwrap();
    let mut draw = |us: std::ops::RangeInclusive<u16>,
                    vs: std::ops::RangeInclusive<u16>,
                    x: u16,
                    rgba: Rgba| {
        for v in vs {
            for u in us.clone() {
                image.set_pixel(x + u, v, &rgba);
            }
        }
    };
    draw(8..=15, 5..=24, 24, RED);
    draw(2..=21, 12..=16, 24, BLUE);
    draw(4..=19, 4..=19, 0, RED);
    sprite
        .set_cel(
            0,
            base,
            Cel {
                x: 0,
                y: 0,
                data: CelData::Pixels(image),
                ..cel
            },
        )
        .unwrap();
    let mut cross = open_doc(&sprite);

    // The block layout from block_layout_test.
    let mut block = open_doc(&blank(192, 256, 1));
    reply(act(&mut block, &[("action", "setupSurfaces")]));
    reply(act(
        &mut block,
        &[
            ("action", "blockLayout"),
            ("width", "22"),
            ("height", "21"),
            ("depth", "22"),
            ("cellW", "64"),
            ("cellH", "128"),
            ("cellD", "64"),
        ],
    ));

    // Depth sculpting.
    let mut sculpt = open_doc(&blank(72, 60, 1));
    for pairs in [
        &[("action", "setupSurfaces")][..],
        &[
            ("action", "blockLayout"),
            ("width", "12"),
            ("height", "14"),
            ("depth", "10"),
        ],
        &[("action", "generateDepthFromBase")],
        &[
            ("action", "depthDab"),
            ("face", "front"),
            ("u", "6"),
            ("v", "7"),
            ("radius", "2"),
            ("mode", "plus"),
        ],
    ] {
        reply(act(&mut sculpt, pairs));
    }

    // The UVs are aseprite2's; the hashes are regenerated from the Rust render (Q8). The sculpt
    // hashes equal aseprite2's golden file too.
    let lines = [golden(&mut cross), golden(&mut block), golden(&mut sculpt)];
    let expected = [
        "faces[TOP=0,0,24,30 DOWN=0,30,24,30 FRONT=24,0,24,30 BACK=24,30,24,30 RIGHT=48,0,24,30 LEFT=48,30,24,30] bake45=fed603c8/de365ebb bake0=03d21218/ae77a585 bake180=1bbb197e/ca0c7c45",
        "faces[TOP=0,0,64,64 DOWN=0,128,64,64 FRONT=64,0,64,128 BACK=64,128,64,128 RIGHT=128,0,64,128 LEFT=128,128,64,128] bake45=d04cdf33/52645657 bake0=b4f15ed9/08ad32c1 bake180=4df4ae13/c3bff465",
        "faces[TOP=0,0,12,10 DOWN=0,14,12,10 FRONT=12,0,12,14 BACK=12,14,12,14 RIGHT=24,0,10,14 LEFT=24,14,10,14] bake45=34f59565/78e1371d bake0=2e361d6c/bd2c1a7d bake180=e45dc4ad/10b2d0f4",
    ];
    assert_eq!(lines, expected);
}
