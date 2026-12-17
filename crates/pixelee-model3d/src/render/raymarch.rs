// SPDX-License-Identifier: GPL-2.0-only

//! The preview raymarcher: an orthographic camera marching through the carved volume, giving
//! the Diffuse, Normal and Depth maps.

use pixelee_core::{Depth, Image, Rgba};

use crate::carve::{LinkedSamples, Volume, VolumeCache};
use crate::surface::{DRAWN_ALPHA, DepthTexel, Face};

use super::grid::{GRID_LINE, grid_lines, on_grid_line};
use super::view::{RenderStyle, View};

/// The light direction in screen space.
pub const LIGHT: [f32; 3] = [-0.45, -0.60, 0.66];
/// Voxel edges in Wireframe + Tex.
pub const WIRE_EDGE: Rgba = [14, 165, 233, 255];
/// The smallest render box side used for the map size.
pub const MIN_MAP_DIM: i32 = 24;
/// Cut texels when they are shown.
pub const CUTOUT_TINT: Rgba = [255, 0, 255, 255];
/// The outline in the Diffuse, Normal and Depth maps.
pub const OUTLINE_DIFFUSE: Rgba = [15, 23, 42, 255];
pub const OUTLINE_NORMAL: Rgba = [128, 128, 255, 255];
pub const OUTLINE_DEPTH: Rgba = [28, 28, 28, 255];
/// The colour blended 32 % into Top pixels above another face.
pub const TOP_EDGE_TINT: [f32; 3] = [253.0, 230.0, 138.0];
/// Two hits closer than this are a tie, decided by priority.
pub const DEPTH_TIE: f32 = 0.5;

/// The three preview maps, square and the same size. Pixels no ray hits are transparent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderMaps {
    pub diffuse: Image,
    pub normal: Image,
    pub depth: Image,
}

impl RenderMaps {
    /// The side of each map in pixels.
    pub fn side(&self) -> u16 {
        self.diffuse.width()
    }
}

/// A float colour channel rounded into a byte, as the maps store it. The cast saturates, so
/// values below 0 give 0 and above 255 give 255.
pub fn clamp_byte(v: f32) -> u8 {
    (v + 0.5) as u8
}

/// The luma of a colour in 0..=1; alpha 16 or less is 0.
fn luma(c: Rgba) -> f32 {
    if c[3] <= DRAWN_ALPHA {
        return 0.0;
    }
    (0.299 * f32::from(c[0]) + 0.587 * f32::from(c[1]) + 0.114 * f32::from(c[2])) * (1.0 / 255.0)
}

/// The face's own colour (no fallback), clamped into the face.
fn own_color(samples: &LinkedSamples, face: Face, u: i64, v: i64) -> Rgba {
    if samples.is_linked(face) {
        return samples.color(face, u, v);
    }
    let f = samples.samples().face(face);
    let u = u.clamp(0, i64::from(f.w) - 1) as usize;
    let v = v.clamp(0, i64::from(f.h) - 1) as usize;
    f.color[v * f.w as usize + u]
}

/// The depth used for the Normal gradient and the Depth relief, in 0..=1: the Depth sheet's grey
/// (a hole reads black), or without one the face's own luma.
fn depth_norm(samples: &LinkedSamples, face: Face, u: i64, v: i64) -> f32 {
    if !samples.samples().depth_present() {
        return luma(own_color(samples, face, u, v));
    }
    match samples.depth(face, u, v) {
        DepthTexel::Gray(g) => f32::from(g) * (1.0 / 255.0),
        DepthTexel::Hole => 0.0,
    }
}

/// The half sizes of the Base box in world units: half the largest face side showing each axis.
pub fn box_half_extents(samples: &LinkedSamples) -> [f32; 3] {
    let sizes = samples.sizes();
    let w = |f: Face| sizes.get(f).w;
    let h = |f: Face| sizes.get(f).h;
    let most = |values: [u32; 4]| values.into_iter().max().unwrap_or(1) as f32 * 0.5;
    [
        most([w(Face::Front), w(Face::Back), w(Face::Top), w(Face::Down)]),
        most([h(Face::Front), h(Face::Back), h(Face::Left), h(Face::Right)]),
        most([w(Face::Left), w(Face::Right), h(Face::Top), h(Face::Down)]),
    ]
}

