// SPDX-License-Identifier: GPL-2.0-only

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pixelee_codecs::bundle::save_bundle_failing_at;
use pixelee_codecs::{Project, encode_frame_bytes, recover_bundle};
use pixelee_core::SliceBounds;
use pixelee_core::user_data::PropertyValue;
use pixelee_core::{
    Cel, CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Slice, SliceKey, Sprite,
};
use pixelee_editor::Document;
use pixelee_editor::easymetric::{
    BASE, BlockSpec, DEPTH, ISO_DEPTH, ISO_DIFFUSE, ISO_NORMAL, IsoMaps, NewObject, ObjectMeta,
    RENDER_LABEL, ROOT_KEY, SceneSource, SurfaceExport, TEXTURE, bake_render, bake_view,
    box_face_sizes, export_surface_obj, object_groups, object_layers, object_rects,
    render_surface_scene, resolve_objects, surface_obj_bundle, surface_scene,
};
use pixelee_model3d::{
    ColumnLinks, Face, LinkedSamples, PIVOT_CENTER, PanelGrid, RenderMaps, RenderStyle,
    SceneObject, View, Volume, carve, render_scene,
};

/// 6 wide (X), 4 high (Y) and 2 deep (Z), so every axis is told apart.
const MODEL: [u32; 3] = [6, 4, 2];
const CLEAR: Rgba = [0; 4];

/// A colour per face, so the texture tells faces apart.
fn face_color(face: Face) -> Rgba {
    let i = face.index() as u8;
    [40 + i * 30, 200 - i * 25, 90 + i * 10, 255]
}

fn sheet_size() -> (u16, u16) {
    let sheet = box_face_sizes(MODEL).layout().sheet_size();
    (sheet.w as u16, sheet.h as u16)
}

/// A set-up root model on `frames` frames whose Base and Texture cover every face. Depth is
/// blank (flat) unless painted.
fn model(frames: usize) -> Sprite {
    let (w, h) = sheet_size();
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
    let layout = box_face_sizes(MODEL).layout();
    for face in Face::ALL {
        let r = layout.face_rect(face);
        let bounds = SliceBounds::new(r.x, r.y, u32::from(r.w), u32::from(r.h));
        sprite.add_slice(Slice::with_keys(
            face.slice_name(),
            vec![SliceKey::new(0, bounds)],
        ));
    }
    for frame in 0..frames as u16 {
        for face in Face::ALL {
            fill(
                &mut sprite,
                ROOT_KEY,
                BASE,
                frame,
                face,
                [255, 255, 255, 255],
            );
            fill(
                &mut sprite,
                ROOT_KEY,
                TEXTURE,
                frame,
                face,
                face_color(face),
            );
        }
    }
    sprite
}

fn sheet_layer(sprite: &Sprite, key: &str, sheet: &str) -> LayerId {
    let layers = object_layers(sprite, key);
    match sheet {
        BASE => layers.base,
        TEXTURE => layers.texture,
        _ => layers.depth,
    }
    .unwrap()
}

/// Sets face pixels (`u`, `v`) for which `pick` is true on `frame`'s cel of a sheet.
fn paint(
    sprite: &mut Sprite,
    key: &str,
    sheet: &str,
    frame: u16,
    face: Face,
    pick: impl Fn(i32, i32) -> bool,
    px: Rgba,
) {
    let id = sheet_layer(sprite, key, sheet);
    let r = object_rects(sprite, key)[face.index()];
    let cel = sprite.cel(frame, id).unwrap().clone();
    let CelData::Pixels(mut image) = cel.data.clone() else {
        panic!("not a pixel cel");
    };
    for v in 0..i32::from(r.h) {
        for u in 0..i32::from(r.w) {
            if pick(u, v) {
                let x = (r.x + u - i32::from(cel.x)) as u16;
                let y = (r.y + v - i32::from(cel.y)) as u16;
                assert!(image.pixel(x, y).is_some());
                image.set_pixel(x, y, &px);
            }
        }
    }
    let cel = Cel {
        data: CelData::Pixels(image),
        ..cel
    };
    sprite.set_cel(frame, id, cel).unwrap();
}

fn fill(sprite: &mut Sprite, key: &str, sheet: &str, frame: u16, face: Face, px: Rgba) {
    paint(sprite, key, sheet, frame, face, |_, _| true, px);
}

fn open_doc(sprite: &Sprite) -> Document {
    Document::new(Project::new(sprite.clone()))
}

fn layer_named(sprite: &Sprite, name: &str) -> Vec<(usize, LayerId)> {
    sprite
        .layers()
        .iter()
        .enumerate()
        .filter(|(_, layer)| layer.name() == name)
        .map(|(index, layer)| (index, layer.id()))
        .collect()
}

fn names(sprite: &Sprite) -> Vec<String> {
    sprite
        .layers()
        .iter()
        .map(|layer| layer.name().to_owned())
        .collect()
}

fn cel_of(sprite: &Sprite, frame: u16, name: &str) -> (i16, i16, Image) {
    let found = layer_named(sprite, name);
    assert_eq!(found.len(), 1, "one {name} layer");
    let cel = sprite.cel(frame, found[0].1).unwrap();
    let CelData::Pixels(image) = &cel.data else {
        panic!("not a pixel cel");
    };
    (cel.x, cel.y, image.clone())
}

