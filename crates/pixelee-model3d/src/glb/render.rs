// SPDX-License-Identifier: GPL-2.0-only

//! Orthographic rasteriser for a posed model: sRGB textures, up to four lights, BVH shadows and a
//! ground shadow catcher.

use super::bvh::Bvh;
use super::issue::{self, Result, require};
use super::math::{Vec3, add, cross, dot, euler, length, rotate, scale, sub, unit};
use super::{Material, Model, Primitive, Timing, texture::Image};

/// Most lights a scene may hold.
pub const MAX_LIGHTS: usize = 4;
/// The longest range without a clip, in milliseconds.
pub const MAX_REST_DURATION: f64 = 600_000.0;

/// A directional or point light. Colors are linear.
#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub enabled: bool,
    pub point: bool,
    pub color: Vec3,
    pub intensity: f32,
    pub position: Vec3,
    pub range: f32,
    /// Degrees around Y, for directional lights.
    pub azimuth: f32,
    /// Degrees above the horizon, for directional lights.
    pub elevation: f32,
}

impl Default for Light {
    fn default() -> Self {
        Self {
            enabled: true,
            point: false,
            color: [1.0; 3],
            intensity: 0.8,
            position: [1.0; 3],
            range: 3.0,
            azimuth: 35.0,
            elevation: 50.0,
        }
    }
}

impl Light {
    /// True when the light is on, has intensity and some color.
    pub fn active(&self) -> bool {
        self.enabled && self.intensity > 0.0 && self.color.iter().any(|&c| c > 0.0)
    }
}

/// The unit direction toward a directional light.
pub fn light_direction(light: &Light) -> Vec3 {
    let (yaw, pitch) = (light.azimuth.to_radians(), light.elevation.to_radians());
    [
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    ]
}

/// What the renderer needs: model placement, camera, output size, lighting and the clip time.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Euler angles in degrees.
    pub orientation: Vec3,
    pub model_scale: f32,
    /// Puts the pivot at the bottom of the model instead of its centre.
    pub base_pivot: bool,
    pub yaw: f32,
    pub pitch: f32,
    pub target: Vec3,
    /// The world size that fits the shorter output side.
    pub framing: f32,
    pub width: u32,
    pub height: u32,
    pub ambient: f32,
    pub shadow_strength: f32,
    pub ground_shadow: bool,
    pub lights: Vec<Light>,
    /// `None` shows the rest pose.
    pub clip: Option<usize>,
    pub timing: Timing,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            orientation: [0.0; 3],
            model_scale: 1.0,
            base_pivot: false,
            yaw: 45.0,
            pitch: 30.0,
            target: [0.0; 3],
            framing: 1.0,
            width: 64,
            height: 64,
            ambient: 0.35,
            shadow_strength: 1.0,
            ground_shadow: true,
            lights: vec![Light::default()],
            clip: None,
            timing: Timing::default(),
        }
    }
}

/// The camera's right, up and front axes; front points from the target toward the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axes {
    pub right: Vec3,
    pub up: Vec3,
    pub front: Vec3,
}

pub fn camera(s: &Settings) -> Axes {
    let (yaw, pitch) = (s.yaw.to_radians(), s.pitch.to_radians());
    let front = [
        yaw.sin() * pitch.cos(),
        pitch.sin(),
        yaw.cos() * pitch.cos(),
    ];
    let right = [yaw.cos(), 0.0, -yaw.sin()];
    Axes {
        right,
        up: cross(front, right),
        front,
    }
}

fn project_with(s: &Settings, axes: &Axes, point: Vec3) -> Vec3 {
    let v = sub(point, s.target);
    let pixels = s.width.min(s.height) as f32 / s.framing;
    [
        s.width as f32 * 0.5 + dot(v, axes.right) * pixels,
        s.height as f32 * 0.5 - dot(v, axes.up) * pixels,
        dot(v, axes.front),
    ]
}

/// True when these settings draw a ground shadow: it is on, shadows have strength and a lit
/// light, and the camera looks down.
pub fn ground_catcher_visible(s: &Settings) -> bool {
    s.ground_shadow
        && s.shadow_strength > 0.0
        && s.lights.iter().any(Light::active)
        && camera(s).front[1] > 1e-3
}

