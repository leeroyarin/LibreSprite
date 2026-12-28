// SPDX-License-Identifier: GPL-2.0-only

use pixelee_model3d::glb::issue;
use pixelee_model3d::glb::render::{move_in_view, project};
use pixelee_model3d::glb::texture::Image;
use pixelee_model3d::glb::{Light, Model, MotionKey, Outline, Settings, Timing, Track};
use serde_json::{Value, json};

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

fn light(azimuth: f32, elevation: f32, intensity: f32) -> Light {
    Light {
        azimuth,
        elevation,
        intensity,
        ..Light::default()
    }
}

fn gray(image: &Image, x: u32, y: u32) -> u8 {
    let p = at(image, x, y);
    assert_eq!((p[0], p[1], p[3]), (p[2], p[2], 255), "({x}, {y})");
    p[0]
}

/// A roof at height 1 over the ground, and a small foot that sets the lowest point at 0.
fn ground_scene() -> Model {
    let mut foot = roof([1.4, 1.4], [1.5, 1.5], 0.0);
    foot.indices.truncate(3);
    Scene::new()
        .add(roof([-0.5, -0.5], [0.5, 0.5], 1.0))
        .add(foot)
        .model()
}

/// The square, with one clip that moves it 0.5 along X over one second.
fn moving_square() -> Model {
    let mut scene = Scene::new().add(quad([-1.0, -1.0], [1.0, 1.0], 0.0));
    let times = scene.floats(&[0.0, 1.0], "SCALAR", 2);
    let moves = scene.floats(&[0.0, 0.0, 0.0, 0.5, 0.0, 0.0], "VEC3", 2);
    scene.push(
        "animations",
        json!({"samplers": [{"input": times, "output": moves}], "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}),
    );
    scene.model()
}

fn white_square() -> Model {
    Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(unlit([1.0; 4])))
        .model()
}

fn mask(image: &Image) -> Vec<bool> {
    image.rgba.chunks_exact(4).map(|p| p[3] > 0).collect()
}

/// The first and last covered columns on row 32.
fn columns(image: &Image) -> (u32, u32) {
    let row: Vec<u32> = (0..image.width)
        .filter(|&x| at(image, x, 32)[3] == 255)
        .collect();
    (row[0], *row.last().unwrap())
}

fn outlined(width: u32, color: [u8; 4]) -> Settings {
    Settings {
        outline: Outline {
            enabled: true,
            width,
            color,
            ..Outline::default()
        },
        ..front()
    }
}

fn error(model: &Model, s: &Settings) -> &'static str {
    match model.render(s, 0.0) {
        Ok(_) => panic!("accepted"),
        Err(e) => e.id,
    }
}