fn error(result: pixelee_codecs::Result<impl Sized>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.to_string(),
    }
}

fn corners(image: &Image) -> [Rgba; 4] {
    let (w, h) = (image.width() - 1, image.height() - 1);
    [(0, 0), (w, 0), (0, h), (w, h)].map(|(x, y)| image.pixel(x, y).unwrap().try_into().unwrap())
}

/// A preview view far from the bake's: another style, bands, shown cut texels, no outline and
/// panel grids.
fn preview_view() -> View {
    View {
        yaw: 45,
        pitch: 30,
        pivot: [20, 70, 50],
        style: RenderStyle::WireframeTex,
        cutouts: false,
        show_cutouts: true,
        outline: false,
        shades: 3,
        grids: [PanelGrid {
            on: true,
            count_h: 2,
            spacing_h: 0,
            count_v: 2,
            spacing_v: 0,
        }; 6],
    }
}

/// The render of `scene` built directly: each object carved with the view's pivot, with its
/// own priority and no grids.
fn direct_render(scene: &[SceneSource], view: &View, links: ColumnLinks) -> RenderMaps {
    let linked: Vec<LinkedSamples> = scene
        .iter()
        .map(|source| LinkedSamples::new(&source.samples, links))
        .collect();
    let volumes: Vec<Volume> = linked.iter().map(|l| carve(l, view.pivot)).collect();
    let objects: Vec<SceneObject> = scene
        .iter()
        .zip(&linked)
        .zip(&volumes)
        .map(|((source, samples), volume)| SceneObject {
            samples,
            volume,
            center: source.center,
            priority: source.priority,
            grids: false,
        })
        .collect();
    render_scene(&objects, view).maps
}

/// `model(1)` with only Top drawn, so the carving keeps a slab at the pivot.
fn top_only() -> Sprite {
    let mut sprite = model(1);
    for face in Face::ALL.into_iter().filter(|&face| face != Face::Top) {
        fill(&mut sprite, ROOT_KEY, BASE, 0, face, CLEAR);
        fill(&mut sprite, ROOT_KEY, TEXTURE, 0, face, CLEAR);
    }
    sprite
}

/// Changes the stored settings of the object `key`.
fn set_meta(sprite: &mut Sprite, key: &str, change: impl FnOnce(&mut ObjectMeta)) {
    let (id, mut meta) = object_groups(sprite)
        .into_iter()
        .find(|(_, meta)| meta.key == key)
        .unwrap();
    change(&mut meta);
    let mut data = sprite.layer(id).unwrap().user_data().clone();
    data.set_user_property("easymetric", PropertyValue::String(meta.to_string()))
        .unwrap();
    sprite
        .edit_layer(id, |layer| layer.set_user_data(data))
        .unwrap();
}