/// The half sizes of the render box: the Base box widened in proportion where depth growth
/// padded the volume.
pub fn render_half_extents(samples: &LinkedSamples, volume: &Volume) -> [f32; 3] {
    let half = box_half_extents(samples);
    let (size, dims) = (volume.size(), volume.box_dims());
    std::array::from_fn(|a| {
        if size[a] > dims[a] {
            half[a] * size[a] as f32 / dims[a] as f32
        } else {
            half[a]
        }
    })
}

/// The map side: twice the largest render box side (at least 24), plus 16.
pub fn map_side(samples: &LinkedSamples, volume: &Volume) -> u16 {
    let half = render_half_extents(samples, volume);
    let most = half
        .iter()
        .map(|h| (h * 2.0) as i32)
        .fold(MIN_MAP_DIM, i32::max);
    (most * 2 + 16) as u16
}

/// One object of a scene.
#[derive(Clone, Copy)]
pub struct SceneObject<'a> {
    pub samples: &'a LinkedSamples<'a>,
    /// Carved from `samples` with the view's pivot.
    pub volume: &'a Volume,
    /// The centre of its Base box in the world, y down.
    pub center: [f32; 3],
    /// A higher priority wins where two surfaces are within [`DEPTH_TIE`].
    pub priority: i32,
    /// Draw the view's panel grids on it.
    pub grids: bool,
}

/// The maps of a scene, with what the preview reports about them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneRender {
    pub maps: RenderMaps,
    /// Hits on cut texels, counted whether or not they are shown.
    pub cutout_px: u32,
    /// The pixels each object won, in input order.
    pub object_px: Vec<u32>,
}

/// The band light for `levels` 2 to 8: n·l made perceptual, rounded to one of the levels and
/// mapped back into 0.55..1.
pub fn band_shade(ndotl: f32, levels: u8) -> f32 {
    let steps = f32::from(levels - 1);
    let perceptual = ndotl.powf(1.0 / 2.2);
    let band = (perceptual * steps).round() / steps;
    0.55 + band.powf(2.2) * 0.45
}

/// Per-object values the march needs.
struct Prepared<'a> {
    object: SceneObject<'a>,
    half: [f32; 3],
    half_r: [f32; 3],
    step: f32,
}

/// Renders the object at the world origin. `volume` must be carved from `samples` with
/// `view.pivot`; [`render_cached`] takes it from a cache.
pub fn render(samples: &LinkedSamples, volume: &Volume, view: &View) -> RenderMaps {
    let object = SceneObject {
        samples,
        volume,
        center: [0.0; 3],
        priority: 0,
        grids: true,
    };
    render_scene(&[object], view).maps
}