/// A point's pixel position and its depth toward the camera.
pub fn project(s: &Settings, point: Vec3) -> Vec3 {
    project_with(s, &camera(s), point)
}

pub fn srgb_to_linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(x: f32) -> u8 {
    let value = if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    // The cast saturates, so values outside 0..1 need no clamp.
    (value * 255.0).round() as u8
}

fn nearest(x: f32, size: u32, wrap: u32) -> usize {
    let x = match wrap {
        10497 => x - x.floor(),
        33648 => 1.0 - ((x.abs() % 2.0) - 1.0).abs(),
        _ => x,
    };
    ((x.clamp(0.0, 1.0) * size as f32) as usize).min(size as usize - 1)
}

/// The linear base color at `uv`, with the texture's transform and wrapping.
pub fn base_color(material: &Material, uv: [f32; 2]) -> [f32; 4] {
    let mut color = material.base_color;
    if let Some(texture) = &material.texture {
        let (a, b) = (texture.rotation.cos(), texture.rotation.sin());
        let (x, y) = (uv[0] * texture.scale[0], uv[1] * texture.scale[1]);
        let u = texture.offset[0] + a * x - b * y;
        let v = texture.offset[1] + b * x + a * y;
        let image = &texture.image;
        let px = nearest(u, image.width, texture.wrap_s);
        let py = nearest(v, image.height, texture.wrap_t);
        let at = (py * image.width as usize + px) * 4;
        let texel = &image.rgba[at..at + 4];
        for c in 0..3 {
            color[c] *= srgb_to_linear(f32::from(texel[c]) / 255.0);
        }
        color[3] *= f32::from(texel[3]) / 255.0;
    }
    color
}

/// One placed primitive in scene space.
pub(crate) struct PosedMesh<'a> {
    pub primitive: &'a Primitive,
    pub positions: Vec<Vec3>,
    /// Zero where the primitive has no normals.
    pub normals: Vec<Vec3>,
    pub flipped: bool,
}

#[derive(Clone, Copy)]
struct Hit {
    mesh: usize,
    tri: usize,
    point: Vec3,
    shadow_point: Vec3,
    normal: Vec3,
    face_normal: Vec3,
    color: [f32; 4],
    unlit: bool,
}

/// Distance-dependent constants for shadow rays.
struct ShadowScale {
    bias: f32,
    det_epsilon: f32,
}

fn finite(v: Vec3) -> bool {
    v.iter().all(|x| x.is_finite())
}

impl Model {
    /// Checks render settings against the supported ranges.
    pub fn validate(&self, s: &Settings) -> Result<()> {
        require(
            (8..=512).contains(&s.width) && (8..=512).contains(&s.height),
            issue::OUTPUT_SIZE,
        )?;
        let t = &s.timing;
        let limit = match s.clip {
            None => MAX_REST_DURATION,
            Some(clip) => self
                .clips()
                .get(clip)
                .map_or(-1.0, |c| f64::from(c.duration)),
        };
        require(
            t.start >= 0.0
                && t.end > t.start
                && t.end <= limit
                && (0.25..=4.0).contains(&t.speed)
                && (1..=60).contains(&t.fps)
                && (0..=256).contains(&t.export_frames),
            issue::ANIMATION_SETTINGS,
        )?;
        require(
            finite(s.orientation)
                && finite(s.target)
                && s.yaw.is_finite()
                && s.pitch.abs() <= 75.0
                && (1e-12..=1e15).contains(&s.framing)
                && (0.01..=100.0).contains(&s.model_scale)
                && (0.0..=2.0).contains(&s.ambient),
            issue::MODEL_SETTINGS,
        )?;
        require(
            (0.0..=1.0).contains(&s.shadow_strength),
            issue::LIGHTING_SETTINGS,
        )?;
        require(s.lights.len() <= MAX_LIGHTS, issue::LIGHT_COUNT)?;
        for light in &s.lights {
            require(
                finite(light.position)
                    && finite(light.color)
                    && (0.0..=8.0).contains(&light.intensity)
                    && light.range > 0.0
                    && light.range <= 1000.0
                    && light.azimuth.is_finite()
                    && light.elevation.is_finite(),
                issue::LIGHTING_SETTINGS,
            )?;
        }
        Ok(())
    }