#[test]
fn surface_bake_is_atomic_and_excludes_preview_background() {
    // The bake view is fixed: only yaw and pitch come in.
    assert!(
        bake_view(-30, 15)
            == View {
                yaw: -30,
                pitch: 15,
                pivot: PIVOT_CENTER,
                style: RenderStyle::TexturedLit,
                cutouts: true,
                show_cutouts: false,
                outline: true,
                shades: 0,
                grids: [PanelGrid::default(); 6],
            }
    );

    // A first bake adds the three layers on top, Depth first, in one undo step.
    let mut original = model(2);
    for face in Face::ALL {
        fill(&mut original, ROOT_KEY, TEXTURE, 1, face, [1, 2, 3, 255]);
    }
    let original = original;
    let mut doc = open_doc(&original);
    let maps = bake_render(&original, 45, 30).unwrap();
    assert!(
        maps == render_surface_scene(
            &surface_scene(&original, 0, true),
            &bake_view(45, 30),
            |_| { [false; 3] }
        )
        .maps
    );
    let edit = doc.bake_surface_render(45, 30).unwrap();
    assert!(edit.is_some());
    assert_eq!(doc.session().undo_label(), Some(RENDER_LABEL));
    assert_eq!(
        names(doc.sprite()),
        [DEPTH, BASE, TEXTURE, ISO_DEPTH, ISO_NORMAL, ISO_DIFFUSE]
    );
    for (name, image) in [
        (ISO_DEPTH, &maps.depth),
        (ISO_NORMAL, &maps.normal),
        (ISO_DIFFUSE, &maps.diffuse),
    ] {
        let (x, y, cel) = cel_of(doc.sprite(), 0, name);
        assert_eq!((x, y), (0, 0));
        assert!(&cel == image, "{name} holds its map");
        // No ray hits the corners: the background is never baked.
        assert_eq!(corners(&cel), [CLEAR; 4], "{name} corners");
        let side = cel.width();
        assert!(
            cel.pixel(side / 2, side / 2).unwrap()[3] > 0,
            "{name} centre"
        );
        let id = layer_named(doc.sprite(), name)[0].1;
        assert!(doc.sprite().cel(1, id).is_none(), "{name} only on frame 0");
    }

    // One undo takes all of it back, and redo brings it again.
    assert!(doc.undo().is_some());
    assert!(doc.sprite() == &original);
    assert!(doc.redo().is_some());
    let baked = doc.sprite().clone();
    assert_eq!(layer_named(&baked, ISO_NORMAL).len(), 1);

    // The same bake again changes nothing and makes no step.
    assert!(doc.bake_surface_render(45, 30).unwrap().is_none());

    // Another view replaces the maps in the same layers; a moved cel keeps its place.
    let mut moved = baked.clone();
    let normal_id = layer_named(&moved, ISO_NORMAL)[0].1;
    let cel = moved.cel(0, normal_id).unwrap().clone();
    moved
        .set_cel(0, normal_id, Cel { x: 3, y: -5, ..cel })
        .unwrap();
    let mut doc = open_doc(&moved);
    let turned = bake_render(&moved, 200, -10).unwrap();
    assert!(turned != maps);
    doc.bake_surface_render(200, -10).unwrap().unwrap();
    assert_eq!(names(doc.sprite()), names(&baked));
    let (x, y, image) = cel_of(doc.sprite(), 0, ISO_NORMAL);
    assert_eq!((x, y), (3, -5));
    assert!(image == turned.normal);
    assert!(cel_of(doc.sprite(), 0, ISO_DIFFUSE).2 == turned.diffuse);
    assert!(cel_of(doc.sprite(), 0, ISO_DEPTH).2 == turned.depth);

    // An existing Iso layer is used, not duplicated; the lowest of two wins.
    let mut low = original.clone();
    let first = low.add_layer(Layer::image(ISO_DIFFUSE), 0).unwrap();
    let second = low.add_layer(Layer::image(ISO_DIFFUSE), 0).unwrap();
    let mut doc = open_doc(&low);
    doc.bake_surface_render(45, 30).unwrap().unwrap();
    let sprite = doc.sprite();
    let expected = [
        DEPTH,
        BASE,
        TEXTURE,
        ISO_DIFFUSE,
        ISO_DIFFUSE,
        ISO_DEPTH,
        ISO_NORMAL,
    ];
    assert_eq!(names(sprite), expected);
    let CelData::Pixels(image) = &sprite.cel(0, first).unwrap().data else {
        panic!("not a pixel cel");
    };
    assert!(image == &maps.diffuse);
    assert!(sprite.cel(0, second).is_none());

    // The Render button writes the preview's maps, preview options and all, on its frame.
    let preview = render_surface_scene(&surface_scene(&original, 1, true), &preview_view(), |_| {
        [false; 3]
    })
    .maps;
    assert!(preview != maps);
    // No object takes the view's grids.
    let gridless = View {
        grids: [PanelGrid::default(); 6],
        ..preview_view()
    };
    let scene1 = surface_scene(&original, 1, true);
    assert!(render_surface_scene(&scene1, &gridless, |_| [false; 3]).maps == preview);
    // Links and the view's pivot reach the carving.
    let mut bumped = original.clone();
    fill(
        &mut bumped,
        ROOT_KEY,
        DEPTH,
        0,
        Face::Front,
        [128, 128, 128, 255],
    );
    paint(
        &mut bumped,
        ROOT_KEY,
        DEPTH,
        0,
        Face::Front,
        |u, _| u >= 3,
        [255; 4],
    );
    let bumped_scene = surface_scene(&bumped, 0, true);
    let plain = render_surface_scene(&bumped_scene, &bake_view(90, 0), |_| [false; 3]);
    let linked = render_surface_scene(&bumped_scene, &bake_view(90, 0), |key| {
        [false, key == ROOT_KEY, false]
    });
    assert!(plain.maps != linked.maps);
    let moved_pivot = View {
        pivot: [0, 0, 0],
        ..bake_view(90, 0)
    };
    assert!(render_surface_scene(&bumped_scene, &moved_pivot, |_| [false; 3]).maps != plain.maps);
    let mut doc = open_doc(&original);
    doc.bake_surface_maps(1, &preview, IsoMaps::default())
        .unwrap()
        .unwrap();
    assert_eq!(doc.session().undo_label(), Some(RENDER_LABEL));
    for (name, image) in [
        (ISO_DEPTH, &preview.depth),
        (ISO_NORMAL, &preview.normal),
        (ISO_DIFFUSE, &preview.diffuse),
    ] {
        let (_, _, cel) = cel_of(doc.sprite(), 1, name);
        assert!(&cel == image, "{name} on frame 1");
        assert_eq!(corners(&cel), [CLEAR; 4], "{name} has no background");
        let id = layer_named(doc.sprite(), name)[0].1;
        assert!(doc.sprite().cel(0, id).is_none());
    }

    // Only the chosen maps are written.
    for (chosen, expected) in [
        (
            IsoMaps {
                normal: true,
                ..IsoMaps::default()
            },
            vec![ISO_NORMAL],
        ),
        (
            IsoMaps {
                diffuse: true,
                ..IsoMaps::default()
            },
            vec![ISO_DIFFUSE],
        ),
        (
            IsoMaps {
                depth: true,
                diffuse: true,
                ..IsoMaps::default()
            },
            vec![ISO_DEPTH, ISO_DIFFUSE],
        ),
        (IsoMaps::ALL, vec![ISO_DEPTH, ISO_NORMAL, ISO_DIFFUSE]),
    ] {
        let mut doc = open_doc(&original);
        doc.bake_surface_maps(0, &preview, chosen).unwrap().unwrap();
        let added: Vec<String> = names(doc.sprite()).split_off(3);
        assert_eq!(added, expected, "{chosen:?}");
    }

    // Refusals change nothing and make no step.
    let mut doc = open_doc(&original);
    assert_eq!(
        error(doc.bake_surface_maps(2, &preview, IsoMaps::ALL)),
        "The frame is outside the sprite"
    );
    assert!(doc.session().undo_label().is_none());
    assert!(doc.sprite() == &original);

    let (w, h) = sheet_size();
    let indexed = Sprite::empty(w, h, Depth::Indexed).unwrap();
    let mut doc = open_doc(&indexed);
    assert_eq!(
        error(doc.bake_surface_render(45, 30)),
        "Rendering to Iso layers needs an RGBA sprite"
    );
    assert_eq!(
        error(doc.bake_surface_maps(0, &preview, IsoMaps::ALL)),
        "Rendering to Iso layers needs an RGBA sprite"
    );
    assert!(doc.session().undo_label().is_none());
    assert!(doc.sprite() == &indexed);
    let gray = Sprite::empty(w, h, Depth::Grayscale).unwrap();
    let mut doc = open_doc(&gray);
    assert_eq!(
        error(doc.bake_surface_render(45, 30)),
        "Rendering to Iso layers needs an RGBA sprite"
    );
    assert!(doc.sprite() == &gray);

    // The scene renders as built directly: carved with the view's pivot, no grids, and each
    // object with its own priority.
    let top = surface_scene(&top_only(), 0, true);
    for pivot in [[0, 0, 0], [100, 100, 100]] {
        let view = View {
            pivot,
            ..preview_view()
        };
        assert!(
            render_surface_scene(&top, &view, |_| [false; 3]).maps
                == direct_render(&top, &view, [false; 3])
        );
    }
    let mut doc = open_doc(&model(1));
    doc.new_surface_object(&NewObject {
        name: "Twin".to_owned(),
        block: Some(BlockSpec {
            size: MODEL,
            origin: [0, 0, 0],
            frame: 0,
            color: [10, 20, 30, 255],
        }),
    })
    .unwrap();
    let twins = surface_scene(doc.sprite(), 0, true);
    assert_eq!(twins.iter().map(|t| t.priority).collect::<Vec<_>>(), [0, 1]);
    let view = bake_view(45, 30);
    let rendered = render_surface_scene(&twins, &view, |_| [false; 3]).maps;
    assert!(rendered == direct_render(&twins, &view, [false; 3]));
    let mut tied = twins.clone();
    for twin in &mut tied {
        twin.priority = 0;
    }
    assert!(rendered != direct_render(&tied, &view, [false; 3]));
}

