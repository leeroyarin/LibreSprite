// SPDX-License-Identifier: GPL-2.0-only

use pixelee_model3d::glb::issue::{self, ModelIssue, warning};
use pixelee_model3d::glb::texture::{Image, fit};
use pixelee_model3d::glb::{Model, PosedPrimitive, Timing};
use serde_json::{Value, json};

/// Builds GLB files: glTF JSON plus one binary buffer.
struct Glb {
    doc: Value,
    bin: Vec<u8>,
}

fn components(kind: &str) -> usize {
    match kind {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        _ => 16,
    }
}

impl Glb {
    fn new() -> Self {
        Self {
            doc: json!({"asset": {"version": "2.0"}}),
            bin: Vec::new(),
        }
    }

    fn push(&mut self, key: &str, item: Value) -> usize {
        let list = self
            .doc
            .as_object_mut()
            .unwrap()
            .entry(key)
            .or_insert_with(|| json!([]));
        let list = list.as_array_mut().unwrap();
        list.push(item);
        list.len() - 1
    }

    fn view(&mut self, bytes: &[u8]) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        self.push(
            "bufferViews",
            json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()}),
        )
    }

    fn floats(&mut self, values: &[f32], kind: &str) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes);
        let count = values.len() / components(kind);
        self.push(
            "accessors",
            json!({"bufferView": view, "componentType": 5126, "type": kind, "count": count}),
        )
    }

    fn shorts(&mut self, values: &[u16], kind: &str) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes);
        let count = values.len() / components(kind);
        self.push(
            "accessors",
            json!({"bufferView": view, "componentType": 5123, "type": kind, "count": count}),
        )
    }

    fn primitive(&mut self) -> &mut Value {
        &mut self.doc["meshes"][0]["primitives"][0]
    }

    fn bytes(&self) -> Vec<u8> {
        let mut doc = self.doc.clone();
        let mut bin = self.bin.clone();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        if !bin.is_empty() && doc.get("buffers").is_none() {
            doc["buffers"] = json!([{"byteLength": bin.len()}]);
        }
        let mut text = serde_json::to_vec(&doc).unwrap();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        container(&text, &bin)
    }
}

fn container(text: &[u8], bin: &[u8]) -> Vec<u8> {
    let mut total = 12 + 8 + text.len();
    if !bin.is_empty() {
        total += 8 + bin.len();
    }
    let mut out = Vec::with_capacity(total);
    for word in [
        0x4654_6c67u32,
        2,
        total as u32,
        text.len() as u32,
        0x4e4f_534a,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(text);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004e_4942u32.to_le_bytes());
        out.extend_from_slice(bin);
    }
    out
}

/// One triangle in one mesh on one node.
fn triangle() -> Glb {
    let mut g = Glb::new();
    let positions = g.floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0], "VEC3");
    g.push(
        "meshes",
        json!({"primitives": [{"attributes": {"POSITION": positions}}]}),
    );
    g.push("nodes", json!({"mesh": 0}));
    g.doc["scenes"] = json!([{"nodes": [0]}]);
    g.doc["scene"] = json!(0);
    g
}

fn load(g: &Glb) -> Model {
    match Model::load(&g.bytes()) {
        Ok(model) => model,
        Err(e) => panic!("rejected: {e}"),
    }
}

fn rejects(bytes: &[u8]) -> ModelIssue {
    match Model::load(bytes) {
        Ok(_) => panic!("accepted"),
        Err(e) => e,
    }
}

fn reason(g: &Glb) -> &'static str {
    rejects(&g.bytes()).id
}

fn rest(model: &Model) -> Vec<PosedPrimitive> {
    model.pose(None, 0.0).unwrap()
}

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4)
}

fn translation(model: &Model, clip: usize, seconds: f32, node: usize) -> [f32; 3] {
    let m = model.world_matrices(Some(clip), seconds)[node];
    [m[12], m[13], m[14]]
}

fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    png_typed(width, height, png::ColorType::Rgba, rgba)
}

fn png_typed(width: u32, height: u32, color: png::ColorType, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(data).unwrap();
    }
    out
}