#[test]
fn model_shades_and_outline_follow_animation() {
    // Shades snap the light to N perceptual steps between ambient (0.35) and ambient plus the
    // light (1.15), so a lit sphere shows only the step values.
    let ball = Scene::new().add(sphere(16, 24)).model();
    let lit = Settings {
        lights: vec![light(35.0, 50.0, 0.8)],
        ..front()
    };
    let grays = |image: &Image| {
        let mut values: Vec<u8> = image
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] == 255)
            .map(|p| p[0])
            .collect();
        values.sort_unstable();
        values.dedup();
        values
    };
    assert!(
        grays(&render(&ball, &lit)).len() > 20,
        "smooth without shades"
    );
    let steps: [&[u8]; 7] = [
        &[160, 255],
        &[160, 192, 255],
        &[160, 174, 215, 255],
        &[160, 167, 192, 228, 255],
        &[160, 164, 180, 205, 236, 255],
        &[160, 163, 174, 192, 215, 242, 255],
        &[160, 162, 170, 183, 201, 222, 246, 255],
    ];
    for (shades, expected) in (2..=8).zip(steps) {
        let s = Settings {
            shades_enabled: true,
            shades,
            ..lit.clone()
        };
        assert_eq!(grays(&render(&ball, &s)), expected, "{shades} shades");
    }

    // A coloured light keeps its tint: half of (1, 0.5, 0) has half the brightest luminance,
    // which three steps snap to 0.5^2.2 of it.
    let square = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0))
        .model();
    let tinted = Settings {
        ambient: 0.0,
        shades_enabled: true,
        lights: vec![Light {
            color: [1.0, 0.5, 0.0],
            ..light(60.0, 0.0, 1.0)
        }],
        ..front()
    };
    assert_eq!(at(&render(&square, &tinted), 32, 32), [128, 93, 0, 255]);
    // Textures keep their colour under the snapped light.
    let mut scene = Scene::new();
    let texture = scene.texture(1, 1, &[200, 100, 50, 255]);
    let material = json!({"pbrMetallicRoughness": {"baseColorTexture": {"index": texture}}});
    let textured = scene
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(material))
        .model();
    let half = Settings {
        ambient: 0.0,
        shades_enabled: true,
        lights: vec![light(60.0, 0.0, 1.0)],
        ..front()
    };
    assert_eq!(at(&render(&textured, &half), 32, 32), [99, 46, 20, 255]);
    // Unlit materials are not snapped.
    let flat = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(unlit([0.5, 0.5, 0.5, 1.0])))
        .model();
    assert_eq!(gray(&render(&flat, &half), 32, 32), 188);
    // Two lights at right angles light a normal between them most: √2 of one.
    let pair = Settings {
        shades_enabled: true,
        lights: vec![light(0.0, 0.0, 0.8), light(90.0, 0.0, 0.8)],
        ..lit.clone()
    };
    let values = grays(&render(&ball, &pair));
    assert!(
        values.iter().all(|v| [160, 203, 255].contains(v)),
        "{values:?}"
    );
    assert!(values.contains(&203));
    // Opposite lights never add up.
    let opposite = Settings {
        shades: 2,
        lights: vec![light(0.0, 0.0, 0.8), light(180.0, 0.0, 0.8)],
        ..pair.clone()
    };
    assert_eq!(grays(&render(&ball, &opposite)), [160, 255]);
    // Lights that are off, black or without intensity do not change the steps, even where
    // they point between the others.
    let triple = Settings {
        lights: vec![light(0.0, 10.0, 0.8), light(70.0, 10.0, 0.8)],
        ..pair.clone()
    };
    let expected = render(&ball, &triple);
    let between = light(35.0, 10.0, 0.8);
    for extra in [
        Light {
            enabled: false,
            ..between.clone()
        },
        Light {
            color: [0.0; 3],
            ..between.clone()
        },
        Light {
            intensity: 0.0,
            ..between.clone()
        },
    ] {
        let mut s = triple.clone();
        s.lights.push(extra.clone());
        assert_eq!(render(&ball, &s), expected, "{extra:?}");
    }
    let mut s = triple.clone();
    s.lights.push(between);
    assert_ne!(render(&ball, &s), expected, "a lit light between them does");
    // With no lights there is one step: the ambient light.
    let ambient = Settings {
        lights: Vec::new(),
        ..lit.clone()
    };
    let only = Settings {
        shades_enabled: true,
        ..ambient.clone()
    };
    assert_eq!(render(&ball, &only), render(&ball, &ambient));
    assert_eq!(grays(&render(&ball, &only)), [160]);
    // A light that darkens below black snaps to the darkest step, without a tint.
    let negative = Settings {
        ambient: 0.35,
        shades_enabled: true,
        lights: vec![
            Light {
                color: [-2.0, 0.001, 0.001],
                ..light(0.0, 0.0, 1.0)
            },
            light(180.0, 0.0, 0.8),
        ],
        ..front()
    };
    assert_eq!(
        at(&render(&square, &negative), 32, 32),
        [160, 160, 160, 255]
    );
    let smooth = Settings {
        shades_enabled: false,
        ..negative.clone()
    };
    assert_eq!(at(&render(&square, &smooth), 32, 32), [0, 160, 160, 255]);
    // A point light counts in full toward the brightest light, beside the best directional sum:
    // 0.2 + 1 + 1. The square's centre gets 0.3 of the point light, three tenths of the way
    // up, which snaps to the middle step.
    let near = Light {
        point: true,
        position: [0.0, 0.0, 0.5],
        range: 0.5 / (1.0 - 0.3f32.sqrt()),
        intensity: 1.0,
        ..Light::default()
    };
    let pointed = Settings {
        ambient: 0.2,
        shades_enabled: true,
        lights: vec![near, light(180.0, 0.0, 1.0)],
        ..front()
    };
    assert_eq!(gray(&render(&square, &pointed), 32, 32), 209);
    // With nothing to snap between, the light passes through unchanged.
    let through = Settings {
        ambient: 0.35,
        shades_enabled: true,
        lights: vec![Light {
            color: [-4.0, 1.0, 0.0],
            ..light(0.0, 0.0, 1.0)
        }],
        ..front()
    };
    let image = render(&square, &through);
    assert_eq!(at(&image, 32, 32), [0, 255, 160, 255]);
    assert_eq!(
        image,
        render(
            &square,
            &Settings {
                shades_enabled: false,
                ..through.clone()
            }
        )
    );
    // One light and no ambient leave nothing to snap between.
    let dark = Settings {
        lights: Vec::new(),
        ..half.clone()
    };
    assert_eq!(gray(&render(&square, &dark), 32, 32), 0);

    // The outline is a disc of its width around the 46 × 46 square: four bands plus the
    // lattice points of four quarter discs.
    let model = white_square();
    let rings = [184, 372, 568, 768, 980, 1192, 1408, 1636];
    for (width, expected) in (1..=8).zip(rings) {
        let layers = model
            .render_layers(&outlined(width, [255, 0, 0, 255]), 0.0)
            .unwrap();
        let ring = layers
            .outline
            .rgba
            .chunks_exact(4)
            .filter(|p| p[3] > 0)
            .count();
        assert_eq!(ring, expected, "width {width}");
        assert!(
            layers
                .outline
                .rgba
                .chunks_exact(4)
                .all(|p| p == [0; 4] || p == [255, 0, 0, 255])
        );
        assert_eq!(layers.model, render(&model, &front()), "the model layer");
        for (i, p) in layers.combined.rgba.chunks_exact(4).enumerate() {
            let source = if layers.model.rgba[i * 4 + 3] > 0 {
                &layers.model.rgba[i * 4..i * 4 + 4]
            } else {
                &layers.outline.rgba[i * 4..i * 4 + 4]
            };
            assert_eq!(p, source, "pixel {i}");
        }
    }
    assert_eq!(
        model.render(&outlined(3, [255, 0, 0, 255]), 0.0).unwrap(),
        model
            .render_layers(&outlined(3, [255, 0, 0, 255]), 0.0)
            .unwrap()
            .combined
    );
    let clear = model
        .render_layers(&outlined(2, [255, 0, 0, 0]), 0.0)
        .unwrap();
    assert!(
        clear.outline.rgba.iter().all(|&b| b == 0),
        "a clear outline"
    );
    assert_eq!(clear.combined, clear.model);
    let off = Settings {
        outline: Outline {
            enabled: false,
            ..outlined(2, [255, 0, 0, 255]).outline
        },
        ..front()
    };
    let none = model.render_layers(&off, 0.0).unwrap();
    assert!(none.outline.rgba.iter().all(|&b| b == 0));

    // The ring stops at the image edge instead of wrapping to the next row.
    let edge = Settings {
        target: [-0.25, 0.0, 0.0],
        ..outlined(2, [255, 0, 0, 255])
    };
    let ring = mask(&model.render_layers(&edge, 0.0).unwrap().outline);
    assert!(
        ring.iter()
            .enumerate()
            .filter(|r| *r.1)
            .all(|(i, _)| i % 64 >= 23)
    );
    assert!(ring.iter().any(|&r| r));

    // The outline follows the animated silhouette: 12 pixels right after one second.
    let moving = moving_square();
    let clip = Settings {
        clip: Some(0),
        ..outlined(2, [0, 0, 255, 255])
    };
    let start = mask(&moving.render_layers(&clip, 0.0).unwrap().outline);
    let end = mask(&moving.render_layers(&clip, 1000.0).unwrap().outline);
    for y in 0..64 {
        for x in 0..52 {
            assert_eq!(start[y * 64 + x], end[y * 64 + x + 12], "({x}, {y})");
        }
    }

    // The ground shadow gets no outline of its own, and a translucent outline blends over it
    // where the shadow shows past the roof's far edge.
    let ground = ground_scene();
    let s = Settings {
        yaw: 0.0,
        pitch: 30.0,
        lights: vec![light(0.0, 25.0, 0.8)],
        ..outlined(2, [255, 0, 0, 128])
    };
    let layers = ground.render_layers(&s, 0.0).unwrap();
    let bare = ground
        .render_layers(
            &Settings {
                ground_shadow: false,
                ..s.clone()
            },
            0.0,
        )
        .unwrap();
    assert_eq!(layers.outline, bare.outline);
    let mut blended = 0;
    for (i, p) in layers.combined.rgba.chunks_exact(4).enumerate() {
        let below = &layers.model.rgba[i * 4..i * 4 + 4];
        if layers.outline.rgba[i * 4 + 3] == 0 || below[3] == 0 {
            continue;
        }
        let (sa, da) = (128.0 / 255.0, f32::from(below[3]) / 255.0);
        let alpha = sa + da * (1.0 - sa);
        let red = (sa / alpha * 255.0).round() as u8;
        assert_eq!(p, [red, 0, 0, (alpha * 255.0).round() as u8], "pixel {i}");
        blended += 1;
    }
    assert!(blended > 0);

    // Shade and outline settings are checked even when off.
    for (shades, width) in [(1, 1), (9, 1), (3, 0), (3, 9)] {
        let s = Settings {
            shades,
            outline: Outline {
                width,
                ..Outline::default()
            },
            ..front()
        };
        assert_eq!(
            error(&model, &s),
            issue::SHADING_SETTINGS,
            "{shades} {width}"
        );
    }
}

