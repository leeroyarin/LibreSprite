// SPDX-License-Identifier: GPL-2.0-only

use pixelee_model3d::glb::issue;
use pixelee_model3d::glb::render::{ground_catcher_visible, project};
use pixelee_model3d::glb::texture::Image;
use pixelee_model3d::glb::{Light, Model, Settings};
use serde_json::{Value, json};
use std::cell::Cell;

type V3 = [f32; 3];

/// One mesh on its own root node.
#[derive(Clone, Default)]
struct Part {
    positions: Vec<V3>,
    indices: Vec<u32>,
    normals: Option<Vec<V3>>,
    uvs: Option<Vec<[f32; 2]>>,
    material: Option<Value>,
    node: Value,
}

impl Part {
    fn with(mut self, material: Value) -> Self {
        self.material = Some(material);
        self
    }

    fn node(mut self, node: Value) -> Self {
        self.node = node;
        self
    }

    fn reversed(mut self) -> Self {
        for tri in self.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        self
    }
}

/// A square in the XY plane at depth `z`, facing +Z, with U along X.
fn quad(min: [f32; 2], max: [f32; 2], z: f32) -> Part {
    Part {
        positions: vec![
            [min[0], min[1], z],
            [max[0], min[1], z],
            [max[0], max[1], z],
            [min[0], max[1], z],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        uvs: Some(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]),
        ..Part::default()
    }
}

/// The same square cut into `n × n` cells.
fn grid(min: [f32; 2], max: [f32; 2], z: f32, n: u32) -> Part {
    let mut part = Part::default();
    for j in 0..=n {
        for i in 0..=n {
            let (fx, fy) = (i as f32 / n as f32, j as f32 / n as f32);
            part.positions.push([
                min[0] + (max[0] - min[0]) * fx,
                min[1] + (max[1] - min[1]) * fy,
                z,
            ]);
        }
    }
    for j in 0..n {
        for i in 0..n {
            let a = j * (n + 1) + i;
            let (b, c, d) = (a + 1, a + n + 2, a + n + 1);
            part.indices.extend([a, b, c, a, c, d]);
        }
    }
    part
}

/// A horizontal square at height `y`, facing up.
fn roof(min: [f32; 2], max: [f32; 2], y: f32) -> Part {
    Part {
        positions: vec![
            [min[0], y, max[1]],
            [max[0], y, max[1]],
            [max[0], y, min[1]],
            [min[0], y, min[1]],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Part::default()
    }
}

/// A UV sphere with smooth normals and outward winding.
fn sphere(rings: u32, segments: u32) -> Part {
    let mut part = Part::default();
    for r in 0..=rings {
        let theta = std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..=segments {
            let phi = std::f32::consts::TAU * s as f32 / segments as f32;
            part.positions.push([
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ]);
        }
    }
    let row = segments + 1;
    for r in 0..rings {
        for s in 0..segments {
            let a = r * row + s;
            for tri in [[a, a + row, a + 1], [a + 1, a + row, a + row + 1]] {
                let [p, q, w] = tri.map(|i| part.positions[i as usize]);
                let n = cross(sub(q, p), sub(w, p));
                let c = [0, 1, 2].map(|k| p[k] + q[k] + w[k]);
                if dot(n, n) < 1e-12 {
                    continue;
                }
                if dot(n, c) < 0.0 {
                    part.indices.extend([tri[0], tri[2], tri[1]]);
                } else {
                    part.indices.extend(tri);
                }
            }
        }
    }
    part.normals = Some(part.positions.clone());
    part
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unlit(color: [f32; 4]) -> Value {
    json!({"pbrMetallicRoughness": {"baseColorFactor": color}, "extensions": {"KHR_materials_unlit": {}}})
}

struct Scene {
    doc: Value,
    bin: Vec<u8>,
}

impl Scene {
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

    fn floats(&mut self, values: &[f32], kind: &str, count: usize) -> usize {
        let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
        let view = self.view(&bytes);
        self.push(
            "accessors",
            json!({"bufferView": view, "componentType": 5126, "type": kind, "count": count}),
        )
    }

    /// Adds an RGBA PNG texture and returns its texture index.
    fn texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> usize {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        }
        let view = self.view(&png);
        let image = self.push(
            "images",
            json!({"bufferView": view, "mimeType": "image/png"}),
        );
        self.push("textures", json!({"source": image}))
    }

    fn add(mut self, part: Part) -> Self {
        let flat: Vec<f32> = part.positions.iter().flatten().copied().collect();
        let positions = self.floats(&flat, "VEC3", part.positions.len());
        let bytes: Vec<u8> = part.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let view = self.view(&bytes);
        let indices = self.push(
            "accessors",
            json!({"bufferView": view, "componentType": 5125, "type": "SCALAR", "count": part.indices.len()}),
        );
        let mut primitive = json!({"attributes": {"POSITION": positions}, "indices": indices});
        if let Some(normals) = &part.normals {
            let flat: Vec<f32> = normals.iter().flatten().copied().collect();
            primitive["attributes"]["NORMAL"] = json!(self.floats(&flat, "VEC3", normals.len()));
        }
        if let Some(uvs) = &part.uvs {
            let flat: Vec<f32> = uvs.iter().flatten().copied().collect();
            primitive["attributes"]["TEXCOORD_0"] = json!(self.floats(&flat, "VEC2", uvs.len()));
        }
        if let Some(material) = part.material {
            primitive["material"] = json!(self.push("materials", material));
        }
        let mesh = self.push("meshes", json!({"primitives": [primitive]}));
        let mut node = if part.node.is_object() {
            part.node
        } else {
            json!({})
        };
        node["mesh"] = json!(mesh);
        self.push("nodes", node);
        self
    }

    fn bytes(&self) -> Vec<u8> {
        let mut doc = self.doc.clone();
        let mut bin = self.bin.clone();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        doc["buffers"] = json!([{"byteLength": bin.len()}]);
        let mut text = serde_json::to_vec(&doc).unwrap();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let total = 28 + text.len() + bin.len();
        let mut out = Vec::new();
        for word in [
            0x4654_6c67u32,
            2,
            total as u32,
            text.len() as u32,
            0x4e4f_534a,
        ] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(&text);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004e_4942u32.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }

    fn model(&self) -> Model {
        match Model::load(&self.bytes()) {
            Ok(model) => model,
            Err(e) => panic!("rejected: {e}"),
        }
    }
}

/// Looking straight down -Z from +Z, with no lights.
fn front() -> Settings {
    Settings {
        yaw: 0.0,
        pitch: 0.0,
        lights: Vec::new(),
        ..Settings::default()
    }
}

fn render(model: &Model, s: &Settings) -> Image {
    match model.render(s, 0.0) {
        Ok(image) => image,
        Err(e) => panic!("render failed: {e}"),
    }
}

fn at(image: &Image, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * image.width + x) * 4) as usize;
    image.rgba[i..i + 4].try_into().unwrap()
}