fn jpeg(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let pixels: Vec<u8> = (0..width * height).flat_map(|_| rgb).collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 100)
        .encode(&pixels, width, height, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

/// Gives the triangle a base color texture made from `image` and UVs in TEXCOORD_0.
fn textured(image: &[u8]) -> Glb {
    let mut g = triangle();
    let uvs = g.floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0], "VEC2");
    let view = g.view(image);
    g.push(
        "images",
        json!({"bufferView": view, "mimeType": "image/png"}),
    );
    g.push("textures", json!({"source": 0}));
    g.push(
        "materials",
        json!({"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}),
    );
    g.primitive()["material"] = json!(0);
    g.primitive()["attributes"]["TEXCOORD_0"] = json!(uvs);
    g
}

#[test]
fn model_glb_accepts_only_supported_containers() {
    let model = load(&triangle());
    assert!(model.warnings().is_empty());
    assert_eq!(model.primitives()[0].indices, [0, 1, 2]);
    assert_eq!(model.bytes(), &triangle().bytes()[..]);

    let good = triangle().bytes();
    assert_eq!(rejects(&good[..19]).id, issue::FILE_SIZE);
    assert_eq!(rejects(&vec![0; 32 * 1024 * 1024 + 1]).id, issue::FILE_SIZE);
    let mut bad = good.clone();
    bad[0] = b'x';
    assert_eq!(rejects(&bad).id, issue::INCOMPLETE);
    let mut bad = good.clone();
    bad[4] = 1;
    assert_eq!(rejects(&bad).id, issue::INCOMPLETE);
    let mut bad = good.clone();
    bad.push(0);
    assert_eq!(rejects(&bad).id, issue::INCOMPLETE, "length field differs");
    let mut truncated = good[..good.len() - 4].to_vec();
    let length = truncated.len() as u32;
    truncated[8..12].copy_from_slice(&length.to_le_bytes());
    assert_eq!(
        rejects(&truncated).id,
        issue::INCOMPLETE,
        "binary chunk ends early"
    );
    let text = br#"{"asset":{"version":"2.0"}}"#;
    assert_eq!(
        rejects(&container(text, &[])).id,
        issue::INCOMPLETE,
        "JSON chunk is not padded"
    );
    assert_eq!(rejects(&container(b"{oops   ", &[])).id, issue::PARSE);
    assert_eq!(
        rejects(&container(br#"{"asset":{"version":"1.0"}} "#, &[])).id,
        issue::PARSE
    );

    let mut g = triangle();
    g.doc["extensionsRequired"] = json!(["KHR_texture_transform", "KHR_materials_unlit"]);
    load(&g);
    g.doc["extensionsRequired"] = json!(["KHR_materials_unlit", "KHR_draco_mesh_compression"]);
    let e = rejects(&g.bytes());
    assert_eq!(e.id, issue::REQUIRED_EXTENSION);
    assert_eq!(e.detail, "KHR_draco_mesh_compression");
    assert!(e.to_string().ends_with(": KHR_draco_mesh_compression"));

    let mut g = triangle();
    g.doc["buffers"] = json!([{"byteLength": 36}, {"byteLength": 4}]);
    assert_eq!(reason(&g), issue::BUFFER_COUNT);
    g.doc["buffers"] = json!([{"byteLength": 36, "uri": "mesh.bin"}]);
    assert_eq!(reason(&g), issue::EXTERNAL_BUFFER);
    g.doc["buffers"] = json!([{"byteLength": 40}]);
    assert_eq!(
        reason(&g),
        issue::EXTERNAL_BUFFER,
        "buffer longer than the chunk"
    );
    g.doc["buffers"] = json!([{"byteLength": 32}]);
    assert_eq!(
        reason(&g),
        issue::EXTERNAL_BUFFER,
        "more than 3 bytes of padding"
    );
    let mut g = triangle();
    g.doc["bufferViews"][0]["extensions"] = json!({"EXT_meshopt_compression": {}});
    assert_eq!(reason(&g), issue::BUFFER_VIEW);
    let mut g = triangle();
    g.doc["bufferViews"][0]["byteLength"] = json!(40);
    assert_eq!(reason(&g), issue::BUFFER_VIEW, "view past the buffer");
    let mut g = triangle();
    g.push("images", json!({"uri": "skin.png"}));
    assert_eq!(reason(&g), issue::EXTERNAL_IMAGE);
    let mut g = textured(&png(1, 1, &[0; 4]));
    g.doc["images"][0]["uri"] = json!("skin.png");
    assert_eq!(reason(&g), issue::EXTERNAL_IMAGE, "a view and a URI");

    let mut g = triangle();
    g.primitive()["extensions"] = json!({"KHR_draco_mesh_compression": {}});
    assert_eq!(reason(&g), issue::GEOMETRY);
    let mut g = triangle();
    g.primitive()["mode"] = json!(1);
    assert_eq!(reason(&g), issue::GEOMETRY, "lines");
    let mut g = triangle();
    g.primitive()["mode"] = json!(4);
    load(&g);

    let mut g = triangle();
    g.doc["nodes"][0]["mesh"] = json!(3);
    assert_eq!(reason(&g), issue::VALIDATION);
    let mut g = triangle();
    g.doc["accessors"][0]["count"] = json!(4);
    assert_eq!(reason(&g), issue::ACCESSOR_SPAN);
    let mut g = triangle();
    g.doc["accessors"][0]["byteOffset"] = json!(2);
    assert_eq!(reason(&g), issue::ACCESSOR, "misaligned");
    let mut g = triangle();
    g.doc["accessors"][0]["bufferView"] = json!(7);
    assert_eq!(reason(&g), issue::ACCESSOR);
    let mut g = triangle();
    g.doc["accessors"][0]["type"] = json!("VEC2");
    assert_eq!(reason(&g), issue::VALIDATION, "positions must be VEC3");
    let mut g = triangle();
    g.doc["accessors"][0]["componentType"] = json!(5124);
    assert_eq!(reason(&g), issue::ACCESSOR_SIZE);
    let mut g = triangle();
    g.doc["accessors"][0]["count"] = json!(1_500_001);
    assert_eq!(reason(&g), issue::ACCESSOR_SIZE);
}

#[test]
fn model_glb_bounds_geometry_and_allocation() {
    let mut g = triangle();
    g.doc["nodes"] = json!([]);
    g.doc.as_object_mut().unwrap().remove("scenes");
    g.doc.as_object_mut().unwrap().remove("scene");
    assert_eq!(reason(&g), issue::NODE_COUNT);
    let mut nodes = vec![json!({}); 8192];
    nodes[0] = json!({"mesh": 0});
    g.doc["nodes"] = json!(nodes);
    let model = load(&g);
    assert_eq!(model.instances().len(), 1, "scene falls back to the roots");
    nodes.push(json!({}));
    g.doc["nodes"] = json!(nodes);
    assert_eq!(reason(&g), issue::NODE_COUNT);

    // One mesh placed twice counts its triangles twice.
    for (triangles, ok) in [(250_000usize, true), (250_001, false)] {
        let mut g = triangle();
        let indices = g.shorts(&vec![0; triangles * 3], "SCALAR");
        g.primitive()["indices"] = json!(indices);
        g.doc["nodes"] = json!([{"mesh": 0}, {"mesh": 0}]);
        g.doc["scenes"] = json!([{"nodes": [0, 1]}]);
        if ok {
            assert_eq!(load(&g).instances().len(), 2);
        } else {
            assert_eq!(reason(&g), issue::TRIANGLE_LIMIT);
        }
    }

    // Two meshes over one shared view hold 1 500 006 vertices together.
    let mut g = triangle();
    let vertices = 750_003usize;
    let view = g.view(&vec![0; vertices * 12]);
    for _ in 0..2 {
        let accessor = g.push(
            "accessors",
            json!({"bufferView": view, "componentType": 5126, "type": "VEC3", "count": vertices}),
        );
        g.push(
            "meshes",
            json!({"primitives": [{"attributes": {"POSITION": accessor}}]}),
        );
    }
    g.doc["nodes"] = json!([{"mesh": 1}, {"mesh": 2}]);
    g.doc["scenes"] = json!([{"nodes": [0, 1]}]);
    assert_eq!(reason(&g), issue::VERTEX_LIMIT);

    let mut g = triangle();
    g.doc["skins"] = json!([{"joints": vec![0; 16_384]}]);
    assert_eq!(load(&g).skins()[0].joints.len(), 16_384);
    g.doc["skins"] = json!([{"joints": vec![0; 8192]}, {"joints": vec![0; 8193]}]);
    assert_eq!(reason(&g), issue::JOINT_LIMIT);

    let mut g = triangle();
    g.doc["nodes"] = json!([{}]);
    assert_eq!(reason(&g), issue::NO_MESHES);
    let mut g = triangle();
    g.doc["nodes"] = json!([{"mesh": 0, "children": [1]}, {"children": [0]}]);
    assert_eq!(reason(&g), issue::NODE_HIERARCHY, "cycle");
    g.doc["nodes"] = json!([{"mesh": 0, "children": [1]}, {}, {"children": [1]}]);
    assert_eq!(reason(&g), issue::NODE_HIERARCHY, "two parents");
    g.doc["nodes"] = json!([{"mesh": 0, "children": [1]}, {}]);
    g.doc["scenes"] = json!([{"nodes": [0, 1]}]);
    assert_eq!(reason(&g), issue::SCENE_HIERARCHY, "scene lists a child");
    g.doc["scenes"] = json!([{"nodes": [0, 0]}]);
    assert_eq!(
        reason(&g),
        issue::SCENE_HIERARCHY,
        "scene lists a node twice"
    );
    g.doc["scenes"] = json!([{"nodes": [0]}]);
    // Nodes 3 and 4 each have two parents, and nodes 5 and 6 form a loop no root reaches.
    g.doc["nodes"] = json!([
        {"mesh": 0, "children": [1, 2]},
        {"children": [3, 4]},
        {"children": [3, 4]},
        {},
        {},
        {"children": [6]},
        {"children": [5]}
    ]);
    assert_eq!(reason(&g), issue::NODE_HIERARCHY, "shared children");
    g.doc["nodes"] = json!([{"mesh": 0}, {"children": [1]}]);
    assert_eq!(
        reason(&g),
        issue::NODE_HIERARCHY,
        "a node that is its own child"
    );
    g.doc["nodes"] = json!([{"mesh": 0, "children": [1]}, {}]);
    g.doc.as_object_mut().unwrap().remove("scene");
    g.doc["scenes"] = json!([{"nodes": [0]}, {"nodes": []}]);
    load(&g);
    g.doc["scene"] = json!(0);
    g.doc["scenes"] = json!([{"nodes": []}, {"nodes": [0]}]);
    assert_eq!(reason(&g), issue::NO_MESHES, "scene 0 is used");
    g.doc["scene"] = json!(1);
    load(&g);

    let mut g = triangle();
    g.primitive()["attributes"] = json!({});
    assert_eq!(reason(&g), issue::VERTEX_LIMIT, "no positions");
    let mut g = triangle();
    let normals = g.floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0], "VEC3");
    g.primitive()["attributes"]["NORMAL"] = json!(normals);
    assert_eq!(reason(&g), issue::ATTRIBUTE_LENGTHS);
    let mut g = triangle();
    let indices = g.shorts(&[0, 1, 3], "SCALAR");
    g.primitive()["indices"] = json!(indices);
    assert_eq!(reason(&g), issue::INDEX_RANGE);
    let mut g = triangle();
    let indices = g.shorts(&[0, 1, 2, 0], "SCALAR");
    g.primitive()["indices"] = json!(indices);
    assert_eq!(reason(&g), issue::TRIANGLE_LIST);
    let mut g = Glb::new();
    let positions = g.floats(&[0.0; 12], "VEC3");
    g.push(
        "meshes",
        json!({"primitives": [{"attributes": {"POSITION": positions}}]}),
    );
    g.push("nodes", json!({"mesh": 0}));
    assert_eq!(
        reason(&g),
        issue::TRIANGLE_LIST,
        "four vertices without indices"
    );

    // Cancel is checked once per mesh, once per animation and once per placed instance.
    let g = animated(&[0.0, 1.0], &[0.0; 6], "translation", "LINEAR");
    let calls = std::cell::Cell::new(0);
    let count = || {
        calls.set(calls.get() + 1);
        false
    };
    Model::load_cancellable(&g.bytes(), &count).unwrap();
    assert_eq!(calls.get(), 3);
    for stop in 1..=3 {
        let calls = std::cell::Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() == stop
        };
        let e = Model::load_cancellable(&g.bytes(), &cancel).unwrap_err();
        assert_eq!(e.id, issue::CANCELED);
    }

    let mut g = triangle();
    g.doc["nodes"][0]["translation"] = json!([9e14, 0.0, 0.0]);
    load(&g);
    g.doc["nodes"][0]["translation"] = json!([2e15, 0.0, 0.0]);
    assert_eq!(reason(&g), issue::COORDINATES);
    g.doc["nodes"][0]["translation"] = json!([1e300, 0.0, 0.0]);
    assert_eq!(reason(&g), issue::VALIDATION, "too large for f32");

    // Bounds follow the node transforms of the rest pose.
    let mut g = triangle();
    g.doc["nodes"] = json!([{"children": [1], "translation": [10.0, 0.0, 0.0]}, {"mesh": 0, "scale": [2.0, 3.0, 1.0]}]);
    g.doc["scenes"] = json!([{"nodes": [0]}]);
    let mut model = load(&g);
    assert_eq!(model.bounds().min, [10.0, 0.0, 0.0]);
    assert_eq!(model.bounds().max, [12.0, 3.0, 0.0]);

    assert_eq!(
        Model::load_cancellable(&g.bytes(), &|| true)
            .unwrap_err()
            .id,
        issue::CANCELED
    );
    assert_eq!(
        load(&g)
            .pose_cancellable(None, 0.0, &|| true)
            .unwrap_err()
            .id,
        issue::CANCELED
    );

    // A rejected reload keeps the model that was loaded before.
    let before = model.clone();
    let mut bad = g.bytes();
    bad[0] = 0;
    assert_eq!(model.reload(&bad).unwrap_err().id, issue::INCOMPLETE);
    assert!(model == before);
    model.reload(&triangle().bytes()).unwrap();
    assert_eq!(model.bounds().max, [1.0, 1.0, 0.0]);
}