#[test]
fn model_fit_handles_rest_sequence_and_clipping() {
    // The normalised square spans ±1/(2√2) with a unit diagonal.
    let model = white_square();
    let mut s = front();
    s.framing = 3.0;
    s.target = [1.0, 2.0, 3.0];
    model.fit(&mut s, false).unwrap();
    assert!(close(s.target, [0.0; 3]), "{:?}", s.target);
    assert!((s.framing - 1.12).abs() < 1e-5, "{}", s.framing);
    // Half scale about the base: y from −0.354 to 0, diagonal 0.5.
    let mut s = Settings {
        model_scale: 0.5,
        base_pivot: true,
        ..front()
    };
    model.fit(&mut s, false).unwrap();
    let centre = -0.5 / 8.0f32.sqrt();
    assert!(close(s.target, [0.0, centre, 0.0]), "{:?}", s.target);
    assert!((s.framing - 0.56).abs() < 1e-5);
    // A model that is a single point still gets a usable framing.
    let point = Scene::new().add(quad([0.5, 0.5], [0.5, 0.5], 0.5)).model();
    let mut s = front();
    point.fit(&mut s, false).unwrap();
    assert_eq!(s.framing, 0.001);
    // The rest pose ignores the clip, motion keys and turntable.
    let moving = moving_square();
    let mut s = Settings {
        clip: Some(0),
        timing: Timing {
            start: 500.0,
            ..Timing::default()
        },
        turntable: true,
        position: vec![MotionKey {
            time: 0,
            value: [0.5, 0.0, 0.0],
        }],
        ..front()
    };
    moving.fit(&mut s, false).unwrap();
    assert!(close(s.target, [0.0; 3]));

    // The sequence covers motion keys: 0.5 along X at the end.
    let half = 1.0 / 8.0f32.sqrt();
    let mut s = Settings {
        position: vec![
            MotionKey {
                time: 0,
                value: [0.0; 3],
            },
            MotionKey {
                time: 1000,
                value: [0.5, 0.0, 0.0],
            },
        ],
        ..front()
    };
    model.fit(&mut s, true).unwrap();
    assert!(close(s.target, [0.25, 0.0, 0.0]), "{:?}", s.target);
    let diagonal = ((0.5 + 2.0 * half).powi(2) + (2.0 * half).powi(2)).sqrt();
    assert!((s.framing - diagonal * 1.12).abs() < 1e-5);
    // A single bake frame still gets 32 evenly spaced times, so a move half way is seen.
    let mut s = Settings {
        timing: Timing {
            export_frames: 1,
            ..Timing::default()
        },
        position: vec![
            MotionKey {
                time: 0,
                value: [0.0; 3],
            },
            MotionKey {
                time: 250,
                value: [1.0, 0.0, 0.0],
            },
            MotionKey {
                time: 500,
                value: [0.0; 3],
            },
        ],
        ..front()
    };
    model.fit(&mut s, true).unwrap();
    assert!(close(s.target, [0.5, 0.0, 0.0]), "{:?}", s.target);
    // A move between the even times is seen through the bake samples: 33 frames without a
    // loop fall every 31.25 ms, the even times every 1000/33 ms.
    let mut s = Settings {
        timing: Timing {
            export_frames: 33,
            looping: false,
            ..Timing::default()
        },
        position: vec![
            MotionKey {
                time: 100,
                value: [0.0; 3],
            },
            MotionKey {
                time: 125,
                value: [1.0, 0.0, 0.0],
            },
            MotionKey {
                time: 150,
                value: [0.0; 3],
            },
        ],
        ..front()
    };
    model.fit(&mut s, true).unwrap();
    assert!(close(s.target, [0.5, 0.0, 0.0]), "{:?}", s.target);

    // Fit if clipped leaves a framed model alone and refits one that leaves the frame.
    let mut s = front();
    assert!(!model.fit_if_clipped(&mut s).unwrap());
    assert_eq!(s, front());
    s.target = [0.3, 0.0, 0.0];
    assert!(model.fit_if_clipped(&mut s).unwrap());
    assert!(close(s.target, [0.0; 3]));
    assert!((s.framing - 1.12).abs() < 1e-5);
    let mut s = Settings {
        target: [0.0, 0.3, 0.0],
        ..front()
    };
    assert!(model.fit_if_clipped(&mut s).unwrap(), "off the top");
    // Only part of the sequence leaving the frame is enough.
    let mut s = Settings {
        position: vec![MotionKey {
            time: 1000,
            value: [0.5, 0.0, 0.0],
        }],
        ..front()
    };
    s.position.insert(
        0,
        MotionKey {
            time: 900,
            value: [0.0; 3],
        },
    );
    assert!(model.fit_if_clipped(&mut s).unwrap());
    assert!(close(s.target, [0.25, 0.0, 0.0]), "{:?}", s.target);

    // Invalid settings are refused before fitting.
    let mut bad = Settings {
        width: 4,
        ..front()
    };
    assert_eq!(
        model.fit(&mut bad, false).unwrap_err().id,
        issue::OUTPUT_SIZE
    );
    assert_eq!(
        model.fit_if_clipped(&mut bad).unwrap_err().id,
        issue::OUTPUT_SIZE
    );
    let mut long = Settings {
        timing: Timing {
            export_frames: 0,
            fps: 60,
            end: 600_000.0,
            ..Timing::default()
        },
        ..front()
    };
    assert_eq!(model.fit(&mut long, true).unwrap_err().id, issue::BAKE_SIZE);
    assert!(
        model.fit(&mut long, false).is_ok(),
        "the rest pose needs no samples"
    );
    assert_eq!(
        model
            .render_cancellable(&front(), 0.0, &|| true)
            .unwrap_err()
            .id,
        issue::CANCELED
    );
    assert_eq!(
        model
            .fit_cancellable(&mut front(), true, &|| true)
            .unwrap_err()
            .id,
        issue::CANCELED
    );
    assert_eq!(
        model
            .fit_if_clipped_cancellable(&mut front(), &|| true)
            .unwrap_err()
            .id,
        issue::CANCELED
    );
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5)
}