fn covered(image: &Image) -> usize {
    image.rgba.chunks_exact(4).filter(|p| p[3] == 255).count()
}

/// A model point in the renderer's scene space: centred on the rest bounds, unit diagonal.
fn scene(model: &Model, p: V3) -> V3 {
    let b = model.bounds();
    let extent = dot(sub(b.max, b.min), sub(b.max, b.min)).sqrt();
    [0, 1, 2].map(|k| (p[k] - (b.min[k] + b.max[k]) * 0.5) / extent)
}

/// The pixel a model point lands on.
fn pixel(model: &Model, s: &Settings, p: V3) -> (u32, u32) {
    let q = project(s, scene(model, p));
    (q[0] as u32, q[1] as u32)
}

/// The sRGB byte for a linear value, from the sRGB transfer function.
fn srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let v = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

fn gray(image: &Image, x: u32, y: u32) -> u8 {
    let p = at(image, x, y);
    assert_eq!((p[0], p[1], p[3]), (p[2], p[2], 255), "({x}, {y})");
    p[0]
}

fn light(azimuth: f32, elevation: f32, intensity: f32) -> Light {
    Light {
        azimuth,
        elevation,
        intensity,
        ..Light::default()
    }
}

#[test]
fn model_raster_matches_pixel_and_color_oracles() {
    let white = unlit([1.0; 4]);
    let model = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(white.clone()))
        .model();
    let s = front();
    let image = render(&model, &s);
    assert_eq!((image.width, image.height), (64, 64));
    assert_eq!(at(&image, 32, 32), [255; 4]);
    assert_eq!(at(&image, 0, 0), [0; 4]);
    // The square spans ±1/(2√2) of the frame: ±22.6 pixels, so 23 pixel centres a side.
    assert_eq!(covered(&image), 46 * 46);
    let wide = Settings {
        framing: 2.0,
        ..front()
    };
    assert_eq!(
        covered(&render(&model, &wide)),
        22 * 22,
        "orthographic scale"
    );
    let tall = Settings {
        height: 128,
        ..front()
    };
    assert_eq!(
        covered(&render(&model, &tall)),
        46 * 46,
        "the shorter side sets the scale"
    );

    // Many small triangles cover exactly the pixels two large ones do.
    let dense = Scene::new()
        .add(grid([-1.0, -1.0], [1.0, 1.0], 0.0, 40).with(white.clone()))
        .model();
    assert_eq!(model.primitives()[0].indices.len(), 6);
    assert_eq!(render(&dense, &s).rgba, image.rgba);

    // A triangle smaller than a pixel lights at most one, and a flat one none.
    let mut speck = quad([-0.001, -0.001], [0.001, 0.001], 0.5);
    speck.indices.truncate(3);
    let mut flat = quad([0.2, 0.2], [0.6, 0.2], 0.5);
    flat.indices.truncate(3);
    let tiny = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(unlit([0.0, 0.0, 1.0, 1.0])))
        .add(speck.with(unlit([1.0, 0.0, 0.0, 1.0])))
        .add(flat.with(unlit([0.0, 1.0, 0.0, 1.0])))
        .model();
    let image = render(&tiny, &s);
    let red = image.rgba.chunks_exact(4).filter(|p| p[0] == 255).count();
    let green = image.rgba.chunks_exact(4).filter(|p| p[1] == 255).count();
    assert!(red <= 1 && green == 0, "{red} {green}");

    // The nearer surface wins whatever the file order.
    let near = quad([-0.5, -0.5], [0.5, 0.5], 0.5).with(unlit([1.0, 0.0, 0.0, 1.0]));
    let far = quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(unlit([0.0, 0.0, 1.0, 1.0]));
    for model in [
        Scene::new().add(near.clone()).add(far.clone()).model(),
        Scene::new().add(far.clone()).add(near.clone()).model(),
    ] {
        let image = render(&model, &s);
        assert_eq!(at(&image, 32, 32), [255, 0, 0, 255]);
        assert_eq!(at(&image, 32, 14), [0, 0, 255, 255]);
    }

    // Back faces are culled unless the material is double-sided.
    let back = Scene::new()
        .add(
            quad([-1.0, -1.0], [1.0, 1.0], 0.0)
                .with(white.clone())
                .reversed(),
        )
        .model();
    assert_eq!(covered(&render(&back, &s)), 0);
    let mut both = white.clone();
    both["doubleSided"] = json!(true);
    let back = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(both).reversed())
        .model();
    assert_eq!(covered(&render(&back, &s)), 46 * 46);
    let lit_back = Scene::new()
        .add(
            quad([-1.0, -1.0], [1.0, 1.0], 0.0)
                .with(json!({"doubleSided": true}))
                .reversed(),
        )
        .model();
    let lit = Settings {
        ambient: 0.0,
        lights: vec![light(0.0, 0.0, 0.5)],
        ..front()
    };
    assert_eq!(
        gray(&render(&lit_back, &lit), 32, 32),
        srgb(0.5),
        "back faces light from their side"
    );

    // sRGB: a linear 0.5 factor is byte 188, and an unlit texture comes back unchanged.
    let half = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(unlit([0.5, 0.5, 0.5, 1.0])))
        .model();
    assert_eq!(at(&render(&half, &s), 32, 32), [188, 188, 188, 255]);
    let mut textured = Scene::new();
    let texture = textured.texture(1, 1, &[128, 64, 200, 255]);
    let mut material = unlit([1.0; 4]);
    material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture});
    let textured = textured
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
        .model();
    assert_eq!(at(&render(&textured, &s), 32, 32), [128, 64, 200, 255]);

    // Lit materials take the ambient light; unlit ones ignore it.
    let plain = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0))
        .model();
    assert_eq!(at(&render(&plain, &s), 32, 32), [160, 160, 160, 255]);

    // Alpha mask: the transparent right half of the texture is cut out.
    let mut masked = Scene::new();
    let texture = masked.texture(2, 1, &[255, 0, 0, 255, 0, 0, 255, 0]);
    let mut material = unlit([1.0; 4]);
    material["alphaMode"] = json!("MASK");
    material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture});
    let masked = masked
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
        .model();
    let image = render(&masked, &s);
    assert_eq!(at(&image, 20, 32), [255, 0, 0, 255]);
    assert_eq!(at(&image, 44, 32), [0; 4]);
    for (cutoff, drawn) in [(0.3, true), (0.5, false)] {
        let mut scene = Scene::new();
        let texture = scene.texture(1, 1, &[255, 255, 255, 100]);
        let mut material = unlit([1.0; 4]);
        material["alphaMode"] = json!("MASK");
        material["alphaCutoff"] = json!(cutoff);
        material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture});
        let model = scene
            .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
            .model();
        assert_eq!(
            at(&render(&model, &s), 32, 32)[3] == 255,
            drawn,
            "cutoff {cutoff}"
        );
    }

    // Orientation turns the model before the camera sees it; a half turn shows the culled back.
    let turned = Settings {
        orientation: [0.0, 180.0, 0.0],
        ..front()
    };
    assert_eq!(covered(&render(&model, &turned)), 0);
    let tipped = Settings {
        orientation: [0.0, 0.0, 45.0],
        ..front()
    };
    let image = render(&model, &tipped);
    assert_eq!(at(&image, 32, 3), [255; 4], "the corner now points up");
    assert_eq!(at(&image, 12, 12)[3], 0);
    let side = Settings {
        yaw: 90.0,
        ..front()
    };
    assert_eq!(covered(&render(&model, &side)), 0, "edge-on from the side");
    let behind = Settings {
        yaw: 180.0,
        ..front()
    };
    assert_eq!(covered(&render(&model, &behind)), 0, "the back is culled");
    let shifted = Settings {
        target: [0.25, 0.0, 0.0],
        ..front()
    };
    let image = render(&model, &shifted);
    assert_eq!(at(&image, 32, 32)[3], 255);
    assert_eq!(
        at(&image, 56, 32)[3],
        0,
        "the view moved right, so the model moved left"
    );
    let row: Vec<u32> = (0..64).filter(|&x| at(&image, x, 32)[3] == 255).collect();
    assert_eq!(
        (row[0], *row.last().unwrap()),
        (0, 38),
        "a quarter frame, 16 pixels"
    );

    // Scaling about the centre, or about the base with the base pivot on.
    let edges = |s: &Settings| {
        let image = render(&model, s);
        let rows: Vec<u32> = (0..64).filter(|&y| at(&image, 32, y)[3] == 255).collect();
        (rows[0], *rows.last().unwrap())
    };
    let small = Settings {
        model_scale: 0.5,
        ..front()
    };
    assert_eq!(edges(&front()), (9, 54));
    assert_eq!(edges(&small), (21, 42));
    let based = Settings {
        base_pivot: true,
        ..small.clone()
    };
    assert_eq!(edges(&based).1, 54, "the bottom edge stays put");
    assert_eq!(edges(&based).0, 32);

    // Texture wrapping: U runs 0 to 2 across the square over a red | blue texture.
    for (wrap, expected) in [
        (10497, [[255, 0, 0], [0, 0, 255], [255, 0, 0], [0, 0, 255]]),
        (33071, [[255, 0, 0], [0, 0, 255], [0, 0, 255], [0, 0, 255]]),
        (33648, [[255, 0, 0], [0, 0, 255], [0, 0, 255], [255, 0, 0]]),
    ] {
        let mut scene = Scene::new();
        let texture = scene.texture(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
        let sampler = scene.push("samplers", json!({"wrapS": wrap}));
        scene.doc["textures"][texture]["sampler"] = json!(sampler);
        let mut material = unlit([1.0; 4]);
        material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture, "extensions": {"KHR_texture_transform": {"scale": [2.0, 1.0]}}});
        let model = scene
            .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
            .model();
        let image = render(&model, &s);
        let quarters: Vec<[u8; 3]> = [14, 26, 38, 50]
            .iter()
            .map(|&x| at(&image, x, 32)[..3].try_into().unwrap())
            .collect();
        assert_eq!(quarters, expected, "wrap {wrap}");
    }
    // Offset and rotation move the texture: a quarter turn makes V follow X.
    let mut scene = Scene::new();
    let texture = scene.texture(1, 2, &[255, 0, 0, 255, 0, 0, 255, 255]);
    let mut material = unlit([1.0; 4]);
    material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture, "extensions": {"KHR_texture_transform": {"rotation": std::f32::consts::FRAC_PI_2, "offset": [0.0, 0.0]}}});
    let model = scene
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
        .model();
    let image = render(&model, &s);
    assert_eq!(at(&image, 14, 32)[..3], [255, 0, 0]);
    assert_eq!(at(&image, 50, 32)[..3], [0, 0, 255]);
    let mut scene = Scene::new();
    let texture = scene.texture(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
    let mut material = unlit([1.0; 4]);
    material["pbrMetallicRoughness"]["baseColorTexture"] =
        json!({"index": texture, "extensions": {"KHR_texture_transform": {"offset": [0.5, 0.0]}}});
    let model = scene
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
        .model();
    let image = render(&model, &s);
    assert_eq!(
        at(&image, 14, 32)[..3],
        [0, 0, 255],
        "shifted half a texture"
    );

    // The clip time is start + time × speed, held at the end of the range.
    let mut scene = Scene::new().add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(white));
    let times = scene.floats(&[0.0, 1.0], "SCALAR", 2);
    let moves = scene.floats(&[0.0, 0.0, 0.0, 0.5, 0.0, 0.0], "VEC3", 2);
    scene.push(
        "animations",
        json!({"samplers": [{"input": times, "output": moves}], "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}),
    );
    let model = scene.model();
    let left_edge = |s: &Settings, time: f64| {
        let image = model.render(s, time).unwrap();
        (0..64).find(|&x| at(&image, x, 32)[3] == 255).unwrap()
    };
    let mut clip = Settings {
        clip: Some(0),
        ..front()
    };
    let rest = left_edge(&clip, 0.0);
    // The left edge is at 32 − 22.63 = 9.37, so pixel 9's centre is the first inside.
    assert_eq!(rest, 9);
    // Half a unit is 0.5/(2√2) of the frame: 11.3 pixels.
    assert_eq!(left_edge(&clip, 1000.0), 21);
    assert_eq!(left_edge(&clip, 5000.0), 21, "held at the end");
    clip.timing.speed = 2.0;
    assert_eq!(left_edge(&clip, 500.0), 21);
    clip.timing.start = 500.0;
    clip.timing.speed = 1.0;
    assert_eq!(left_edge(&clip, 0.0), 15, "starts half way");
    assert_eq!(left_edge(&clip, -1000.0), 15, "held at the start");
    clip.timing.start = 0.0;
    clip.timing.end = 500.0;
    assert_eq!(left_edge(&clip, 1000.0), 15, "held at the range end");
    let none = Settings {
        clip: None,
        ..clip.clone()
    };
    assert_eq!(
        left_edge(&none, 1000.0),
        rest,
        "no clip shows the rest pose"
    );

    // Settings outside their ranges are refused before rendering.
    let checks: [(Settings, &str); 17] = [
        (
            Settings {
                width: 7,
                ..front()
            },
            issue::OUTPUT_SIZE,
        ),
        (
            Settings {
                height: 513,
                ..front()
            },
            issue::OUTPUT_SIZE,
        ),
        (
            Settings {
                clip: Some(1),
                ..front()
            },
            issue::ANIMATION_SETTINGS,
        ),
        (
            Settings {
                clip: Some(0),
                timing: pixelee_model3d::glb::Timing {
                    end: 1001.0,
                    ..Default::default()
                },
                ..front()
            },
            issue::ANIMATION_SETTINGS,
        ),
        (
            Settings {
                timing: pixelee_model3d::glb::Timing {
                    speed: 0.2,
                    ..Default::default()
                },
                ..front()
            },
            issue::ANIMATION_SETTINGS,
        ),
        (
            Settings {
                timing: pixelee_model3d::glb::Timing {
                    start: -1.0,
                    ..Default::default()
                },
                ..front()
            },
            issue::ANIMATION_SETTINGS,
        ),
        (
            Settings {
                timing: pixelee_model3d::glb::Timing {
                    end: 600_001.0,
                    ..Default::default()
                },
                ..front()
            },
            issue::ANIMATION_SETTINGS,
        ),
        (
            Settings {
                timing: pixelee_model3d::glb::Timing {
                    fps: 0,
                    ..Default::default()
                },
                ..front()
            },
            issue::ANIMATION_SETTINGS,
        ),
        (
            Settings {
                timing: pixelee_model3d::glb::Timing {
                    export_frames: 257,
                    ..Default::default()
                },
                ..front()
            },
            issue::ANIMATION_SETTINGS,
        ),
        (
            Settings {
                pitch: 76.0,
                ..front()
            },
            issue::MODEL_SETTINGS,
        ),
        (
            Settings {
                yaw: f32::NAN,
                ..front()
            },
            issue::MODEL_SETTINGS,
        ),
        (
            Settings {
                model_scale: 0.0,
                ..front()
            },
            issue::MODEL_SETTINGS,
        ),
        (
            Settings {
                framing: 0.0,
                ..front()
            },
            issue::MODEL_SETTINGS,
        ),
        (
            Settings {
                ambient: 2.1,
                ..front()
            },
            issue::MODEL_SETTINGS,
        ),
        (
            Settings {
                orientation: [f32::NAN, 0.0, 0.0],
                ..front()
            },
            issue::MODEL_SETTINGS,
        ),
        (
            Settings {
                target: [0.0, f32::INFINITY, 0.0],
                ..front()
            },
            issue::MODEL_SETTINGS,
        ),
        (
            Settings {
                shadow_strength: 1.1,
                ..front()
            },
            issue::LIGHTING_SETTINGS,
        ),
    ];
    for (settings, id) in checks {
        assert_eq!(
            model.render(&settings, 0.0).unwrap_err().id,
            id,
            "{settings:?}"
        );
    }
    let edge = Settings {
        timing: pixelee_model3d::glb::Timing {
            end: 600_000.0,
            speed: 4.0,
            ..Default::default()
        },
        width: 8,
        height: 512,
        pitch: -75.0,
        model_scale: 100.0,
        ambient: 2.0,
        ..front()
    };
    model.validate(&edge).unwrap();
    assert_eq!(
        model.render_cancellable(&s, 0.0, &|| true).unwrap_err().id,
        issue::CANCELED
    );
}

#[test]
fn model_lighting_uses_type_color_and_range() {
    let model = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0))
        .model();
    let shade = |s: Settings| gray(&render(&model, &s), 32, 32);
    let dark = Settings {
        ambient: 0.0,
        ..front()
    };
    assert_eq!(at(&render(&model, &dark), 32, 32), [0, 0, 0, 255]);
    assert_eq!(
        shade(Settings {
            ambient: 2.0,
            ..front()
        }),
        255
    );
    assert_eq!(
        shade(Settings {
            ambient: 0.4,
            ..front()
        }),
        170
    );

    let lit = |lights: Vec<Light>| Settings {
        lights,
        ..dark.clone()
    };
    // Directional: intensity × max(0, n·l) on top of ambient.
    assert_eq!(shade(lit(vec![light(0.0, 0.0, 0.5)])), 188);
    assert_eq!(
        shade(lit(vec![light(60.0, 0.0, 1.0)])),
        188,
        "cos 60° halves it"
    );
    assert_eq!(
        shade(lit(vec![light(0.0, 60.0, 1.0)])),
        188,
        "elevation too"
    );
    assert_eq!(shade(lit(vec![light(180.0, 0.0, 1.0)])), 0, "from behind");
    let off = [
        Light {
            enabled: false,
            ..light(0.0, 0.0, 1.0)
        },
        light(0.0, 0.0, 0.0),
        Light {
            color: [0.0; 3],
            ..light(0.0, 0.0, 1.0)
        },
    ];
    for l in off {
        assert!(!l.active());
        assert_eq!(shade(lit(vec![l])), 0);
    }
    // Colors are linear and per channel.
    let red = Light {
        color: [1.0, 0.0, 0.0],
        ..light(0.0, 0.0, 1.0)
    };
    assert_eq!(
        at(&render(&model, &lit(vec![red])), 32, 32),
        [255, 0, 0, 255]
    );
    let grey = Light {
        color: [0.5; 3],
        ..light(0.0, 0.0, 1.0)
    };
    assert_eq!(shade(lit(vec![grey])), 188);
    assert_eq!(
        shade(lit(vec![light(0.0, 0.0, 0.1); 4])),
        170,
        "four lights add up"
    );
    assert_eq!(
        model
            .render(&lit(vec![light(0.0, 0.0, 0.1); 5]), 0.0)
            .unwrap_err()
            .id,
        issue::LIGHT_COUNT
    );

    // Normals tilted 37° take cos 37° = 0.8 of a light straight on.
    let mut tilted = quad([-1.0, -1.0], [1.0, 1.0], 0.0);
    tilted.normals = Some(vec![[0.6, 0.0, 0.8]; 4]);
    let tilted = Scene::new().add(tilted).model();
    assert_eq!(
        gray(&render(&tilted, &lit(vec![light(0.0, 0.0, 1.0)])), 32, 32),
        231
    );

    // Point lights fall off as (1 − d/range)² and stop at their range.
    let centre = [0.5 / 64.0, -0.5 / 64.0, 0.0];
    for (z, range) in [
        (1.0f32, 2.0f32),
        (0.05, 2.0),
        (1.5, 2.0),
        (2.5, 2.0),
        (1.0, 1000.0),
    ] {
        let point = Light {
            point: true,
            position: [0.0, 0.0, z],
            range,
            intensity: 1.0,
            ..Light::default()
        };
        let delta = sub(point.position, centre);
        let distance = dot(delta, delta).sqrt();
        let expected = if distance >= range {
            0.0
        } else {
            (1.0 - distance / range).powi(2) * delta[2] / distance
        };
        assert_eq!(
            shade(lit(vec![point])),
            srgb(expected),
            "z {z} range {range}"
        );
    }

    let bad = [
        light(0.0, 0.0, 8.01),
        light(0.0, 0.0, -0.1),
        Light {
            range: 0.0,
            ..Light::default()
        },
        Light {
            range: 1000.5,
            ..Light::default()
        },
        Light {
            azimuth: f32::NAN,
            ..Light::default()
        },
        Light {
            elevation: f32::INFINITY,
            ..Light::default()
        },
        Light {
            color: [f32::NAN, 1.0, 1.0],
            ..Light::default()
        },
        Light {
            position: [0.0, f32::INFINITY, 0.0],
            ..Light::default()
        },
    ];
    for l in bad {
        let e = model.render(&lit(vec![l.clone()]), 0.0).unwrap_err();
        assert_eq!(e.id, issue::LIGHTING_SETTINGS, "{l:?}");
    }
    let strong = Light {
        range: 1000.0,
        ..light(0.0, 0.0, 8.0)
    };
    assert_eq!(shade(lit(vec![strong])), 255);
}