#[test]
fn model_textures_and_sparse_accessors_decode_safely() {
    let pixels = [255, 0, 0, 255, 0, 0, 255, 128];
    let mut g = textured(&png(2, 1, &pixels));
    let uv1 = g.floats(&[0.5; 6], "VEC2");
    g.primitive()["attributes"]["TEXCOORD_1"] = json!(uv1);
    g.push("samplers", json!({"wrapS": 33071, "wrapT": 33648}));
    g.doc["textures"][0]["sampler"] = json!(0);
    g.doc["materials"][0]["extensions"] = json!({"KHR_materials_unlit": {}});
    g.doc["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"] = json!([2.0, 0.5, -1.0, 1.0]);
    g.doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] = json!({"KHR_texture_transform": {"offset": [0.25, 0.5], "scale": [2.0, 3.0], "rotation": 1.5, "texCoord": 1}});
    let model = load(&g);
    assert!(model.warnings().is_empty());
    let primitive = &model.primitives()[0];
    let material = &primitive.material;
    assert!(material.unlit);
    assert_eq!(material.base_color, [1.0, 0.5, 0.0, 1.0]);
    let texture = material.texture.as_ref().unwrap();
    assert_eq!((texture.wrap_s, texture.wrap_t), (33071, 33648));
    assert_eq!(texture.tex_coord, 1);
    assert_eq!(texture.offset, [0.25, 0.5]);
    assert_eq!(texture.scale, [2.0, 3.0]);
    assert_eq!(texture.rotation, 1.5);
    assert_eq!((texture.image.width, texture.image.height), (2, 1));
    assert_eq!(texture.image.rgba, pixels);
    assert_eq!(
        primitive.uvs,
        [[0.5, 0.5]; 3],
        "the transform picks TEXCOORD_1"
    );

    let gray = png_typed(2, 1, png::ColorType::Grayscale, &[10, 200]);
    let model = load(&textured(&gray));
    let image = &model.primitives()[0]
        .material
        .texture
        .as_ref()
        .unwrap()
        .image;
    assert_eq!(image.rgba, [10, 10, 10, 255, 200, 200, 200, 255]);
    let gray_alpha = png_typed(1, 1, png::ColorType::GrayscaleAlpha, &[10, 99]);
    let model = load(&textured(&gray_alpha));
    let image = &model.primitives()[0]
        .material
        .texture
        .as_ref()
        .unwrap()
        .image;
    assert_eq!(image.rgba, [10, 10, 10, 99]);
    let rgb = png_typed(1, 1, png::ColorType::Rgb, &[1, 2, 3]);
    let model = load(&textured(&rgb));
    let image = &model.primitives()[0]
        .material
        .texture
        .as_ref()
        .unwrap()
        .image;
    assert_eq!(image.rgba, [1, 2, 3, 255]);
    let mut g = textured(&png(1, 1, &[0; 4]));
    g.doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
        json!({"KHR_texture_transform": {"scale": [1e39, 1.0]}});
    assert_eq!(reason(&g), issue::MATERIAL, "too large for f32");

    let model = load(&textured(&png(1, 1, &[1, 2, 3, 4])));
    let texture = model.primitives()[0].material.texture.as_ref().unwrap();
    assert_eq!((texture.wrap_s, texture.wrap_t), (10497, 10497));
    assert!(!model.primitives()[0].material.unlit);

    let model = load(&textured(&jpeg(8, 8, [200, 40, 90])));
    let image = &model.primitives()[0]
        .material
        .texture
        .as_ref()
        .unwrap()
        .image;
    assert_eq!((image.width, image.height), (8, 8));
    let first = &image.rgba[..4];
    assert!(
        first[0].abs_diff(200) <= 3 && first[1].abs_diff(40) <= 3 && first[2].abs_diff(90) <= 3
    );
    assert_eq!(first[3], 255);

    assert_eq!(
        reason(&textured(b"GIF89a\x01\x00\x01\x00")),
        issue::TEXTURE_FORMAT
    );
    assert_eq!(reason(&textured(b"\x89PNG\r\n\x1a\nbroken")), issue::PNG);
    assert_eq!(
        reason(&textured(&[0xff, 0xd8, 0xff, 0x00, 1, 2])),
        issue::JPEG
    );
    assert_eq!(
        reason(&textured(&png(4097, 1, &vec![0; 4097 * 4]))),
        issue::TEXTURE_SIZE
    );
    load(&textured(&png(4096, 1, &vec![0; 4096 * 4])));
    let mut g = textured(&png(1, 1, &[0; 4]));
    g.primitive()["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("TEXCOORD_0");
    assert_eq!(reason(&g), issue::MISSING_UV);
    let mut g = textured(&png(1, 1, &[0; 4]));
    g.doc["textures"][0]
        .as_object_mut()
        .unwrap()
        .remove("source");
    assert_eq!(reason(&g), issue::TEXTURE);
    let mut g = textured(&png(1, 1, &[0; 4]));
    g.doc["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"] = json!([1.0, 1.0]);
    assert_eq!(reason(&g), issue::BASE_COLOR);
    let mut g = textured(&png(1, 1, &[0; 4]));
    g.doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] =
        json!({"KHR_texture_transform": {"scale": [1.0, "x"]}});
    assert_eq!(reason(&g), issue::MATERIAL);

    // Three 16 × 16 textures share the budget; over it, each is scaled down to fit its share.
    let mut g = textured(&png(16, 16, &[255; 16 * 16 * 4]));
    for _ in 0..2 {
        let image = g.push(
            "images",
            json!({"bufferView": g.doc["images"][0]["bufferView"]}),
        );
        let texture = g.push("textures", json!({"source": image}));
        let material = g.push(
            "materials",
            json!({"pbrMetallicRoughness": {"baseColorTexture": {"index": texture}}}),
        );
        let mut primitive = g.primitive().clone();
        primitive["material"] = json!(material);
        g.doc["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .push(primitive);
    }
    let with_budget = |budget| Model::load_with_budget(&g.bytes(), budget, &|| false);
    assert!(with_budget(3 * 1024).unwrap().warnings().is_empty());
    let model = with_budget(1536).unwrap();
    assert_eq!(model.warnings(), [warning::TEXTURES_REDUCED]);
    let sides: Vec<(u32, u32)> = model
        .primitives()
        .iter()
        .map(|p| {
            let image = &p.material.texture.as_ref().unwrap().image;
            assert!(image.rgba.iter().all(|&b| b == 255));
            (image.width, image.height)
        })
        .collect();
    assert_eq!(
        sides,
        [(11, 11); 3],
        "each share is a third of what is left"
    );
    assert_eq!(with_budget(8).unwrap_err().id, issue::TEXTURE_BUDGET);
    let model = with_budget(12).unwrap();
    let sides: Vec<u32> = model
        .primitives()
        .iter()
        .map(|p| p.material.texture.as_ref().unwrap().image.width)
        .collect();
    assert_eq!(sides, [1, 1, 1], "a 4-byte share still holds one pixel");
    assert_eq!(
        pixelee_model3d::glb::texture::BUDGET_BYTES,
        128 * 1024 * 1024
    );

    // A texture used by two materials is decoded once and counted once.
    let mut g = textured(&png(16, 16, &[255; 16 * 16 * 4]));
    g.push(
        "materials",
        json!({"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}),
    );
    let mut primitive = g.primitive().clone();
    primitive["material"] = json!(1);
    g.doc["meshes"][0]["primitives"]
        .as_array_mut()
        .unwrap()
        .push(primitive);
    let model = Model::load_with_budget(&g.bytes(), 1024, &|| false).unwrap();
    assert!(model.warnings().is_empty());
    let [a, b] = [0, 1].map(|i| {
        model.primitives()[i]
            .material
            .texture
            .clone()
            .unwrap()
            .image
    });
    assert!(std::sync::Arc::ptr_eq(&a, &b));

    // Downscaling is premultiplied, so a clear neighbour does not bleed its color.
    let small = fit(
        Image {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 0],
        },
        4,
    );
    assert_eq!((small.width, small.height), (1, 1));
    assert_eq!(small.rgba, [255, 0, 0, 128]);
    let fits = Image {
        width: 2,
        height: 1,
        rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
    };
    assert_eq!(
        fit(fits.clone(), 100),
        fits,
        "an image within the limit is kept"
    );

    // A strided base view and tightly packed sparse values.
    let mut g = triangle();
    let mut strided = Vec::new();
    for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        strided.extend(v.iter().flat_map(|x| x.to_le_bytes()));
        strided.extend(9.0f32.to_le_bytes());
    }
    let base = g.view(&strided);
    g.doc["bufferViews"][base]["byteStride"] = json!(16);
    let plain = g.push(
        "accessors",
        json!({"bufferView": base, "componentType": 5126, "type": "VEC3", "count": 3}),
    );
    g.primitive()["attributes"]["POSITION"] = json!(plain);
    assert_eq!(
        load(&g).primitives()[0].positions,
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        "strided reads skip the padding"
    );
    let indices = g.view(&[1, 2]);
    let values: Vec<u8> = [5.0f32, 5.0, 5.0, 7.0, 7.0, 7.0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let values = g.view(&values);
    // The values view claims a stride, but sparse values are always packed.
    g.doc["bufferViews"][values]["byteStride"] = json!(16);
    let sparse = json!({"count": 2, "indices": {"bufferView": indices, "componentType": 5121}, "values": {"bufferView": values}});
    let accessor = g.push(
        "accessors",
        json!({"bufferView": base, "componentType": 5126, "type": "VEC3", "count": 3, "sparse": sparse}),
    );
    g.primitive()["attributes"]["POSITION"] = json!(accessor);
    let model = load(&g);
    assert_eq!(
        model.primitives()[0].positions,
        [[0.0, 0.0, 0.0], [5.0, 5.0, 5.0], [7.0, 7.0, 7.0]]
    );
    g.doc["accessors"][accessor]
        .as_object_mut()
        .unwrap()
        .remove("bufferView");
    let model = load(&g);
    assert_eq!(
        model.primitives()[0].positions[0],
        [0.0; 3],
        "no view reads zeros"
    );
    assert_eq!(model.primitives()[0].positions[2], [7.0; 3]);
    let mut bad = g.doc.clone();
    bad["accessors"][accessor]["sparse"]["count"] = json!(4);
    let mut b = Glb {
        doc: bad,
        bin: g.bin.clone(),
    };
    assert_eq!(reason(&b), issue::SPARSE);
    b.doc["accessors"][accessor]["sparse"]["count"] = json!(2);
    b.doc["accessors"][accessor]["sparse"]["indices"]["componentType"] = json!(5126);
    assert_eq!(reason(&b), issue::SPARSE_INDICES);
    let reversed = b.view(&[2, 1]);
    b.doc["accessors"][accessor]["sparse"]["indices"] =
        json!({"bufferView": reversed, "componentType": 5121});
    assert_eq!(reason(&b), issue::SPARSE_INDICES, "indices must increase");
    let past = b.view(&[1, 3]);
    b.doc["accessors"][accessor]["sparse"]["indices"]["bufferView"] = json!(past);
    assert_eq!(reason(&b), issue::SPARSE_INDICES, "index past the count");

    // Normalized integers and non-finite floats.
    let mut g = textured(&png(1, 1, &[0; 4]));
    let view = g.view(&[255, 0, 0, 255, 128, 128]);
    let uvs = g.push(
        "accessors",
        json!({"bufferView": view, "componentType": 5121, "normalized": true, "type": "VEC2", "count": 3}),
    );
    g.primitive()["attributes"]["TEXCOORD_0"] = json!(uvs);
    let model = load(&g);
    let uv = &model.primitives()[0].uvs;
    assert_eq!(uv[0], [1.0, 0.0]);
    assert!((uv[2][0] - 128.0 / 255.0).abs() < 1e-6);
    let mut g = Glb::new();
    let positions = g.floats(&[0.0, 0.0, 0.0, f32::NAN, 0.0, 0.0, 0.0, 1.0, 0.0], "VEC3");
    g.push(
        "meshes",
        json!({"primitives": [{"attributes": {"POSITION": positions}}]}),
    );
    g.push("nodes", json!({"mesh": 0}));
    assert_eq!(reason(&g), issue::NON_FINITE);
}

/// The triangle skinned to joints on nodes 1 and 2; node 2 moves 3 along x in one second.
fn skinned(joints: [u16; 4], weights: [f32; 4]) -> Glb {
    let mut g = triangle();
    let j = g.shorts(&[joints; 3].concat(), "VEC4");
    let w = g.floats(&[weights; 3].concat(), "VEC4");
    g.primitive()["attributes"]["JOINTS_0"] = json!(j);
    g.primitive()["attributes"]["WEIGHTS_0"] = json!(w);
    g.doc["nodes"] = json!([{"mesh": 0, "skin": 0, "translation": [10.0, 0.0, 0.0]}, {}, {}]);
    g.doc["scenes"] = json!([{"nodes": [0, 1, 2]}]);
    g.doc["skins"] = json!([{"joints": [1, 2]}]);
    let times = g.floats(&[0.0, 1.0], "SCALAR");
    let moves = g.floats(&[0.0, 0.0, 0.0, 3.0, 0.0, 0.0], "VEC3");
    g.push(
        "animations",
        json!({"samplers": [{"input": times, "output": moves}], "channels": [{"sampler": 0, "target": {"node": 2, "path": "translation"}}]}),
    );
    g
}

#[test]
fn model_glb_reports_nonfatal_capability_limits() {
    let model = load(&skinned([0, 1, 0, 0], [0.5, 0.25, 0.0, 0.0]));
    assert!(model.warnings().is_empty(), "a clean model has no warnings");
    let weights = model.primitives()[0].weights[0];
    assert!((weights[0] - 2.0 / 3.0).abs() < 1e-6 && (weights[1] - 1.0 / 3.0).abs() < 1e-6);
    assert!(
        near(rest(&model)[0].positions[0], [0.0; 3]),
        "the node transform is ignored"
    );
    let posed = model.pose(Some(0), 1.0).unwrap();
    assert!(near(posed[0].positions[0], [1.0, 0.0, 0.0]));
    assert!(near(posed[0].positions[1], [2.0, 0.0, 0.0]));
    assert!(!posed[0].flipped);

    // Inverse bind matrices move the bind pose.
    let mut g = skinned([0, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    let mut bind = [0.0f32; 32];
    for m in 0..2 {
        for i in 0..4 {
            bind[16 * m + 5 * i] = 1.0;
        }
    }
    bind[13] = -1.0;
    let bind = g.floats(&bind, "MAT4");
    g.doc["skins"][0]["inverseBindMatrices"] = json!(bind);
    assert!(near(rest(&load(&g))[0].positions[0], [0.0, -1.0, 0.0]));
    g.doc["skins"][0]["joints"] = json!([1]);
    assert_eq!(reason(&g), issue::INVERSE_BIND);

    let g = skinned([0, 5, 0, 0], [0.5, 0.5, 0.0, 0.0]);
    assert_eq!(reason(&g), issue::MISSING_JOINT);
    load(&skinned([0, 5, 0, 0], [1.0, 0.0, 0.0, 0.0]));
    assert_eq!(
        reason(&skinned([0, 1, 0, 0], [1.5, 0.0, 0.0, 0.0])),
        issue::SKIN_WEIGHTS
    );
    assert_eq!(
        reason(&skinned([0, 1, 0, 0], [-0.1, 0.5, 0.0, 0.0])),
        issue::SKIN_WEIGHTS
    );
    let mut g = skinned([0, 1, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    let fraction = g.floats(&[0.5, 0.0, 0.0, 0.0].repeat(3), "VEC4");
    g.primitive()["attributes"]["JOINTS_0"] = json!(fraction);
    assert_eq!(
        reason(&g),
        issue::SKIN_WEIGHTS,
        "joint indices must be whole"
    );
    g.primitive()["attributes"]
        .as_object_mut()
        .unwrap()
        .remove("JOINTS_0");
    assert_eq!(reason(&g), issue::MISSING_SKIN_DATA);

    let mut g = skinned([0, 1, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    let more = g.shorts(&[0; 12], "VEC4");
    g.primitive()["attributes"]["JOINTS_1"] = json!(more);
    g.primitive()["attributes"]["WEIGHTS_1"] =
        json!(g.doc["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"]);
    let displaced = g.floats(&[0.0; 9], "VEC3");
    g.primitive()["targets"] = json!([{"POSITION": displaced}]);
    assert_eq!(
        load(&g).warnings(),
        [warning::MORPH_TARGETS, warning::FOUR_WEIGHTS]
    );

    let mut g = triangle();
    g.push(
        "materials",
        json!({"alphaMode": "BLEND", "alphaCutoff": 0.9, "doubleSided": true}),
    );
    g.primitive()["material"] = json!(0);
    let model = load(&g);
    assert_eq!(model.warnings(), [warning::BLEND]);
    let material = &model.primitives()[0].material;
    assert!(material.masked && material.double_sided);
    assert_eq!(material.cutoff, 0.5);
    g.doc["materials"][0]["alphaMode"] = json!("MASK");
    let model = load(&g);
    assert!(model.warnings().is_empty());
    assert_eq!(model.primitives()[0].material.cutoff, 0.9);
    g.doc["materials"][0]["alphaMode"] = json!("OPAQUE");
    let material = load(&g).primitives()[0].material.clone();
    assert!(!material.masked);
    assert_eq!(material.cutoff, 0.5);
    g.doc["materials"][0]["alphaMode"] = json!("ADD");
    assert_eq!(reason(&g), issue::MATERIAL);

    let mut g = skinned([0, 1, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    g.doc["animations"][0]["channels"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({"sampler": 0, "target": {"node": 0, "path": "weights"}}),
            json!({"sampler": 0, "target": {"path": "translation"}}),
        ]);
    let model = load(&g);
    assert_eq!(model.warnings(), [warning::CHANNELS]);
    assert_eq!(model.clips()[0].channels.len(), 1);

    let mut g = triangle();
    g.doc["nodes"][0]["scale"] = json!([-1.0, 1.0, 1.0]);
    let model = load(&g);
    assert!(rest(&model)[0].flipped);
    assert_eq!(model.bounds().min[0], -1.0);
    let mut g = skinned([0, 1, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    g.doc["nodes"][0]["scale"] = json!([-1.0, 1.0, 1.0]);
    assert!(
        !rest(&load(&g))[0].flipped,
        "skinned meshes keep their winding"
    );

    let mut g = triangle();
    let normals = g.floats(&[1.0, 0.0, 0.0].repeat(3), "VEC3");
    g.primitive()["attributes"]["NORMAL"] = json!(normals);
    g.doc["nodes"][0]["scale"] = json!([-1.0, 1.0, 1.0]);
    assert!(
        near(rest(&load(&g))[0].normals[0], [-1.0, 0.0, 0.0]),
        "mirrored normals"
    );

    // Normals follow the inverse transpose and come back at unit length.
    let mut g = triangle();
    let normals = g.floats(&[1.0, 1.0, 0.0].repeat(3), "VEC3");
    g.primitive()["attributes"]["NORMAL"] = json!(normals);
    g.doc["nodes"][0]["scale"] = json!([2.0, 1.0, 1.0]);
    let n = rest(&load(&g))[0].normals[0];
    let expected = [0.5f32, 1.0, 0.0];
    let length = (expected[0] * expected[0] + expected[1] * expected[1]).sqrt();
    assert!(near(n, [expected[0] / length, expected[1] / length, 0.0]));

    // Skinned normals turn with their joint.
    let mut g = skinned([0, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    let normals = g.floats(&[1.0, 0.0, 0.0].repeat(3), "VEC3");
    g.primitive()["attributes"]["NORMAL"] = json!(normals);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    g.doc["nodes"][1]["rotation"] = json!([0.0, 0.0, half, half]);
    let posed = rest(&load(&g));
    assert!(near(posed[0].normals[0], [0.0, 1.0, 0.0]));
    assert!(near(posed[0].positions[1], [0.0, 1.0, 0.0]));
}

/// The triangle with one clip that animates node 0 with `values` at `times`.
fn animated(times: &[f32], values: &[f32], path: &str, interpolation: &str) -> Glb {
    let mut g = triangle();
    let input = g.floats(times, "SCALAR");
    let kind = if path == "rotation" { "VEC4" } else { "VEC3" };
    let output = g.floats(values, kind);
    g.push(
        "animations",
        json!({"samplers": [{"input": input, "output": output, "interpolation": interpolation}], "channels": [{"sampler": 0, "target": {"node": 0, "path": path}}]}),
    );
    g
}

#[test]
fn model_animation_interpolates_and_rejects_bad_keys() {
    let keys = [0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 4.0, 0.0];
    let step = load(&animated(&[0.0, 1.0, 2.0], &keys, "translation", "STEP"));
    assert_eq!(step.clips()[0].name, "Clip 1");
    assert_eq!(step.clips()[0].duration, 2000);
    assert_eq!(translation(&step, 0, 0.5, 0), [0.0; 3]);
    assert_eq!(translation(&step, 0, 1.0, 0), [2.0, 0.0, 0.0]);
    assert_eq!(translation(&step, 0, 1.99, 0), [2.0, 0.0, 0.0]);
    let linear = load(&animated(&[0.0, 1.0, 2.0], &keys, "translation", "LINEAR"));
    assert_eq!(translation(&linear, 0, 0.5, 0), [1.0, 0.0, 0.0]);
    assert_eq!(translation(&linear, 0, 1.25, 0), [2.0, 1.0, 0.0]);
    assert_eq!(
        translation(&linear, 0, -1.0, 0),
        [0.0; 3],
        "holds before the first key"
    );
    assert_eq!(
        translation(&linear, 0, 5.0, 0),
        [2.0, 4.0, 0.0],
        "holds after the last key"
    );
    assert_eq!(
        rest(&linear)[0].positions[1],
        [1.0, 0.0, 0.0],
        "the rest pose ignores clips"
    );

    // In-tangent, value, out-tangent per key: p0 0, m0 2/s; p1 1, m1 0; dt 2 s.
    let cubic = [
        0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0,
    ];
    let model = load(&animated(&[0.0, 2.0], &cubic, "translation", "CUBICSPLINE"));
    // h00 = 0.5, h10 = 0.125, h01 = 0.5, h11 = -0.125 at u = 0.5: 0.125 × 2 × 2 + 0.5 = 1.0.
    assert!(near(translation(&model, 0, 1.0, 0), [1.0, 0.0, 0.0]));
    // u = 0.25: h10 = 0.140625, h01 = 0.15625: 0.140625 × 4 + 0.15625 = 0.71875.
    assert!(near(translation(&model, 0, 0.5, 0), [0.71875, 0.0, 0.0]));
    assert_eq!(translation(&model, 0, 2.0, 0), [1.0, 0.0, 0.0]);

    let half = std::f32::consts::FRAC_1_SQRT_2;
    let turn = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, half, half];
    let flipped = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -half, -half];
    for keys in [turn, flipped] {
        let model = load(&animated(&[0.0, 1.0], &keys, "rotation", "LINEAR"));
        for (seconds, angle) in [(0.5f32, 45.0f32), (0.25, 22.5)] {
            let m = model.world_matrices(Some(0), seconds)[0];
            let angle = angle.to_radians();
            assert!(
                (m[0] - angle.cos()).abs() < 1e-5 && (m[1] - angle.sin()).abs() < 1e-5,
                "{keys:?} at {seconds}"
            );
        }
    }
    let model = load(&animated(
        &[0.0, 1.0],
        &[0.0, 0.0, 0.0, 2.0, 2.0, 2.0],
        "scale",
        "LINEAR",
    ));
    assert_eq!(model.world_matrices(Some(0), 1.0)[0][0], 2.0);

    let mut g = animated(&[0.0, 600.0], &[0.0; 6], "translation", "LINEAR");
    g.doc["animations"][0]["name"] = json!("Walk");
    let model = load(&g);
    assert_eq!(model.clips()[0].name, "Walk");
    assert_eq!(model.clips()[0].duration, 600_000);
    let model = load(&animated(
        &[0.0, 0.0005],
        &[0.0; 6],
        "translation",
        "LINEAR",
    ));
    assert_eq!(model.clips()[0].duration, 1, "milliseconds round up");
    let g = animated(&[0.0], &[0.0; 3], "translation", "LINEAR");
    assert!(
        load(&g).clips().is_empty(),
        "a clip without length is dropped"
    );
    let mut g = animated(&[0.0, 1.0], &[0.0; 6], "translation", "LINEAR");
    g.push("animations", json!({"channels": []}));
    g.push("animations", g.doc["animations"][0].clone());
    let clips = load(&g).clips().to_vec();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[1].name, "Clip 3");

    for times in [[0.0, 600.5], [1.0, 0.5], [1.0, 1.0], [-0.5, 1.0]] {
        let g = animated(&times, &[0.0; 6], "translation", "LINEAR");
        assert_eq!(reason(&g), issue::TIMESTAMPS, "{times:?}");
    }
    let g = animated(&[0.0, f32::INFINITY], &[0.0; 6], "translation", "LINEAR");
    assert_eq!(reason(&g), issue::NON_FINITE);
    let g = animated(&[0.0, 1.0], &[0.0; 9], "translation", "LINEAR");
    assert_eq!(reason(&g), issue::KEY_COUNTS);
    let g = animated(&[0.0, 1.0], &[0.0; 6], "translation", "CUBICSPLINE");
    assert_eq!(reason(&g), issue::KEY_COUNTS);
    let g = animated(&[0.0, 1.0], &[0.0; 6], "translation", "BOUNCE");
    assert_eq!(reason(&g), issue::CHANNEL);
    let mut g = animated(&[0.0, 1.0], &[0.0; 6], "translation", "LINEAR");
    g.doc["nodes"][0]["matrix"] = json!([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
    assert_eq!(reason(&g), issue::CHANNEL, "a matrix node cannot animate");
    let mut g = animated(&[0.0, 1.0], &[0.0; 6], "translation", "LINEAR");
    g.doc["animations"][0]["channels"][0]["sampler"] = json!(4);
    assert_eq!(reason(&g), issue::CHANNEL);
    let mut g = animated(&[0.0, 1.0], &[0.0; 6], "translation", "LINEAR");
    g.doc["animations"][0]["samplers"][0]
        .as_object_mut()
        .unwrap()
        .remove("output");
    assert_eq!(reason(&g), issue::CHANNEL);

    // Three channels share 700 000 keys: 3 × (700 000 + 2 100 000) scalars is over 8 000 000.
    let mut g = triangle();
    let keys = 700_000;
    let times: Vec<f32> = (0..keys).map(|i| i as f32 / 10_000.0).collect();
    let input = g.floats(&times, "SCALAR");
    let output = g.floats(&vec![0.0; keys * 3], "VEC3");
    g.doc["nodes"] = json!([{"mesh": 0}, {}, {}]);
    g.doc["scenes"] = json!([{"nodes": [0, 1, 2]}]);
    let channels: Vec<Value> = (0..3)
        .map(|node| json!({"sampler": 0, "target": {"node": node, "path": "translation"}}))
        .collect();
    g.push(
        "animations",
        json!({"samplers": [{"input": input, "output": output}], "channels": channels[..2]}),
    );
    assert_eq!(load(&g).clips()[0].channels.len(), 2);
    g.doc["animations"][0]["channels"] = json!(channels);
    assert_eq!(reason(&g), issue::ANIMATION_SIZE);
}

#[test]
fn model_export_sampling_preserves_timing_and_caps() {
    let timing = Timing::default();
    assert_eq!(timing.duration(), 1000);
    let samples = timing.samples(64, 64).unwrap();
    assert_eq!(samples.len(), 12, "ceil(1000 ms × 12 fps)");
    assert_eq!(samples.iter().map(|s| s.duration).sum::<i32>(), 1000);
    assert_eq!(samples[1].duration, 84);
    assert_eq!(samples[0].duration, 83);
    let odd = Timing {
        end: 1001.0,
        ..timing
    };
    assert_eq!(odd.samples(64, 64).unwrap().len(), 13, "counts round up");

    let looped = Timing {
        export_frames: 4,
        ..timing
    };
    let times: Vec<f64> = looped
        .samples(8, 8)
        .unwrap()
        .iter()
        .map(|s| s.time)
        .collect();
    assert_eq!(times, [0.0, 250.0, 500.0, 750.0]);
    let open = Timing {
        looping: false,
        ..looped
    };
    let samples = open.samples(8, 8).unwrap();
    assert_eq!(samples[3].time, 1000.0, "the end is the last sample");
    let durations: Vec<i32> = samples.iter().map(|s| s.duration).collect();
    assert_eq!(durations, [250, 167, 83, 1]);
    let single = Timing {
        export_frames: 1,
        looping: false,
        ..timing
    };
    assert_eq!(single.samples(8, 8).unwrap()[0].duration, 1000);

    let fast = Timing {
        start: 200.0,
        end: 1200.0,
        speed: 2.0,
        ..timing
    };
    assert_eq!(fast.duration(), 500);
    let samples = fast.samples(8, 8).unwrap();
    assert_eq!(samples.len(), 6);
    assert_eq!(samples[1].clip_time, 200.0 + samples[1].time * 2.0);
    let thirds = Timing {
        speed: 3.0,
        ..timing
    };
    assert_eq!(thirds.duration(), 333);
    let long = Timing {
        end: 1e12,
        ..timing
    };
    assert_eq!(long.duration(), 2_400_000);
    let tiny = Timing { end: 0.2, ..timing };
    assert_eq!(tiny.duration(), 1);

    for bad in [
        Timing {
            speed: 0.0,
            ..timing
        },
        Timing {
            speed: f64::NAN,
            ..timing
        },
        Timing { end: 0.0, ..timing },
        Timing { fps: 0, ..timing },
        Timing { fps: 61, ..timing },
        Timing {
            export_frames: -1,
            ..timing
        },
        Timing {
            export_frames: 257,
            ..timing
        },
    ] {
        assert_eq!(bad.samples(8, 8).unwrap_err().id, issue::TIMING, "{bad:?}");
    }
    assert_eq!(
        Timing {
            fps: 60,
            export_frames: 256,
            ..timing
        }
        .samples(8, 8)
        .unwrap()
        .len(),
        256
    );
    let slow = Timing {
        end: 256_000.0,
        fps: 1,
        ..timing
    };
    assert_eq!(slow.samples(8, 8).unwrap().len(), 256);
    let slow = Timing {
        end: 257_000.0,
        ..slow
    };
    assert_eq!(
        slow.samples(8, 8).unwrap_err().id,
        issue::BAKE_SIZE,
        "257 frames"
    );
    let auto_open = Timing {
        looping: false,
        ..timing
    };
    let last = auto_open.samples(8, 8).unwrap()[11].time;
    assert_eq!(
        last,
        11.0 * 1000.0 / 12.0,
        "only explicit counts end on the last time"
    );
    let auto = Timing {
        end: 30_000.0,
        ..timing
    };
    assert_eq!(
        auto.samples(8, 8).unwrap_err().id,
        issue::BAKE_SIZE,
        "360 frames"
    );
    let full = Timing {
        export_frames: 128,
        ..timing
    };
    assert_eq!(
        full.samples(512, 512).unwrap().len(),
        128,
        "exactly 128 MiB"
    );
    let over = Timing {
        export_frames: 129,
        ..timing
    };
    assert_eq!(over.samples(512, 512).unwrap_err().id, issue::BAKE_SIZE);
    assert_eq!(timing.samples(7, 8).unwrap_err().id, issue::BAKE_SIZE);
    assert_eq!(timing.samples(8, 513).unwrap_err().id, issue::BAKE_SIZE);
}