#[test]
fn model_transform_preserves_orientation_and_base_pivot() {
    let model = white_square();
    // A quarter turn about Z around the base keeps the bottom centre: the square moves to the
    // lower left quadrant.
    let mut s = Settings {
        orientation: [0.0, 0.0, 90.0],
        base_pivot: true,
        ..front()
    };
    model.fit(&mut s, false).unwrap();
    let half = 1.0 / 8.0f32.sqrt();
    assert!(close(s.target, [-half, -half, 0.0]), "{:?}", s.target);

    // The heading is checked but does not move the model.
    let headed = Settings {
        heading: 30.0,
        ..front()
    };
    assert_eq!(render(&model, &headed), render(&model, &front()));
    let lost = Settings {
        heading: f32::NAN,
        ..front()
    };
    assert_eq!(error(&model, &lost), issue::MODEL_SETTINGS);
    for scale in [0.009, 100.01] {
        let s = Settings {
            model_scale: scale,
            ..front()
        };
        assert_eq!(error(&model, &s), issue::MODEL_SETTINGS, "{scale}");
    }
    let tiny = Settings {
        model_scale: 0.01,
        ..front()
    };
    assert!(covered(&render(&model, &tiny)) <= 1);

    // The turntable turns once about Y over the output duration.
    let mut both = unlit([1.0; 4]);
    both["doubleSided"] = json!(true);
    let card = Scene::new()
        .add(quad([-1.0, -1.0], [1.0, 1.0], 0.0).with(both))
        .add(quad([0.6, 0.6], [0.9, 0.9], 0.2).with(unlit([1.0, 0.0, 0.0, 1.0])))
        .model();
    let spin = Settings {
        turntable: true,
        ..front()
    };
    let rest = render(&card, &front());
    for (time, degrees) in [(125.0, 45.0f32), (500.0, 180.0), (750.0, 270.0)] {
        let turned = Settings {
            orientation: [0.0, degrees, 0.0],
            ..front()
        };
        assert_eq!(
            card.render(&spin, time).unwrap(),
            render(&card, &turned),
            "{time} ms"
        );
    }
    assert_eq!(covered(&card.render(&spin, 250.0).unwrap()), 0, "edge on");
    assert_eq!(card.render(&spin, 1000.0).unwrap(), rest, "a full turn");
    let faster = Settings {
        timing: Timing {
            speed: 2.0,
            ..Timing::default()
        },
        ..spin.clone()
    };
    assert_eq!(
        card.render(&faster, 250.0).unwrap(),
        card.render(&spin, 500.0).unwrap(),
        "twice as fast, half the duration"
    );
    // The turn comes after the motion keys' rotation: the marker turns 90° about Z, then 45°
    // about Y.
    let keyed = Settings {
        rotation: vec![MotionKey {
            time: 0,
            value: [0.0, 0.0, 90.0],
        }],
        ..spin.clone()
    };
    let marker = turn(turn(scene(&card, [0.75, 0.75, 0.2]), 2, 90.0), 1, 45.0);
    let q = project(&front(), marker);
    let (x, y) = color_centre(&card.render(&keyed, 125.0).unwrap(), [255, 0, 0, 255]);
    assert!(
        (x - q[0]).abs() < 0.75 && (y - q[1]).abs() < 0.75,
        "{x},{y} {q:?}"
    );
}