/// A wide receiver at z 0 and a smaller occluder in front of it, lit from 45° to the right.
fn shadow_scene(occluder: Part) -> Model {
    Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0))
        .add(occluder)
        .model()
}

fn shadow_settings(strength: f32) -> Settings {
    Settings {
        ambient: 0.2,
        shadow_strength: strength,
        lights: vec![light(45.0, 0.0, 1.0)],
        ..front()
    }
}

#[test]
fn model_shadow_casters_respect_mask_and_transform() {
    let occluder = || quad([-0.3, -0.3], [0.3, 0.3], 0.5);
    let model = shadow_scene(occluder());
    let lit = srgb(0.2 + std::f32::consts::FRAC_1_SQRT_2);
    let shadowed = srgb(0.2);
    let s = shadow_settings(1.0);
    // A ray from the receiver toward the light rises 0.5 over 0.5 to the right, so the occluder
    // shades receiver points from x -0.8 to -0.2.
    let behind = pixel(&model, &s, [-0.6, 0.0, 0.0]);
    let clear = pixel(&model, &s, [0.6, 0.0, 0.0]);
    let edge = pixel(&model, &s, [-0.35, 0.0, 0.0]);
    let image = render(&model, &s);
    assert_eq!(gray(&image, behind.0, behind.1), shadowed);
    assert_eq!(gray(&image, edge.0, edge.1), shadowed);
    assert_eq!(gray(&image, clear.0, clear.1), lit);
    let half = render(&model, &shadow_settings(0.5));
    assert_eq!(
        gray(&half, behind.0, behind.1),
        srgb(0.2 + 0.5 * std::f32::consts::FRAC_1_SQRT_2)
    );
    let none = render(&model, &shadow_settings(0.0));
    assert_eq!(gray(&none, behind.0, behind.1), lit);
    let shaded = |image: &Image| {
        image
            .rgba
            .chunks_exact(4)
            .filter(|p| p[0] == shadowed)
            .count()
    };
    let full = shaded(&image);
    assert!(full > 100, "{full}");
    let off = Settings {
        lights: vec![Light {
            enabled: false,
            ..light(45.0, 0.0, 1.0)
        }],
        ..s.clone()
    };
    assert_eq!(
        gray(&render(&model, &off), behind.0, behind.1),
        shadowed,
        "only ambient is left"
    );

    // Many occluder triangles go through the hierarchy and give the same shadow.
    let dense = shadow_scene(grid([-0.3, -0.3], [0.3, 0.3], 0.5, 8));
    assert_eq!(render(&dense, &s).rgba, image.rgba);

    // A small model and a mirrored occluder still cast.
    let small = Settings {
        model_scale: 0.05,
        framing: 0.05,
        ..s.clone()
    };
    assert_eq!(render(&model, &small).rgba, image.rgba);
    let mirrored = shadow_scene(occluder().node(json!({"scale": [-1.0, 1.0, 1.0]})));
    assert!(rest_flipped(&mirrored));
    assert_eq!(render(&mirrored, &s).rgba, image.rgba);

    // An occluder that faces away from the light casts nothing unless double-sided.
    let away = shadow_scene(occluder().reversed());
    let image_away = render(&away, &s);
    assert_eq!(gray(&image_away, behind.0, behind.1), lit);
    let both = shadow_scene(occluder().reversed().with(json!({"doubleSided": true})));
    assert_eq!(gray(&render(&both, &s), behind.0, behind.1), shadowed);

    // A masked occluder casts only through its opaque left half.
    let mut scene = Scene::new().add(quad([-1.0, -1.0], [1.0, 1.0], 0.0));
    let texture = scene.texture(2, 1, &[255, 255, 255, 255, 255, 255, 255, 0]);
    let material = json!({"alphaMode": "MASK", "pbrMetallicRoughness": {"baseColorTexture": {"index": texture}}});
    let masked = scene.add(occluder().with(material)).model();
    let image = render(&masked, &s);
    assert_eq!(gray(&image, behind.0, behind.1), shadowed);
    assert_eq!(gray(&image, edge.0, edge.1), lit, "behind the clear half");
    let partial = shaded(&image);
    assert!(partial > 0 && partial < full, "{partial} {full}");

    // A smooth convex mesh does not shadow itself near the terminator.
    let ball = Scene::new().add(sphere(8, 12)).model();
    let side = Settings {
        ambient: 0.1,
        shadow_strength: 1.0,
        lights: vec![light(70.0, 20.0, 1.0)],
        ..front()
    };
    let with = render(&ball, &side);
    let without = render(
        &ball,
        &Settings {
            shadow_strength: 0.0,
            ..side.clone()
        },
    );
    assert!(covered(&with) > 1000);
    assert_eq!(with.rgba, without.rgba);
}