/// What the tests read back from an OBJ file.
#[derive(Default)]
struct Obj {
    header: Vec<String>,
    /// Name and the range of its faces in `faces`.
    objects: Vec<(String, std::ops::Range<usize>)>,
    v: Vec<[f32; 3]>,
    vt: Vec<[f32; 2]>,
    vn: Vec<[f32; 3]>,
    /// Per face: four (v, vt) indices, 0-based, and its vn index.
    faces: Vec<([(usize, usize); 4], usize)>,
}

fn floats<const N: usize>(rest: &str) -> [f32; N] {
    let values: Vec<f32> = rest
        .split_whitespace()
        .map(|t| t.parse().unwrap())
        .collect();
    values.try_into().unwrap()
}

fn parse_obj(text: &str) -> Obj {
    let mut obj = Obj::default();
    for line in text.lines() {
        let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
        match tag {
            "v" => obj.v.push(floats(rest)),
            "vt" => obj.vt.push(floats(rest)),
            "vn" => obj.vn.push(floats(rest)),
            "o" => {
                let at = obj.faces.len();
                obj.objects.push((rest.to_owned(), at..at));
            }
            "f" => {
                let corners: Vec<[usize; 3]> = rest
                    .split_whitespace()
                    .map(|corner| {
                        let parts: Vec<usize> =
                            corner.split('/').map(|n| n.parse().unwrap()).collect();
                        [parts[0] - 1, parts[1] - 1, parts[2] - 1]
                    })
                    .collect();
                assert_eq!(corners.len(), 4, "quads only");
                let vn = corners[0][2];
                assert!(corners.iter().all(|c| c[2] == vn), "one normal per quad");
                obj.faces
                    .push((std::array::from_fn(|k| (corners[k][0], corners[k][1])), vn));
                obj.objects.last_mut().unwrap().1.end = obj.faces.len();
            }
            _ => {
                assert!(obj.objects.is_empty(), "unexpected line {line}");
                obj.header.push(line.to_owned());
            }
        }
    }
    obj
}