#[test]
fn model_motion_keys_preserve_order_and_track_limits() {
    let model = white_square();
    let key = |time: i32, x: f32| MotionKey {
        time,
        value: [x, 0.0, 0.0],
    };
    // Position moves the model in scene units: 0.25 is 16 pixels.
    let at_time = |position: Vec<MotionKey>, time: f64| {
        let s = Settings {
            position,
            ..front()
        };
        columns(&model.render(&s, time).unwrap())
    };
    assert_eq!(at_time(vec![], 0.0), (9, 54));
    assert_eq!(at_time(vec![key(0, 0.25)], 700.0), (25, 63));
    let ramp = vec![key(0, 0.0), key(1000, 0.5)];
    assert_eq!(at_time(ramp.clone(), 500.0).0, 25, "half way");
    assert_eq!(
        at_time(ramp.clone(), 1500.0).0,
        41,
        "held after the last key"
    );
    assert_eq!(
        at_time(vec![key(200, 0.25)], 0.0).0,
        25,
        "held before the first"
    );
    assert_eq!(
        at_time(vec![key(200, 0.5), key(1200, 0.0)], 700.0).0,
        25,
        "half way between later keys"
    );
    // Keys run on the output timeline, whatever the playback speed.
    let fast = Settings {
        position: ramp,
        timing: Timing {
            speed: 4.0,
            ..Timing::default()
        },
        ..front()
    };
    assert_eq!(columns(&model.render(&fast, 500.0).unwrap()).0, 25);

    // Rotation keys slerp between Euler orientations.
    let spin = Settings {
        rotation: vec![
            MotionKey {
                time: 0,
                value: [0.0; 3],
            },
            MotionKey {
                time: 1000,
                value: [0.0, 0.0, 90.0],
            },
        ],
        ..front()
    };
    let tipped = Settings {
        orientation: [0.0, 0.0, 45.0],
        ..front()
    };
    assert_eq!(model.render(&spin, 500.0).unwrap(), render(&model, &tipped));
    // Rotation keys turn normals too: 60° off the light is half as bright.
    let mut facing = quad([-1.0, -1.0], [1.0, 1.0], 0.0);
    facing.normals = Some(vec![[0.0, 0.0, 1.0]; 4]);
    let facing = Scene::new().add(facing).model();
    let swung = Settings {
        ambient: 0.0,
        lights: vec![light(0.0, 0.0, 1.0)],
        rotation: vec![MotionKey {
            time: 0,
            value: [0.0, 60.0, 0.0],
        }],
        ..front()
    };
    assert_eq!(gray(&render(&facing, &swung), 32, 32), 188);
    // Scale keys use x as a uniform scale.
    let half = Settings {
        scale: vec![MotionKey {
            time: 0,
            value: [0.5, 9.0, 9.0],
        }],
        ..front()
    };
    let image = render(&model, &half);
    assert_eq!(columns(&image), (21, 42));
    let rows: Vec<u32> = (0..64).filter(|&y| at(&image, 32, y)[3] == 255).collect();
    assert_eq!((rows[0], *rows.last().unwrap()), (21, 42));

    // Setting a key keeps the track in time order and replaces a key at the same time.
    let mut s = front();
    assert_eq!(s.set_key(Track::Position, 500, [1.0, 2.0, 3.0]), 0);
    assert_eq!(s.set_key(Track::Position, 100, [4.0, 5.0, 6.0]), 0);
    assert_eq!(s.set_key(Track::Position, 900, [7.0, 8.0, 9.0]), 2);
    assert_eq!(s.set_key(Track::Position, 500, [0.0, 0.0, 1.0]), 1);
    let times: Vec<i32> = s.track(Track::Position).iter().map(|k| k.time).collect();
    assert_eq!(times, [100, 500, 900]);
    assert_eq!(s.position[1].value, [0.0, 0.0, 1.0]);
    assert_eq!(s.set_key(Track::Scale, 0, [2.0, 3.0, 4.0]), 0);
    assert_eq!(s.scale[0].value, [2.0, 0.0, 0.0], "scale keeps x only");
    assert_eq!(s.set_key(Track::Rotation, 0, [2.0, 3.0, 4.0]), 0);
    assert_eq!(s.track(Track::Rotation)[0].value, [2.0, 3.0, 4.0]);
    // Moving onto another key's time is refused; moving elsewhere reorders.
    let before = s.clone();
    assert_eq!(
        s.move_key(Track::Position, 0, 900).unwrap_err().id,
        issue::KEY_EXISTS
    );
    assert_eq!(s, before);
    assert_eq!(s.move_key(Track::Position, 0, 700), Ok(Some(1)));
    let times: Vec<i32> = s.position.iter().map(|k| k.time).collect();
    assert_eq!(times, [500, 700, 900]);
    assert_eq!(s.position[1].value, [4.0, 5.0, 6.0]);
    assert_eq!(s.move_key(Track::Position, 1, 700), Ok(Some(1)), "in place");
    assert_eq!(s.move_key(Track::Position, 3, 50), Ok(None));
    assert_eq!(s.move_key(Track::Position, 2, 0), Ok(Some(0)));
    assert_eq!(s.position[0].value, [7.0, 8.0, 9.0]);
    assert_eq!(s.remove_key(Track::Position, 0).map(|k| k.time), Some(0));
    assert_eq!(s.remove_key(Track::Position, 5), None);
    assert_eq!(s.track_mut(Track::Scale).len(), 1);
    assert_eq!(s.position.len(), 2);

    // Track limits: 256 keys, strictly increasing whole-millisecond times up to 2,400,000,
    // finite values, and scale x from 0.01 to 100.
    let full: Vec<MotionKey> = (0..256).map(|i| key(i, 0.0)).collect();
    let with = |track: Track, keys: Vec<MotionKey>| {
        let mut s = front();
        *s.track_mut(track) = keys;
        s
    };
    model
        .validate(&with(Track::Rotation, full.clone()))
        .unwrap();
    let mut over = full.clone();
    over.push(key(256, 0.0));
    for track in [Track::Position, Track::Rotation, Track::Scale] {
        assert_eq!(error(&model, &with(track, over.clone())), issue::KEY_COUNT);
    }
    let bad = [
        vec![key(-1, 0.0)],
        vec![key(5, 0.0), key(5, 0.0)],
        vec![key(5, 0.0), key(4, 0.0)],
        vec![key(2_400_001, 0.0)],
        vec![MotionKey {
            time: 0,
            value: [0.0, f32::NAN, 0.0],
        }],
    ];
    for keys in bad {
        assert_eq!(
            error(&model, &with(Track::Position, keys.clone())),
            issue::MOTION_KEY,
            "{keys:?}"
        );
    }
    model
        .validate(&with(
            Track::Position,
            vec![key(0, 1e6), key(2_400_000, 0.0)],
        ))
        .unwrap();
    for x in [0.009, 100.01] {
        assert_eq!(
            error(&model, &with(Track::Scale, vec![key(0, x)])),
            issue::SCALE_KEY,
            "{x}"
        );
    }
    let mut odd = key(0, 0.01);
    odd.value[1] = 1e9;
    model
        .validate(&with(Track::Scale, vec![odd, key(1, 100.0)]))
        .unwrap();
}

#[test]
fn model_view_pans_by_screen_pixels() {
    let s = front();
    // 64 pixels across a framing of 1: 16 pixels is 0.25.
    let moved = move_in_view(&s, [0.0; 3], 16.0, 8.0);
    assert!(close(moved, [0.25, -0.125, 0.0]), "{moved:?}");
    let side = Settings {
        yaw: 90.0,
        framing: 2.0,
        ..front()
    };
    let moved = move_in_view(&side, [1.0, 1.0, 1.0], 32.0, 0.0);
    assert!(close(moved, [1.0, 1.0, 0.0]), "{moved:?}");
    let wide = Settings {
        width: 128,
        ..front()
    };
    let moved = move_in_view(&wide, [0.0; 3], 16.0, 0.0);
    assert!(
        close(moved, [0.25, 0.0, 0.0]),
        "the shorter side sets the scale"
    );
    let q = project(&s, move_in_view(&s, [0.1, 0.2, 0.0], 5.0, -3.0));
    let p = project(&s, [0.1, 0.2, 0.0]);
    assert!((q[0] - p[0] - 5.0).abs() < 1e-4 && (q[1] - p[1] + 3.0).abs() < 1e-4);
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