fn rest_flipped(model: &Model) -> bool {
    model.pose(None, 0.0).unwrap().iter().any(|p| p.flipped)
}

/// A roof at height 1 over the ground, and a small foot at `foot_y` that sets the lowest point.
fn ground_scene(foot_y: f32) -> Model {
    let mut foot = roof([1.4, 1.4], [1.5, 1.5], foot_y);
    foot.indices.truncate(3);
    Scene::new()
        .add(roof([-0.5, -0.5], [0.5, 0.5], 1.0))
        .add(foot)
        .model()
}

fn ground_settings() -> Settings {
    Settings {
        yaw: 0.0,
        pitch: 30.0,
        ambient: 0.35,
        lights: vec![light(0.0, 90.0, 0.8)],
        ..Settings::default()
    }
}

/// Pixels with no model but a ground shadow, as (alpha, row).
fn ground_pixels(image: &Image) -> Vec<(u8, u32)> {
    image
        .rgba
        .chunks_exact(4)
        .enumerate()
        .filter(|(_, p)| p[3] > 0 && p[3] < 255)
        .map(|(i, p)| {
            assert_eq!(&p[..3], [0, 0, 0]);
            (p[3], i as u32 / image.width)
        })
        .collect()
}

fn darkest(image: &Image) -> u8 {
    ground_pixels(image).iter().map(|p| p.0).max().unwrap_or(0)
}