/// The face a normal points out of.
fn face_of(n: [f32; 3]) -> Face {
    match n.map(|c| c as i32) {
        [0, 0, 1] => Face::Front,
        [0, 0, -1] => Face::Back,
        [1, 0, 0] => Face::Right,
        [-1, 0, 0] => Face::Left,
        [0, 1, 0] => Face::Top,
        [0, -1, 0] => Face::Down,
        other => panic!("not an axis normal {other:?}"),
    }
}

/// Exposed voxel faces of `volume` by face, counted from its voxels.
fn exposed(volume: &Volume) -> [usize; 6] {
    let mut count = [0; 6];
    let [sx, sy, sz] = volume.size().map(i64::from);
    for y in 0..sy {
        for z in 0..sz {
            for x in 0..sx {
                if !volume.is_solid(x, y, z) {
                    continue;
                }
                // y runs down and z towards Front in the volume.
                for (face, [dx, dy, dz]) in [
                    (Face::Front, [0, 0, 1]),
                    (Face::Back, [0, 0, -1]),
                    (Face::Right, [1, 0, 0]),
                    (Face::Left, [-1, 0, 0]),
                    (Face::Top, [0, -1, 0]),
                    (Face::Down, [0, 1, 0]),
                ] {
                    if !volume.is_solid(x + dx, y + dy, z + dz) {
                        count[face.index()] += 1;
                    }
                }
            }
        }
    }
    count
}

fn faces_by_side(obj: &Obj, range: std::ops::Range<usize>) -> [usize; 6] {
    let mut count = [0; 6];
    for (_, vn) in &obj.faces[range] {
        count[face_of(obj.vn[*vn]).index()] += 1;
    }
    count
}

/// The vertex bounds of an object's faces: min and max per axis.
fn bounds(obj: &Obj, range: std::ops::Range<usize>) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for (corners, _) in &obj.faces[range] {
        for &(v, _) in corners {
            for a in 0..3 {
                lo[a] = lo[a].min(obj.v[v][a]);
                hi[a] = hi[a].max(obj.v[v][a]);
            }
        }
    }
    (lo, hi)
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4)
}