    /// Poses the model for `time` on the output timeline, normalised to unit size around its
    /// rest centre, oriented and scaled.
    fn scene_pose(
        &self,
        s: &Settings,
        time: f64,
        canceled: &dyn Fn() -> bool,
    ) -> Result<Vec<PosedMesh<'_>>> {
        let t = &s.timing;
        let source = ((t.start + time * t.speed).clamp(t.start, t.end) / 1000.0) as f32;
        let bounds = self.bounds();
        let origin = scale(add(bounds.min, bounds.max), 0.5);
        let extent = length(sub(bounds.max, bounds.min)).max(1e-9);
        let orientation = euler(s.orientation);
        let pivot = if s.base_pivot {
            [0.0, (bounds.min[1] - origin[1]) / extent, 0.0]
        } else {
            [0.0; 3]
        };
        let posed = self.pose_cancellable(s.clip, source, canceled)?;
        Ok(posed
            .into_iter()
            .map(|p| {
                let primitive = &self.primitives()[p.primitive];
                let positions = p
                    .positions
                    .iter()
                    .map(|&v| {
                        let local = sub(scale(sub(v, origin), 1.0 / extent), pivot);
                        add(scale(rotate(orientation, local), s.model_scale), pivot)
                    })
                    .collect();
                let normals = if p.normals.is_empty() {
                    vec![[0.0; 3]; primitive.positions.len()]
                } else {
                    p.normals.iter().map(|&n| rotate(orientation, n)).collect()
                };
                PosedMesh {
                    primitive,
                    positions,
                    normals,
                    flipped: p.flipped,
                }
            })
            .collect())
    }

    /// Renders the model at `time` milliseconds on the output timeline.
    pub fn render(&self, s: &Settings, time: f64) -> Result<Image> {
        self.render_cancellable(s, time, &|| false)
    }

    pub fn render_cancellable(
        &self,
        s: &Settings,
        time: f64,
        canceled: &dyn Fn() -> bool,
    ) -> Result<Image> {
        self.validate(s)?;
        let (width, height) = (s.width as usize, s.height as usize);
        let mut rgba = vec![0u8; width * height * 4];
        let mut depth = vec![f32::NEG_INFINITY; width * height];
        let mut hits: Vec<Option<Hit>> = vec![None; width * height];
        let axes = camera(s);
        let meshes = self.scene_pose(s, time, canceled)?;
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for (m, mesh) in meshes.iter().enumerate() {
            for p in &mesh.positions {
                require(
                    p.iter()
                        .all(|x| x.is_finite() && x.abs() < super::MAX_COORDINATE),
                    issue::COORDINATES,
                )?;
                low = [0, 1, 2].map(|k| low[k].min(p[k]));
                high = [0, 1, 2].map(|k| high[k].max(p[k]));
            }
            rasterize(s, &axes, m, mesh, &mut depth, &mut hits, canceled)?;
        }

        let any_light = s.lights.iter().any(Light::active);
        let shadows = s.shadow_strength > 0.0 && any_light;
        let posed = low[0] <= high[0];
        let extent = if posed {
            length(sub(high, low)).max(1e-12)
        } else {
            1.0
        };
        let bvh = if shadows {
            Bvh::build(&meshes, extent, canceled)?
        } else {
            Bvh::default()
        };
        let shadow = ShadowScale {
            bias: (1e-4 * extent).max(1e-12),
            det_epsilon: (1e-12 * extent * extent).max(1e-24),
        };
        let ground = ground_catcher_visible(s);
        let ground_y = if posed { low[1] } else { 0.0 };
        let inv_scale = s.framing / s.width.min(s.height) as f32;

        for y in 0..height {
            if y.is_multiple_of(8) {
                require(!canceled(), issue::CANCELED)?;
            }
            let v = (height as f32 * 0.5 - (y as f32 + 0.5)) * inv_scale;
            for x in 0..width {
                let index = y * width + x;
                let pixel = &mut rgba[index * 4..index * 4 + 4];
                if let Some(hit) = &hits[index] {
                    let light = if hit.unlit {
                        [1.0; 3]
                    } else {
                        illuminate(s, &meshes, &bvh, &shadow, hit)
                    };
                    for c in 0..3 {
                        pixel[c] = linear_to_srgb(hit.color[c] * light[c]);
                    }
                    pixel[3] = 255;
                } else if ground {
                    let u = (x as f32 + 0.5 - width as f32 * 0.5) * inv_scale;
                    let along = (ground_y - s.target[1] - axes.right[1] * u - axes.up[1] * v)
                        / axes.front[1];
                    let point = add(
                        add(add(s.target, scale(axes.right, u)), scale(axes.up, v)),
                        scale(axes.front, along),
                    );
                    pixel[3] = ground_alpha(s, &meshes, &bvh, &shadow, ground_y, point);
                }
            }
        }
        Ok(Image {
            width: s.width,
            height: s.height,
            rgba,
        })
    }
}