#[test]
fn model_ground_catcher_requires_downward_camera() {
    let model = ground_scene(0.0);
    let s = ground_settings();
    assert!(ground_catcher_visible(&s));
    let image = render(&model, &s);
    // Fully blocked light from straight above: strength × 0.8 / (0.35 + 0.8).
    assert_eq!(darkest(&image), 177);
    let under = pixel(&model, &s, [0.0, 0.0, 0.0]);
    assert_eq!(
        at(&image, under.0, under.1),
        [0, 0, 0, 177],
        "shadow under the roof centre"
    );
    let stronger = Settings {
        lights: vec![light(0.0, 90.0, 1.6)],
        ..s.clone()
    };
    assert_eq!(darkest(&render(&model, &stronger)), 209, "1.6 / 1.95");
    let half = Settings {
        shadow_strength: 0.5,
        ..s.clone()
    };
    assert_eq!(darkest(&render(&model, &half)), 89);
    let brighter = Settings {
        ambient: 0.8,
        ..s.clone()
    };
    assert_eq!(darkest(&render(&model, &brighter)), 128, "0.8 / 1.6");
    let side = Settings {
        lights: vec![light(0.0, 90.0, 0.8), light(90.0, 0.0, 0.8)],
        ..s.clone()
    };
    assert_eq!(
        darkest(&render(&model, &side)),
        177,
        "a level light adds nothing to the ground"
    );

    // The ground is at the model's lowest point.
    let lower = ground_scene(-1.0);
    let image = render(&lower, &s);
    let under = pixel(&lower, &s, [0.0, -1.0, 0.0]);
    assert_eq!(at(&image, under.0, under.1)[3], 177);
    let old = pixel(&lower, &s, [0.0, 0.0, 0.0]);
    assert_eq!(
        at(&image, old.0, old.1)[3],
        0,
        "nothing on the old ground height"
    );

    // Only a camera looking down sees it, and only with shadows and light.
    for pitch in [0.0, -30.0, 0.05] {
        let level = Settings { pitch, ..s.clone() };
        assert!(!ground_catcher_visible(&level), "pitch {pitch}");
        assert!(
            ground_pixels(&render(&model, &level)).is_empty(),
            "pitch {pitch}"
        );
    }
    assert!(ground_catcher_visible(&Settings {
        pitch: 0.07,
        ..s.clone()
    }));
    let hidden = [
        Settings {
            ground_shadow: false,
            ..s.clone()
        },
        Settings {
            shadow_strength: 0.0,
            ..s.clone()
        },
        Settings {
            lights: vec![],
            ..s.clone()
        },
        Settings {
            lights: vec![Light {
                enabled: false,
                ..light(0.0, 90.0, 0.8)
            }],
            ..s.clone()
        },
    ];
    for settings in hidden {
        assert!(!ground_catcher_visible(&settings));
        assert!(ground_pixels(&render(&model, &settings)).is_empty());
    }
    let level_light = Settings {
        lights: vec![light(0.0, 0.0, 0.8)],
        ..s.clone()
    };
    assert!(ground_catcher_visible(&level_light));
    assert!(
        ground_pixels(&render(&model, &level_light)).is_empty(),
        "light along the ground"
    );
}