/// Every texture coordinate lies in 0..1 and, mapped onto the canvas, inside the rect of the
/// face its quad faces. Top faces have the highest y.
fn check_uvs(obj: &Obj, range: std::ops::Range<usize>, rects: [Rect; 6], canvas: (u16, u16)) {
    let (w, h) = (f32::from(canvas.0), f32::from(canvas.1));
    for (corners, vn) in &obj.faces[range] {
        let rect = rects[face_of(obj.vn[*vn]).index()];
        for &(_, vt) in corners {
            let [u, v] = obj.vt[vt];
            assert!((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v));
            let (x, y) = (u * w, (1.0 - v) * h);
            let inside = |p: f32, lo: i32, len: u16| {
                p >= lo as f32 - 1e-3 && p <= (lo + i32::from(len)) as f32 + 1e-3
            };
            assert!(
                inside(x, rect.x, rect.w) && inside(y, rect.y, rect.h),
                "uv in rect"
            );
        }
    }
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("pixelee-s07-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn listing(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn read_bundle(paths: &[&Path; 3]) -> [Vec<u8>; 3] {
    paths.map(|path| std::fs::read(path).unwrap())
}

#[test]
fn surface_export_writes_coherent_obj_bundle() {
    let folder = scratch("export");
    let sprite = model(2);
    let canvas = (sprite.width, sprite.height);

    // One object: the extension is replaced and the files name each other.
    let bundle = export_surface_obj(
        &sprite,
        &folder.join("model.ase"),
        &SurfaceExport::default(),
    )
    .unwrap();
    assert_eq!(listing(&folder), ["model.mtl", "model.obj", "model.png"]);
    assert_eq!(bundle.obj_path, folder.join("model.obj"));
    let obj_text = std::fs::read_to_string(folder.join("model.obj")).unwrap();
    assert_eq!(obj_text, bundle.obj);
    let mtl = std::fs::read_to_string(folder.join("model.mtl")).unwrap();
    assert_eq!(
        mtl.lines().collect::<Vec<_>>(),
        [
            "# Aseprite 2.0 Easymetric Material",
            "newmtl EasymetricMat",
            "Ka 1.000 1.000 1.000",
            "Kd 1.000 1.000 1.000",
            "Ks 0.000 0.000 0.000",
            "d 1.0",
            "illum 1",
            "map_Kd model.png",
        ]
    );
    // The texture is the flattened frame at the canvas size.
    let png = std::fs::read(folder.join("model.png")).unwrap();
    assert_eq!(png, encode_frame_bytes(&sprite, 0, "png").unwrap());
    let texture = Project::open(&folder.join("model.png")).unwrap();
    assert_eq!((texture.sprite.width, texture.sprite.height), canvas);

    let obj = parse_obj(&obj_text);
    assert_eq!(
        obj.header,
        [
            "# Aseprite 2.0 Easymetric Sculpted 3D Model",
            "mtllib model.mtl",
            "usemtl EasymetricMat",
        ]
    );
    assert_eq!(obj.objects.len(), 1);
    let (name, range) = obj.objects[0].clone();
    assert_eq!(name, "EasymetricSculptedModel");
    assert_eq!(obj.v.len(), 4 * obj.faces.len());
    assert_eq!(obj.vt.len(), 4 * obj.faces.len());
    assert_eq!(obj.vn.len(), obj.faces.len());
    // One quad per exposed voxel face.
    let scene = surface_scene(&sprite, 0, true);
    let volume = carve(
        &LinkedSamples::new(&scene[0].samples, [false; 3]),
        PIVOT_CENTER,
    );
    assert_eq!(faces_by_side(&obj, range.clone()), exposed(&volume));
    // Centred on the origin with y up: Top quads are the highest.
    let half = MODEL.map(|side| side as f32 / 2.0);
    let (lo, hi) = bounds(&obj, range.clone());
    assert!(
        near(lo, half.map(|h| -h)) && near(hi, half),
        "{lo:?} {hi:?}"
    );
    for (corners, vn) in &obj.faces[range.clone()] {
        let y: Vec<f32> = corners.iter().map(|&(v, _)| obj.v[v][1]).collect();
        match face_of(obj.vn[*vn]) {
            Face::Top => assert!(y.iter().all(|&y| (y - half[1]).abs() < 1e-4)),
            Face::Down => assert!(y.iter().all(|&y| (y + half[1]).abs() < 1e-4)),
            _ => {}
        }
    }
    check_uvs(&obj, range, object_rects(&sprite, ROOT_KEY), canvas);

    // The frame option picks the texture and the sheets.
    let mut framed = sprite.clone();
    for sheet in [BASE, TEXTURE] {
        paint(
            &mut framed,
            ROOT_KEY,
            sheet,
            1,
            Face::Front,
            |u, v| u < 2 && v < 2,
            CLEAR,
        );
    }
    let other = surface_obj_bundle(
        &framed,
        &folder.join("model"),
        &SurfaceExport {
            frame: 1,
            ..SurfaceExport::default()
        },
    )
    .unwrap();
    assert_eq!(other.png, encode_frame_bytes(&framed, 1, "png").unwrap());
    assert_ne!(other.png, bundle.png);
    assert_ne!(other.obj, bundle.obj);
    let frame0 =
        surface_obj_bundle(&framed, &folder.join("model"), &SurfaceExport::default()).unwrap();
    assert_eq!(frame0.obj, bundle.obj);
    assert_eq!(
        error(surface_obj_bundle(
            &framed,
            &folder.join("model"),
            &SurfaceExport {
                frame: 2,
                ..SurfaceExport::default()
            },
        )),
        "The frame is outside the sprite"
    );

    // Linking the Front/Back column gives Back the bump sculpted into Front.
    let mut bumped = sprite.clone();
    paint(
        &mut bumped,
        ROOT_KEY,
        DEPTH,
        0,
        Face::Front,
        |u, _| u >= 3,
        [255, 255, 255, 255],
    );
    paint(
        &mut bumped,
        ROOT_KEY,
        DEPTH,
        0,
        Face::Front,
        |u, _| u < 3,
        [128, 128, 128, 255],
    );
    fill(
        &mut bumped,
        ROOT_KEY,
        DEPTH,
        0,
        Face::Back,
        [128, 128, 128, 255],
    );
    let unlinked = parse_obj(
        &surface_obj_bundle(&bumped, &folder.join("m"), &SurfaceExport::default())
            .unwrap()
            .obj,
    );
    let linked_export = SurfaceExport {
        links: BTreeMap::from([(ROOT_KEY.to_owned(), [false, true, false])]),
        ..SurfaceExport::default()
    };
    let linked = parse_obj(
        &surface_obj_bundle(&bumped, &folder.join("m"), &linked_export)
            .unwrap()
            .obj,
    );
    let scene = surface_scene(&bumped, 0, true);
    for (obj, links) in [(&unlinked, [false; 3]), (&linked, [false, true, false])] {
        let volume = carve(&LinkedSamples::new(&scene[0].samples, links), PIVOT_CENTER);
        assert_eq!(faces_by_side(obj, 0..obj.faces.len()), exposed(&volume));
    }
    assert_ne!(
        faces_by_side(&unlinked, 0..unlinked.faces.len()),
        faces_by_side(&linked, 0..linked.faces.len())
    );
    // Links of another key do nothing.
    let elsewhere = SurfaceExport {
        links: BTreeMap::from([("other".to_owned(), [true; 3])]),
        ..SurfaceExport::default()
    };
    assert_eq!(
        surface_obj_bundle(&bumped, &folder.join("m"), &elsewhere)
            .unwrap()
            .obj,
        surface_obj_bundle(&bumped, &folder.join("m"), &SurfaceExport::default())
            .unwrap()
            .obj
    );

    // Depth sculpts the mesh only when asked for; the pivot moves the carving slab.
    let mut sculpted = sprite.clone();
    paint(
        &mut sculpted,
        ROOT_KEY,
        DEPTH,
        0,
        Face::Front,
        |u, _| u >= 3,
        [255, 255, 255, 255],
    );
    paint(
        &mut sculpted,
        ROOT_KEY,
        DEPTH,
        0,
        Face::Front,
        |u, _| u < 3,
        [128, 128, 128, 255],
    );
    let export = |sprite: &Sprite, options: SurfaceExport| {
        surface_obj_bundle(sprite, &folder.join("d"), &options)
            .unwrap()
            .obj
    };
    let flat = export(&sprite, SurfaceExport::default());
    let deep = export(&sculpted, SurfaceExport::default());
    assert_ne!(deep, flat);
    let ignored = SurfaceExport {
        use_depth: false,
        ..SurfaceExport::default()
    };
    assert_eq!(export(&sculpted, ignored.clone()), flat);
    let pivoted = export(
        &sculpted,
        SurfaceExport {
            pivot: [0, 0, 0],
            ..SurfaceExport::default()
        },
    );
    let scene = surface_scene(&sculpted, 0, true);
    for (text, pivot) in [(&deep, PIVOT_CENTER), (&pivoted, [0, 0, 0])] {
        let obj = parse_obj(text);
        let volume = carve(&LinkedSamples::new(&scene[0].samples, [false; 3]), pivot);
        assert_eq!(faces_by_side(&obj, 0..obj.faces.len()), exposed(&volume));
        // Bumps pad the volume; their texture coordinates are clamped into the face rects.
        assert!(volume.pad().iter().any(|&pad| pad > 0));
        check_uvs(&obj, 0..obj.faces.len(), scene[0].rects, canvas);
        // The Base box keeps its size across; the bump sticks out of Front.
        let (lo, hi) = bounds(&obj, 0..obj.faces.len());
        assert!(near([lo[0], lo[1], hi[0]], [-half[0], -half[1], half[0]]));
        assert!((hi[1] - half[1]).abs() < 1e-4 && hi[2] > half[2] + 0.5);
    }

    // With one face pair drawn the pivot places the kept slab; the default is the centre.
    let top = top_only();
    let centred = export(&top, SurfaceExport::default());
    assert_eq!(
        centred,
        export(
            &top,
            SurfaceExport {
                pivot: PIVOT_CENTER,
                ..SurfaceExport::default()
            }
        )
    );
    let low = export(
        &top,
        SurfaceExport {
            pivot: [0, 0, 0],
            ..SurfaceExport::default()
        },
    );
    assert_ne!(low, centred);
    let top_scene = surface_scene(&top, 0, true);
    for (text, pivot) in [(&centred, PIVOT_CENTER), (&low, [0, 0, 0])] {
        let obj = parse_obj(text);
        let volume = carve(
            &LinkedSamples::new(&top_scene[0].samples, [false; 3]),
            pivot,
        );
        assert_eq!(faces_by_side(&obj, 0..obj.faces.len()), exposed(&volume));
    }

    // A hole in Base alone cuts the mesh, though Texture is painted there.
    let mut cut = sprite.clone();
    paint(
        &mut cut,
        ROOT_KEY,
        BASE,
        0,
        Face::Front,
        |u, v| u < 2 && v < 2,
        CLEAR,
    );
    let cut_obj = parse_obj(&export(&cut, SurfaceExport::default()));
    let full_obj = parse_obj(&flat);
    assert!(cut_obj.faces.len() != full_obj.faces.len());

    // Objects: one per composited object, named with underscores, at its world centre, y up.
    let mut doc = open_doc(&sprite);
    let (arm, _) = doc
        .new_surface_object(&NewObject {
            name: "Arm Left".to_owned(),
            block: Some(BlockSpec {
                size: MODEL,
                origin: [0, 0, 0],
                frame: 0,
                color: [10, 20, 30, 255],
            }),
        })
        .unwrap();
    let (hidden, _) = doc
        .new_surface_object(&NewObject {
            name: "Empty One".to_owned(),
            block: None,
        })
        .unwrap();
    let mut grouped = doc.sprite().clone();
    set_meta(&mut grouped, &arm, |meta| meta.offset = [1, 2, 1]);
    let canvas = (grouped.width, grouped.height);
    let bundle = export_surface_obj(
        &grouped,
        &folder.join("scene.obj"),
        &SurfaceExport::default(),
    )
    .unwrap();
    let obj = parse_obj(&bundle.obj);
    assert!(obj.header.contains(&"mtllib scene.mtl".to_owned()));
    assert!(bundle.mtl.ends_with("map_Kd scene.png\n"));
    assert_eq!(bundle.png, encode_frame_bytes(&grouped, 0, "png").unwrap());
    let listed: Vec<&str> = obj.objects.iter().map(|(name, _)| name.as_str()).collect();
    // The empty object is not composited.
    assert_eq!(listed, ["Object_1", "Arm_Left"]);
    assert!(!hidden.is_empty());
    let scene = surface_scene(&grouped, 0, true);
    let centres = [
        [0.0, 0.0, 0.0],
        [-3.0 + 1.0 + 3.0, -(2.0 - 2.0 - 2.0), -1.0 + 1.0 + 1.0],
    ];
    for (((_, range), source), centre) in obj.objects.iter().zip(&scene).zip(centres) {
        let (lo, hi) = bounds(&obj, range.clone());
        let expected_lo = [0, 1, 2].map(|a| centre[a] - half[a]);
        let expected_hi = [0, 1, 2].map(|a| centre[a] + half[a]);
        assert!(
            near(lo, expected_lo) && near(hi, expected_hi),
            "{lo:?} {hi:?}"
        );
        let volume = carve(
            &LinkedSamples::new(&source.samples, [false; 3]),
            PIVOT_CENTER,
        );
        assert_eq!(faces_by_side(&obj, range.clone()), exposed(&volume));
        check_uvs(&obj, range.clone(), source.rects, canvas);
    }
    assert!(scene[1].rects != scene[0].rects);
    let objects = resolve_objects(&grouped);
    let listed: Vec<(String, String, i32)> = scene
        .iter()
        .map(|source| (source.key.clone(), source.name.clone(), source.priority))
        .collect();
    let expected: Vec<(String, String, i32)> = objects
        .iter()
        .filter(|object| object.key != hidden)
        .map(|object| {
            (
                object.key.clone(),
                object.name.clone(),
                object.priority as i32,
            )
        })
        .collect();
    assert_eq!(listed, expected);
    assert!(expected.iter().any(|(_, _, priority)| *priority > 0));
    // Groups are listed by stored order after the root, so the order tie-break only shows
    // against the root: an object with an earlier (negative) order and the root's volume is
    // behind it.
    let mut doc = open_doc(&sprite);
    let (early, _) = doc
        .new_surface_object(&NewObject {
            name: "Early".to_owned(),
            block: Some(BlockSpec {
                size: MODEL,
                origin: [0, 0, 0],
                frame: 0,
                color: [10, 20, 30, 255],
            }),
        })
        .unwrap();
    let mut reordered = doc.sprite().clone();
    let priorities = |sprite: &Sprite| -> Vec<(String, u64, usize)> {
        resolve_objects(sprite)
            .into_iter()
            .map(|object| (object.key, object.volume, object.priority))
            .collect()
    };
    assert_eq!(
        priorities(&reordered),
        [(ROOT_KEY.to_owned(), 48, 0), (early.clone(), 48, 1)]
    );
    set_meta(&mut reordered, &early, |meta| meta.order = -1);
    assert_eq!(
        priorities(&reordered),
        [(ROOT_KEY.to_owned(), 48, 1), (early, 48, 0)]
    );
    // The indices run on across objects.
    let (_, second) = &obj.objects[1];
    assert_eq!(
        obj.faces[second.start].0[0],
        (4 * second.start, 4 * second.start)
    );
    assert_eq!(obj.faces[second.start].1, second.start);

    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn surface_export_failure_preserves_existing_bundle() {
    let folder = scratch("failure");
    let path = folder.join("model.obj");
    let paths = [
        folder.join("model.obj"),
        folder.join("model.mtl"),
        folder.join("model.png"),
    ];
    let paths = [paths[0].as_path(), paths[1].as_path(), paths[2].as_path()];
    let first = model(1);
    export_surface_obj(&first, &path, &SurfaceExport::default()).unwrap();
    let before = read_bundle(&paths);

    let mut second = first.clone();
    paint(
        &mut second,
        ROOT_KEY,
        BASE,
        0,
        Face::Front,
        |u, v| u < 2 && v < 2,
        CLEAR,
    );
    paint(
        &mut second,
        ROOT_KEY,
        TEXTURE,
        0,
        Face::Top,
        |_, _| true,
        [9, 9, 9, 255],
    );
    let next = surface_obj_bundle(&second, &path, &SurfaceExport::default()).unwrap();
    let after = [
        next.obj.as_bytes().to_vec(),
        next.mtl.as_bytes().to_vec(),
        next.png.clone(),
    ];
    assert!(after[0] != before[0] && after[2] != before[2]);

    // The journal, three backups and three replacements, then the commit: a failure before the
    // commit leaves the earlier bundle whole and nothing else.
    for step in 0..8 {
        assert!(
            save_bundle_failing_at(&next.files(), step).is_err(),
            "step {step}"
        );
        assert!(
            read_bundle(&paths) == before,
            "step {step} kept the earlier bundle"
        );
        assert_eq!(
            listing(&folder),
            ["model.mtl", "model.obj", "model.png"],
            "step {step}"
        );
        assert!(!recover_bundle(&paths).unwrap());
    }
    // A failure after the commit keeps the new bundle; the next export clears what is left.
    save_bundle_failing_at(&next.files(), 8).unwrap();
    assert!(read_bundle(&paths) == after);
    export_surface_obj(&second, &path, &SurfaceExport::default()).unwrap();
    assert!(read_bundle(&paths) == after);
    assert_eq!(listing(&folder), ["model.mtl", "model.obj", "model.png"]);

    // A bundle that cannot be written leaves no partial files behind.
    let blocked = folder.join("blocked");
    std::fs::create_dir_all(blocked.join("model.png")).unwrap();
    assert!(export_surface_obj(&first, &blocked.join("model"), &SurfaceExport::default()).is_err());
    assert_eq!(listing(&blocked), ["model.png"]);
    assert!(blocked.join("model.png").is_dir());

    std::fs::remove_dir_all(&folder).unwrap();
}