/// Renders several objects with one camera framing them all.
pub fn render_scene(objects: &[SceneObject], view: &View) -> SceneRender {
    let prepared: Vec<Prepared> = objects
        .iter()
        .map(|&object| {
            let half = box_half_extents(object.samples);
            let half_r = render_half_extents(object.samples, object.volume);
            let size = object.volume.size();
            let step = (0..3)
                .map(|a| (2.0 * half_r[a]) / size[a] as f32)
                .fold(f32::INFINITY, f32::min)
                * 0.45;
            Prepared {
                object,
                half,
                half_r,
                step,
            }
        })
        .collect();

    // The union of the Base boxes frames the pivot; the render boxes frame the camera. An empty
    // scene (±12 in the C++) gets the smallest map either way.
    let bounds = |half: fn(&Prepared) -> [f32; 3]| -> ([f32; 3], [f32; 3]) {
        let (mut lo, mut hi) = ([0.0_f32; 3], [0.0_f32; 3]);
        for (i, p) in prepared.iter().enumerate() {
            let h = half(p);
            for a in 0..3 {
                let (l, r) = (p.object.center[a] - h[a], p.object.center[a] + h[a]);
                lo[a] = if i == 0 { l } else { lo[a].min(l) };
                hi[a] = if i == 0 { r } else { hi[a].max(r) };
            }
        }
        (lo, hi)
    };
    let (b_lo, b_hi) = bounds(|p| p.half);
    let (r_lo, r_hi) = bounds(|p| p.half_r);
    let half: [f32; 3] = std::array::from_fn(|a| (b_hi[a] - b_lo[a]) * 0.5);
    let half_r: [f32; 3] = std::array::from_fn(|a| (r_hi[a] - r_lo[a]) * 0.5);
    let cam_center: [f32; 3] = std::array::from_fn(|a| (r_hi[a] + r_lo[a]) * 0.5);

    let max_dim = half_r
        .iter()
        .map(|h| (h * 2.0) as i32)
        .fold(MIN_MAP_DIM, i32::max);
    let side = (max_dim * 2 + 16) as u16;
    let blank = || Image::blank(side, side, Depth::Rgba, 0).expect("map side fits an image");
    let mut maps = RenderMaps {
        diffuse: blank(),
        normal: blank(),
        depth: blank(),
    };
    let pixels = usize::from(side) * usize::from(side);
    let mut face_map: Vec<Option<Face>> = vec![None; pixels];
    let mut object_map: Vec<Option<usize>> = vec![None; pixels];
    let several = prepared.len() > 1;
    let mut z_buf = vec![0.0_f32; if several { pixels } else { 0 }];
    let mut z_prio = vec![0_i32; z_buf.len()];
    let mut cutout_px = 0;

    let to_rad = std::f32::consts::PI / 180.0;
    let (yaw, pitch) = (view.yaw as f32 * to_rad, view.pitch as f32 * to_rad);
    let (cy, sy) = (yaw.cos(), yaw.sin());
    let (cp, sp) = (pitch.cos(), pitch.sin());
    // Screen right, screen down and the view direction.
    let (rx_x, rx_y, rz_x) = (-cy, 0.0_f32, sy);
    let (ry_x, ry_y, ry_z) = (sy * sp, cp, cy * sp);
    let (vd_x, vd_y, vd_z) = (sy * cp, -sp, cy * cp);
    let cam_offset: [f32; 3] = std::array::from_fn(|a| {
        ((view.pivot[a] - 50) as f32 * 0.01) * (half[a] * 2.0) + cam_center[a]
    });

    // Grid lines from the first object that takes grids, per face and axis.
    let grid_source = prepared.iter().find(|p| p.object.grids);
    let grids: [Option<(Vec<f32>, Vec<f32>)>; 6] = std::array::from_fn(|f| {
        let grid = view.grids[f];
        let source = grid_source.filter(|_| grid.on)?;
        let size = source.object.samples.size(Face::ALL[f]);
        Some((
            grid_lines(size.w, grid.count_v, grid.spacing_v).unwrap_or_default(),
            grid_lines(size.h, grid.count_h, grid.spacing_h).unwrap_or_default(),
        ))
    });

    let center = f32::from(side) * 0.5;
    let max_depth = max_dim as f32 * 1.732;
    let cam_dist = max_depth * 2.5;
    let near = 1.0_f32;
    let far = cam_dist * 2.0 + max_depth;
    let [lx, ly, lz] = LIGHT;
    let banded = (2..=8).contains(&view.shades);

    for py in 0..side {
        let cam_y = f32::from(py) - center;
        for px in 0..side {
            let cam_x = f32::from(px) - center;
            let wox = (cam_x * rx_x + cam_y * ry_x + cam_offset[0]) - cam_dist * vd_x;
            let woy = (cam_x * rx_y + cam_y * ry_y + cam_offset[1]) - cam_dist * vd_y;
            let woz = (cam_x * rz_x + cam_y * ry_z + cam_offset[2]) - cam_dist * vd_z;
            let pidx = usize::from(py) * usize::from(side) + usize::from(px);

            for (oi, p) in prepared.iter().enumerate() {
                let samples = p.object.samples;
                let volume = p.object.volume;
                let (half, half_r, step) = (p.half, p.half_r, p.step);
                let size = volume.size();
                let sculpted = samples.samples().depth_present();
                let voxel = |q: f32, a: usize| {
                    ((q + half_r[a]) / (2.0 * half_r[a]) * size[a] as f32) as i64
                };
                let solid = |x: i64, y: i64, z: i64| volume.is_solid(x, y, z);
                // The ray origin in the object's own frame.
                let ox = wox - p.object.center[0];
                let oy = woy - p.object.center[1];
                let oz = woz - p.object.center[2];

                let (mut t0, mut t1) = (-1e9_f32, 1e9_f32);
                let mut clip = |orig: f32, dir: f32, h: f32| {
                    if dir.abs() > 1e-5 {
                        let inv = 1.0 / dir;
                        let (mut ta, mut tb) = ((-h - orig) * inv, (h - orig) * inv);
                        if ta > tb {
                            std::mem::swap(&mut ta, &mut tb);
                        }
                        t0 = t0.max(ta);
                        t1 = t1.min(tb);
                        t0 <= t1
                    } else {
                        orig >= -h && orig <= h
                    }
                };
                if !clip(ox, vd_x, half_r[0])
                    || !clip(oy, vd_y, half_r[1])
                    || !clip(oz, vd_z, half_r[2])
                {
                    continue;
                }

                let t_end = far.min(t1);
                let mut t = near.max(t0);
                let mut hit = None;
                while t <= t_end {
                    let mut at = [
                        voxel(ox + t * vd_x, 0),
                        voxel(oy + t * vd_y, 1),
                        voxel(oz + t * vd_z, 2),
                    ];
                    if solid(at[0], at[1], at[2]) {
                        let (mut ta, mut tb) = (t - step, t);
                        for _ in 0..3 {
                            let tm = (ta + tb) * 0.5;
                            let mid = [
                                voxel(ox + tm * vd_x, 0),
                                voxel(oy + tm * vd_y, 1),
                                voxel(oz + tm * vd_z, 2),
                            ];
                            if solid(mid[0], mid[1], mid[2]) {
                                tb = tm;
                                at = mid;
                            } else {
                                ta = tm;
                            }
                        }
                        hit = Some((tb, at));
                        break;
                    }
                    t += step;
                }
                let Some((t_hit, [hx_v, hy_v, hz_v])) = hit else {
                    continue;
                };

                // With several objects the nearer hit wins; a tie goes to a higher priority.
                if several && object_map[pidx].is_some() {
                    if t_hit > z_buf[pidx] + DEPTH_TIE {
                        continue;
                    }
                    if t_hit >= z_buf[pidx] - DEPTH_TIE && p.object.priority <= z_prio[pidx] {
                        continue;
                    }
                }

                let flag = |b: bool| if b { 1.0_f32 } else { 0.0 };
                let mut g = [
                    flag(solid(hx_v - 1, hy_v, hz_v)) - flag(solid(hx_v + 1, hy_v, hz_v)),
                    flag(solid(hx_v, hy_v - 1, hz_v)) - flag(solid(hx_v, hy_v + 1, hz_v)),
                    flag(solid(hx_v, hy_v, hz_v - 1)) - flag(solid(hx_v, hy_v, hz_v + 1)),
                ];
                let length = |g: [f32; 3]| (g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt();
                let len = length(g);
                if len > 1e-4 {
                    g = g.map(|c| c / len);
                } else {
                    g = [
                        (ox + t_hit * vd_x) / half[0],
                        (oy + t_hit * vd_y) / half[1],
                        (oz + t_hit * vd_z) / half[2],
                    ];
                    let len = length(g);
                    g = if len > 1e-4 {
                        g.map(|c| c / len)
                    } else {
                        [0.0, 0.0, 1.0]
                    };
                }
                let [gx, gy, gz] = g;

                let face = if gz.abs() >= gx.abs() && gz.abs() >= gy.abs() {
                    if gz > 0.0 { Face::Front } else { Face::Back }
                } else if gy.abs() >= gx.abs() && gy.abs() >= gz.abs() {
                    if gy < 0.0 { Face::Top } else { Face::Down }
                } else if gx > 0.0 {
                    Face::Right
                } else {
                    Face::Left
                };

                let (hx, hy, hz) = (ox + t_hit * vd_x, oy + t_hit * vd_y, oz + t_hit * vd_z);
                let fs = samples.size(face);
                let map = |q: f32, a: usize, n: u32| {
                    ((q / (2.0 * half[a]) * n as f32) as i64).clamp(0, i64::from(n) - 1)
                };
                let (u, v) = match face {
                    Face::Front => (map(hx + half[0], 0, fs.w), map(hy + half[1], 1, fs.h)),
                    Face::Back => (map(half[0] - hx, 0, fs.w), map(hy + half[1], 1, fs.h)),
                    Face::Left => (map(hz + half[2], 2, fs.w), map(hy + half[1], 1, fs.h)),
                    Face::Right => (map(half[2] - hz, 2, fs.w), map(hy + half[1], 1, fs.h)),
                    Face::Top => (map(hx + half[0], 0, fs.w), map(hz + half[2], 2, fs.h)),
                    Face::Down => (map(hx + half[0], 0, fs.w), map(half[2] - hz, 2, fs.h)),
                };

                let mut claim = |face_map: &mut Vec<Option<Face>>| {
                    face_map[pidx] = Some(face);
                    object_map[pidx] = Some(oi);
                    if several {
                        z_buf[pidx] = t_hit;
                        z_prio[pidx] = p.object.priority;
                    }
                };

                let tex = samples.color(face, u, v);
                if tex[3] <= DRAWN_ALPHA && view.style != RenderStyle::ColoredFaces && view.cutouts
                {
                    cutout_px += 1;
                    if view.show_cutouts {
                        maps.diffuse.set_pixel(px, py, &CUTOUT_TINT);
                        claim(&mut face_map);
                    }
                    continue;
                }

                let d = |du: i64, dv: i64| depth_norm(samples, face, u + du, v + dv);
                let (centre, left, right) = (d(0, 0), d(-1, 0), d(1, 0));
                let (up, down) = (d(0, -1), d(0, 1));
                let grad = if sculpted { 1.45 } else { 0.65 };
                let (du, dv) = ((left - right) * grad, (down - up) * grad);

                let mut cn = [
                    gx * rx_x + gy * ry_x + gz * rz_x + du,
                    -(gx * ry_x + gy * ry_y + gz * ry_z) + dv,
                    (gx * vd_x + gy * vd_y + gz * vd_z).abs() + 0.15,
                ];
                let n_len = length(cn);
                if n_len > 1e-4 {
                    cn = cn.map(|c| c / n_len);
                }
                let [cnx, cny, cnz] = cn;
                let channel = |c: f32| clamp_byte((c * 0.5 + 0.5) * 255.0);
                let normal = [channel(cnx), channel(cny), channel(cnz), 255];

                let t_rel = t_hit - cam_dist;
                let norm_z = ((t_rel + max_depth * 0.5) / max_depth).clamp(0.0, 1.0);
                let relief = (centre - 0.5) * if sculpted { 0.35 } else { 0.14 };
                let level = clamp_byte(35.0 + (norm_z + relief).clamp(0.0, 1.0) * 215.0);
                let depth = [level, level, level, 255];

                let ndotl = (cnx * lx + (-cny) * ly + cnz * lz).max(0.0);
                // n·l is at most |LIGHT| < 1, so the shade stays in 0.84..1.
                let shade = 0.84 + ndotl * 0.16;
                let pixel_shade = if banded {
                    band_shade(ndotl, view.shades)
                } else {
                    shade
                };
                let scaled = |c: Rgba, k: f32| {
                    [
                        clamp_byte(f32::from(c[0]) * k),
                        clamp_byte(f32::from(c[1]) * k),
                        clamp_byte(f32::from(c[2]) * k),
                        255,
                    ]
                };
                let mut diffuse = match view.style {
                    RenderStyle::TexturedLit => scaled(tex, pixel_shade),
                    RenderStyle::TexturedFlat => [tex[0], tex[1], tex[2], 255],
                    RenderStyle::ColoredFaces => {
                        // As the C++, any count of 2 or more takes the band shade's value.
                        let k = if view.shades >= 2 {
                            pixel_shade
                        } else {
                            0.75 + ndotl * 0.25
                        };
                        scaled(face.color(), k)
                    }
                    RenderStyle::NormalShaded => normal,
                    RenderStyle::DepthShaded => depth,
                    RenderStyle::WireframeTex => {
                        // Outside the grid is empty, so voxels on its border are edges too.
                        let edge = !solid(hx_v - 1, hy_v, hz_v)
                            || !solid(hx_v + 1, hy_v, hz_v)
                            || !solid(hx_v, hy_v - 1, hz_v)
                            || !solid(hx_v, hy_v + 1, hz_v)
                            || !solid(hx_v, hy_v, hz_v - 1)
                            || !solid(hx_v, hy_v, hz_v + 1);
                        if edge {
                            WIRE_EDGE
                        } else {
                            scaled(tex, pixel_shade * 0.75)
                        }
                    }
                };
                if p.object.grids
                    && let Some((x_lines, y_lines)) = &grids[face.index()]
                    && (x_lines.iter().any(|&l| on_grid_line(u, l))
                        || y_lines.iter().any(|&l| on_grid_line(v, l)))
                {
                    diffuse = GRID_LINE;
                }
                maps.diffuse.set_pixel(px, py, &diffuse);
                maps.normal.set_pixel(px, py, &normal);
                maps.depth.set_pixel(px, py, &depth);
                claim(&mut face_map);
            }
        }
    }

    let mut object_px = vec![0; prepared.len()];
    for o in object_map.iter().flatten() {
        object_px[*o] += 1;
    }
    if view.outline {
        draw_outline(&mut maps, &face_map);
    }
    SceneRender {
        maps,
        cutout_px,
        object_px,
    }
}

/// The outline pass, inside the outermost ring: empty pixels next to a hit take the outline
/// colours, and Top pixels above another face are tinted.
fn draw_outline(maps: &mut RenderMaps, face_map: &[Option<Face>]) {
    let side = usize::from(maps.side());
    for y in 1..side.saturating_sub(1) {
        for x in 1..side - 1 {
            let i = y * side + x;
            let (px, py) = (x as u16, y as u16);
            match face_map[i] {
                None => {
                    let near = [i - 1, i + 1, i - side, i + side];
                    if near.iter().any(|&n| face_map[n].is_some()) {
                        maps.diffuse.set_pixel(px, py, &OUTLINE_DIFFUSE);
                        maps.normal.set_pixel(px, py, &OUTLINE_NORMAL);
                        maps.depth.set_pixel(px, py, &OUTLINE_DEPTH);
                    }
                }
                Some(Face::Top) => {
                    if face_map[i + side].is_some_and(|f| f != Face::Top) {
                        let cur = maps.diffuse.pixel(px, py).expect("pixel in the map");
                        let blend = |c: u8, t: f32| clamp_byte(f32::from(c) * 0.68 + t * 0.32);
                        let tinted = [
                            blend(cur[0], TOP_EDGE_TINT[0]),
                            blend(cur[1], TOP_EDGE_TINT[1]),
                            blend(cur[2], TOP_EDGE_TINT[2]),
                            255,
                        ];
                        maps.diffuse.set_pixel(px, py, &tinted);
                    }
                }
                Some(_) => {}
            }
        }
    }
}

/// [`render`] with the volume taken from `cache` (carved on a miss) for the view's pivot.
pub fn render_cached(cache: &mut VolumeCache, samples: &LinkedSamples, view: &View) -> RenderMaps {
    let volume = cache.volume(samples, view.pivot);
    render(samples, &volume, view)
}