/// A V-shaped strip facing +Z, `n` cells a side, with smooth normals that point straight up
/// along the crease at x 0.
fn valley(n: u32) -> Part {
    let mut part = grid([-1.0, -1.0], [1.0, 1.0], 0.0, 2 * n);
    let mut normals = Vec::new();
    for p in &mut part.positions {
        p[2] = 0.5 * p[0].abs();
        let length = 1.25f32.sqrt();
        normals.push(if p[0].abs() < 1e-6 {
            [0.0, 0.0, 1.0]
        } else {
            [-0.5 * p[0].signum() / length, 0.0, 1.0 / length]
        });
    }
    part.normals = Some(normals);
    part
}

fn color_centre(image: &Image, color: [u8; 4]) -> (f32, f32) {
    let points: Vec<(f32, f32)> = (0..image.width * image.height)
        .map(|i| (i % image.width, i / image.width))
        .filter(|&(x, y)| at(image, x, y) == color)
        .map(|(x, y)| (x as f32 + 0.5, y as f32 + 0.5))
        .collect();
    assert!(!points.is_empty(), "{color:?}");
    let n = points.len() as f32;
    (
        points.iter().map(|p| p.0).sum::<f32>() / n,
        points.iter().map(|p| p.1).sum::<f32>() / n,
    )
}