fn edge(a: Vec3, b: Vec3, p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn rasterize(
    s: &Settings,
    axes: &Axes,
    m: usize,
    mesh: &PosedMesh,
    depth: &mut [f32],
    hits: &mut [Option<Hit>],
    canceled: &dyn Fn() -> bool,
) -> Result<()> {
    require(!canceled(), issue::CANCELED)?;
    let (width, height) = (s.width as usize, s.height as usize);
    let screen: Vec<Vec3> = mesh
        .positions
        .iter()
        .map(|&p| project_with(s, axes, p))
        .collect();
    let primitive = mesh.primitive;
    let material = &primitive.material;
    let uv = |i: usize| primitive.uvs.get(i).copied().unwrap_or([0.0; 2]);
    for (t, tri) in primitive.indices.chunks_exact(3).enumerate() {
        if t.is_multiple_of(256) {
            require(!canceled(), issue::CANCELED)?;
        }
        let [ia, ib, ic] = [0, 1, 2].map(|k| tri[k] as usize);
        let (a, b, c) = (screen[ia], screen[ib], screen[ic]);
        require(finite(a) && finite(b) && finite(c), issue::POSE_RANGE)?;
        let area = edge(a, b, [c[0], c[1]]);
        let back = (area > 0.0) != mesh.flipped;
        if !area.is_finite() || area.abs() < 1e-8 || (back && !material.double_sided) {
            continue;
        }
        let lower = |a: f32, b: f32, c: f32, size: usize| {
            a.min(b).min(c).floor().clamp(0.0, size as f32) as usize
        };
        let upper = |a: f32, b: f32, c: f32, size: usize| {
            a.max(b).max(c).ceil().clamp(0.0, size as f32) as usize
        };
        let (x0, x1) = (
            lower(a[0], b[0], c[0], width),
            upper(a[0], b[0], c[0], width),
        );
        let (y0, y1) = (
            lower(a[1], b[1], c[1], height),
            upper(a[1], b[1], c[1], height),
        );
        let (pa, pb, pc) = (mesh.positions[ia], mesh.positions[ib], mesh.positions[ic]);
        let mut face = unit(cross(sub(pb, pa), sub(pc, pa)));
        if mesh.flipped {
            face = scale(face, -1.0);
        }
        let face_normal = if back { scale(face, -1.0) } else { face };
        let sign = if back { -1.0 } else { 1.0 };
        let (na, nb, nc) = (
            scale(mesh.normals[ia], sign),
            scale(mesh.normals[ib], sign),
            scale(mesh.normals[ic], sign),
        );
        for y in y0..y1 {
            if y.is_multiple_of(32) {
                require(!canceled(), issue::CANCELED)?;
            }
            for x in x0..x1 {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let u = edge(b, c, p) / area;
                let v = edge(c, a, p) / area;
                let w = 1.0 - u - v;
                if u.min(v).min(w) < -1e-6 {
                    continue;
                }
                let z = a[2] * u + b[2] * v + c[2] * w;
                let index = y * width + x;
                if z <= depth[index] {
                    continue;
                }
                let (ua, ub, uc) = (uv(ia), uv(ib), uv(ic));
                let coord = [0, 1].map(|k| ua[k] * u + ub[k] * v + uc[k] * w);
                let color = base_color(material, coord);
                if material.masked && color[3] < material.cutoff {
                    continue;
                }
                let blended = add(add(scale(na, u), scale(nb, v)), scale(nc, w));
                let normal = if dot(blended, blended) == 0.0 {
                    face_normal
                } else {
                    unit(blended)
                };
                let point = add(add(scale(pa, u), scale(pb, v)), scale(pc, w));
                // Lift the shadow ray origin toward the smooth surface the normals describe, so
                // coarse convex meshes do not shadow themselves along the terminator.
                let lift = |corner: Vec3, n: Vec3, weight: f32| {
                    scale(n, weight * dot(sub(corner, point), n).max(0.0))
                };
                let shadow_point = add(
                    add(add(point, lift(pa, na, u)), lift(pb, nb, v)),
                    lift(pc, nc, w),
                );
                depth[index] = z;
                hits[index] = Some(Hit {
                    mesh: m,
                    tri: t,
                    point,
                    shadow_point,
                    normal,
                    face_normal,
                    color,
                    unlit: material.unlit,
                });
            }
        }
    }
    Ok(())
}

/// The direction toward a light from `point`, its attenuation, and how far a shadow ray goes;
/// `None` when a point light is out of range.
fn toward(light: &Light, point: Vec3, bias: f32) -> Option<(Vec3, f32, f32)> {
    if !light.point {
        return Some((light_direction(light), 1.0, f32::INFINITY));
    }
    let delta = sub(light.position, point);
    let distance = length(delta);
    if distance >= light.range || distance < 1e-9 {
        return None;
    }
    let falloff = 1.0 - distance / light.range;
    Some((
        scale(delta, 1.0 / distance),
        falloff * falloff,
        (distance - bias).max(0.0),
    ))
}

fn illuminate(
    s: &Settings,
    meshes: &[PosedMesh],
    bvh: &Bvh,
    shadow: &ShadowScale,
    hit: &Hit,
) -> Vec3 {
    let mut result = [s.ambient; 3];
    for light in s.lights.iter().filter(|l| l.active()) {
        let Some((direction, attenuation, far)) = toward(light, hit.point, shadow.bias) else {
            continue;
        };
        let ndotl = dot(hit.normal, direction).max(0.0);
        if ndotl <= 0.0 {
            continue;
        }
        let mut lit = 1.0;
        if s.shadow_strength > 0.0 && !bvh.is_empty() && far > 0.0 {
            let origin = add(hit.shadow_point, scale(hit.face_normal, shadow.bias));
            if bvh.occluded(
                meshes,
                shadow.det_epsilon,
                origin,
                direction,
                0.0,
                far,
                Some((hit.mesh, hit.tri)),
            ) {
                lit = 1.0 - s.shadow_strength;
            }
        }
        result = add(
            result,
            scale(light.color, light.intensity * attenuation * ndotl * lit),
        );
    }
    result
}

fn luminance(c: Vec3) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The ground shadow's alpha under `point`: the share of downward light that the model blocks,
/// scaled by the shadow strength.
fn ground_alpha(
    s: &Settings,
    meshes: &[PosedMesh],
    bvh: &Bvh,
    shadow: &ShadowScale,
    ground_y: f32,
    point: Vec3,
) -> u8 {
    let (mut total, mut blocked) = (0.0f32, 0.0f32);
    for light in s.lights.iter().filter(|l| l.active()) {
        let Some((direction, attenuation, far)) = toward(light, point, shadow.bias) else {
            continue;
        };
        let amount = luminance(light.color) * light.intensity * attenuation * direction[1];
        if amount <= 0.0 {
            continue;
        }
        total += amount;
        let origin = [point[0], ground_y, point[2]];
        if far > 0.0
            && bvh.occluded(
                meshes,
                shadow.det_epsilon,
                origin,
                direction,
                0.0,
                far,
                None,
            )
        {
            blocked += amount;
        }
    }
    if total <= 0.0 || blocked <= 0.0 {
        return 0;
    }
    let alpha = (s.shadow_strength * blocked / (s.ambient + total)).clamp(0.0, 1.0);
    (alpha * 255.0).round() as u8
}