/// Turns `v` by `degrees` about axis `k`, right handed.
fn turn(v: V3, k: usize, degrees: f32) -> V3 {
    let (s, c) = degrees.to_radians().sin_cos();
    let (i, j) = ((k + 1) % 3, (k + 2) % 3);
    let mut out = v;
    out[i] = v[i] * c - v[j] * s;
    out[j] = v[i] * s + v[j] * c;
    out
}

#[test]
fn model_render_follows_camera_texture_and_normal_rules() {
    let red = [255, 0, 0, 255];
    // At yaw 30 the camera's right axis is (cos 30, 0, −sin 30): a marker nearer +Z moves left.
    let marked = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(unlit([0.0, 0.0, 1.0, 1.0])))
        .add(quad([-0.1, -0.1], [0.1, 0.1], 0.5).with(unlit([1.0, 0.0, 0.0, 1.0])))
        .model();
    let turned = Settings {
        yaw: 30.0,
        ..front()
    };
    let (x, _) = color_centre(&render(&marked, &turned), red);
    let expected = 32.0 - 0.5 * 0.25 / 8.25f32.sqrt() * 64.0;
    assert!((x - expected).abs() < 0.5, "{x} {expected}");

    // Orientation turns about X, then Y, then Z.
    let mut both = unlit([1.0, 0.0, 0.0, 1.0]);
    both["doubleSided"] = json!(true);
    let mut anchor = unlit([0.0, 1.0, 0.0, 1.0]);
    anchor["doubleSided"] = json!(true);
    let model = Scene::new()
        .add(quad([0.6, 0.6], [0.7, 0.7], 0.4).with(both))
        .add(quad([-0.7, -0.7], [-0.6, -0.6], -0.4).with(anchor))
        .model();
    let s = Settings {
        orientation: [30.0, 40.0, 50.0],
        ..front()
    };
    let p = turn(
        turn(turn(scene(&model, [0.65, 0.65, 0.4]), 0, 30.0), 1, 40.0),
        2,
        50.0,
    );
    let q = project(&s, p);
    let (x, y) = color_centre(&render(&model, &s), red);
    assert!(
        (x - q[0]).abs() < 0.75 && (y - q[1]).abs() < 0.75,
        "{x},{y} {q:?}"
    );

    // Dark linear values use the power curve above the 0.0031308 knee and the line below it.
    for (value, byte) in [(0.01, 25), (0.002, 7)] {
        let dim = Scene::new()
            .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(unlit([value, value, value, 1.0])))
            .model();
        assert_eq!(at(&render(&dim, &front()), 32, 32), [byte, byte, byte, 255]);
    }

    // A quarter turn makes U run against V: −v repeats into the blue half near the top.
    let mut scene = Scene::new();
    let texture = scene.texture(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]);
    let mut material = unlit([1.0; 4]);
    material["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture, "extensions": {"KHR_texture_transform": {"rotation": std::f32::consts::FRAC_PI_2}}});
    let model = scene
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
        .model();
    let image = render(&model, &front());
    assert_eq!(at(&image, 32, 14), [0, 0, 255, 255]);
    assert_eq!(at(&image, 32, 50), red);

    let lit = Settings {
        ambient: 0.0,
        lights: vec![light(0.0, 0.0, 1.0)],
        ..front()
    };
    // A double-sided back face flips its smooth normals toward the camera.
    let mut back = quad([-1.0, -1.0], [1.0, 1.0], 0.0)
        .with(json!({"doubleSided": true}))
        .reversed();
    back.normals = Some(vec![[0.0, 0.0, -1.0]; 4]);
    let back = Scene::new().add(back).model();
    assert_eq!(gray(&render(&back, &lit), 32, 32), 255);
    // Orientation turns normals with the model: 60° off the light is half as bright.
    let mut facing = quad([-1.0, -1.0], [1.0, 1.0], 0.0);
    facing.normals = Some(vec![[0.0, 0.0, 1.0]; 4]);
    let facing = Scene::new().add(facing).model();
    let swung = Settings {
        orientation: [0.0, 60.0, 0.0],
        ..lit.clone()
    };
    assert_eq!(gray(&render(&facing, &swung), 32, 32), srgb(0.5));

    // Scene coordinates past the limit fail even when the posed model is in range.
    let mut far = Scene::new().add(quad([-1.0, -1.0], [1.0, 1.0], 0.0));
    let times = far.floats(&[0.0, 1.0], "SCALAR", 2);
    let moves = far.floats(&[0.0, 0.0, 0.0, 1e14, 0.0, 0.0], "VEC3", 2);
    far.push(
        "animations",
        json!({"samplers": [{"input": times, "output": moves}], "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}),
    );
    let far = far.model();
    let big = Settings {
        clip: Some(0),
        model_scale: 100.0,
        ..front()
    };
    assert!(far.render(&big, 0.0).is_ok());
    assert_eq!(far.render(&big, 1000.0).unwrap_err().id, issue::COORDINATES);
}

#[test]
fn model_shadow_rays_stop_at_lights_and_skip_their_own_face() {
    // A point light between the receiver and a quad that faces past it: the ray stops at the
    // light, so the receiver beside the quad stays lit.
    let model = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0))
        .add(quad([-0.3, -0.3], [0.3, 0.3], 0.5))
        .model();
    let point = Light {
        point: true,
        position: scene(&model, [0.4, 0.0, 0.3]),
        range: 1000.0,
        intensity: 1.0,
        ..Light::default()
    };
    let s = Settings {
        ambient: 0.1,
        lights: vec![point],
        ..front()
    };
    let unshadowed = Settings {
        shadow_strength: 0.0,
        ..s.clone()
    };
    let (x, y) = pixel(&model, &s, [0.6, 0.0, 0.0]);
    let image = render(&model, &s);
    assert_eq!(gray(&image, x, y), gray(&render(&model, &unshadowed), x, y));
    assert!(gray(&image, x, y) > srgb(0.5));

    // Normals that lean toward a light behind a double-sided face still light it, without the
    // face shadowing itself.
    let mut leaning = quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(json!({"doubleSided": true}));
    leaning.indices.truncate(3);
    leaning.normals = Some(vec![[0.8, 0.0, 0.6]; 4]);
    let leaning = Scene::new().add(leaning).model();
    let s = Settings {
        ambient: 0.1,
        lights: vec![light(120.0, 0.0, 1.0)],
        ..front()
    };
    let image = render(&leaning, &s);
    let flat = render(
        &leaning,
        &Settings {
            shadow_strength: 0.0,
            ..s.clone()
        },
    );
    assert_eq!(gray(&image, 32, 32), gray(&flat, 32, 32));
    assert_eq!(image.rgba, flat.rgba);

    // In a valley with smooth normals the crease normals point above the faces; the shadow ray
    // origin is never pushed below a face toward them.
    let valley = Scene::new().add(valley(8)).model();
    let s = Settings {
        ambient: 0.1,
        lights: vec![light(20.0, 0.0, 1.0)],
        ..front()
    };
    let image = render(&valley, &s);
    assert!(covered(&image) > 1000);
    let flat = render(
        &valley,
        &Settings {
            shadow_strength: 0.0,
            ..s.clone()
        },
    );
    assert_eq!(image.rgba, flat.rgba);

    // Cancellation is polled while the shadow hierarchy builds, and only when shadows are on.
    let calls = |model: &Model, s: &Settings| {
        let n = Cell::new(0);
        model
            .render_cancellable(s, 0.0, &|| {
                n.set(n.get() + 1);
                false
            })
            .unwrap();
        n.get()
    };
    let none = shadow_settings(0.0);
    let dark = Settings {
        lights: Vec::new(),
        ..shadow_settings(1.0)
    };
    assert_eq!(calls(&model, &none), calls(&model, &dark));
    assert!(calls(&model, &shadow_settings(1.0)) > calls(&model, &none));
}

#[test]
fn model_ground_shadow_weighs_light_by_luminance_and_height() {
    let model = ground_scene(0.0);
    // A red light carries its luminance, 0.2126 × 0.8, against 0.35 ambient.
    let red = Settings {
        lights: vec![Light {
            color: [1.0, 0.0, 0.0],
            ..light(0.0, 90.0, 0.8)
        }],
        ..ground_settings()
    };
    assert_eq!(darkest(&render(&model, &red)), 83);
    // A light 30° up counts sin 30 of its intensity: 0.4 / 0.75.
    let low = Settings {
        lights: vec![light(180.0, 30.0, 0.8)],
        ..ground_settings()
    };
    assert_eq!(darkest(&render(&model, &low)), 136);
}
