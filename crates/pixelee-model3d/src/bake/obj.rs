// SPDX-License-Identifier: GPL-2.0-only

//! Wavefront OBJ and MTL text for carved volumes, textured from the flattened frame.

use std::fmt::Write;

use pixelee_core::Rect;

use crate::carve::{LinkedSamples, Volume};
use crate::render::box_half_extents;
use crate::surface::Face;

/// The one material of an export.
pub const MATERIAL_NAME: &str = "EasymetricMat";
/// The object name when the document has no object groups.
pub const SINGLE_OBJECT_NAME: &str = "EasymetricSculptedModel";

/// One object of an OBJ export.
#[derive(Clone, Copy)]
pub struct ObjPart<'a> {
    /// Written after `o`.
    pub name: &'a str,
    pub samples: &'a LinkedSamples<'a>,
    pub volume: &'a Volume,
    /// The object's face rects in the flattened frame, which is the texture.
    pub rects: [Rect; 6],
    /// Added to every vertex, in OBJ space (y up).
    pub offset: [f32; 3],
}

/// An object name as the OBJ writes it: spaces become underscores.
pub fn obj_object_name(name: &str) -> String {
    name.replace(' ', "_")
}

/// A number as a C++ stream prints it by default: 6 significant digits in the shorter of fixed
/// and exponent form (`%g`), without trailing zeros.
pub fn format_g(v: f32) -> String {
    const DIGITS: i32 = 6;
    let v = f64::from(v);
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.to_owned();
    }
    if !v.is_finite() {
        return if v.is_nan() {
            "nan".to_owned()
        } else if v > 0.0 {
            "inf".to_owned()
        } else {
            "-inf".to_owned()
        };
    }
    let rounded = format!("{:.*e}", (DIGITS - 1) as usize, v);
    let (mantissa, exponent) = rounded.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("exponent digits");
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            s.to_owned()
        }
    };
    if !(-4..DIGITS).contains(&exponent) {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    } else {
        trim(&format!("{:.*}", (DIGITS - 1 - exponent) as usize, v))
    }
}

/// The running 1-based vertex, texture and normal indices across the objects of one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjIndices {
    pub v: u32,
    pub vt: u32,
    pub vn: u32,
}

impl Default for ObjIndices {
    fn default() -> Self {
        Self { v: 1, vt: 1, vn: 1 }
    }
}

/// Writes one quad per exposed voxel face of `part`, each with four texture coordinates in its
/// face rect of the `atlas` (width, height) and one normal.
pub fn write_obj_mesh(out: &mut String, part: &ObjPart, atlas: (u32, u32), idx: &mut ObjIndices) {
    let (samples, volume) = (part.samples, part.volume);
    let atlas_w = (atlas.0 as f32).max(1.0);
    let atlas_h = (atlas.1 as f32).max(1.0);
    let [half_x, half_y, half_z] = box_half_extents(samples);
    let size = volume.size();
    let dims = volume.box_dims();
    let pad = volume.pad();
    let [pad_x, pad_y, pad_z] = pad.map(i64::from);
    // A padded volume keeps the Base box at its size; bumps stick out past it.
    let span: [i64; 3] =
        std::array::from_fn(|a| i64::from(if pad[a] > 0 { dims[a] } else { size[a] }));
    let [span_x, span_y, span_z] = span;
    let cell = [
        (2.0 * half_x) / span_x as f32,
        (2.0 * half_y) / span_y as f32,
        (2.0 * half_z) / span_z as f32,
    ];
    let [ox, oy, oz] = part.offset;
    let frac = |n: i64, d: i64| (n as f32 / d as f32).clamp(0.0, 1.0);
    let flip = |n: i64, d: i64| (1.0 - n as f32 / d as f32).clamp(0.0, 1.0);

    let mut quad = |face: Face, corners: [[f32; 3]; 4], normal: [f32; 3], uv: [f32; 4]| {
        let rect = part.rects[face.index()];
        let fs = samples.size(face);
        let (fw, fh) = (fs.w as f32, fs.h as f32);
        let [u_old0, v_old0, u_old1, v_old1] = uv;
        let u0 = (rect.x as f32 + u_old0 * fw) / atlas_w;
        let u1 = (rect.x as f32 + u_old1 * fw) / atlas_w;
        let v0 = 1.0 - (rect.y as f32 + (1.0 - v_old0) * fh) / atlas_h;
        let v1 = 1.0 - (rect.y as f32 + (1.0 - v_old1) * fh) / atlas_h;
        for [x, y, z] in corners {
            let _ = writeln!(
                out,
                "v {} {} {}",
                format_g(x + ox),
                format_g(y + oy),
                format_g(z + oz)
            );
        }
        for (u, v) in [(u0, v0), (u1, v0), (u1, v1), (u0, v1)] {
            let _ = writeln!(out, "vt {} {}", format_g(u), format_g(v));
        }
        let [nx, ny, nz] = normal.map(format_g);
        let _ = writeln!(out, "vn {nx} {ny} {nz}");
        let corner = |k: u32| format!("{}/{}/{}", idx.v + k, idx.vt + k, idx.vn);
        let _ = writeln!(
            out,
            "f {} {} {} {}",
            corner(0),
            corner(1),
            corner(2),
            corner(3)
        );
        idx.v += 4;
        idx.vt += 4;
        idx.vn += 1;
    };

    let solid = |x: i64, y: i64, z: i64| volume.is_solid(x, y, z);
    let [sx, sy, sz] = size.map(i64::from);
    for vy in 0..sy {
        let y_max = half_y - (vy - pad_y) as f32 * cell[1];
        let y_min = half_y - (vy + 1 - pad_y) as f32 * cell[1];
        for vz in 0..sz {
            let z_min = -half_z + (vz - pad_z) as f32 * cell[2];
            let z_max = -half_z + (vz + 1 - pad_z) as f32 * cell[2];
            for vx in 0..sx {
                if !solid(vx, vy, vz) {
                    continue;
                }
                let x_min = -half_x + (vx - pad_x) as f32 * cell[0];
                let x_max = -half_x + (vx + 1 - pad_x) as f32 * cell[0];
                // Rows run down the face, so v is flipped: 1 − row ÷ span, clamped for bumps.
                let rows_y = [flip(vy + 1 - pad_y, span_y), flip(vy - pad_y, span_y)];
                if !solid(vx, vy, vz + 1) {
                    quad(
                        Face::Front,
                        [
                            [x_min, y_min, z_max],
                            [x_max, y_min, z_max],
                            [x_max, y_max, z_max],
                            [x_min, y_max, z_max],
                        ],
                        [0.0, 0.0, 1.0],
                        [
                            frac(vx - pad_x, span_x),
                            rows_y[0],
                            frac(vx + 1 - pad_x, span_x),
                            rows_y[1],
                        ],
                    );
                }
                if !solid(vx, vy, vz - 1) {
                    quad(
                        Face::Back,
                        [
                            [x_max, y_min, z_min],
                            [x_min, y_min, z_min],
                            [x_min, y_max, z_min],
                            [x_max, y_max, z_min],
                        ],
                        [0.0, 0.0, -1.0],
                        [
                            frac(span_x - 1 - (vx - pad_x), span_x),
                            rows_y[0],
                            frac(span_x - (vx - pad_x), span_x),
                            rows_y[1],
                        ],
                    );
                }
                if !solid(vx, vy - 1, vz) {
                    quad(
                        Face::Top,
                        [
                            [x_min, y_max, z_max],
                            [x_max, y_max, z_max],
                            [x_max, y_max, z_min],
                            [x_min, y_max, z_min],
                        ],
                        [0.0, 1.0, 0.0],
                        [
                            frac(vx - pad_x, span_x),
                            flip(vz + 1 - pad_z, span_z),
                            frac(vx + 1 - pad_x, span_x),
                            flip(vz - pad_z, span_z),
                        ],
                    );
                }
                if !solid(vx, vy + 1, vz) {
                    quad(
                        Face::Down,
                        [
                            [x_min, y_min, z_min],
                            [x_max, y_min, z_min],
                            [x_max, y_min, z_max],
                            [x_min, y_min, z_max],
                        ],
                        [0.0, -1.0, 0.0],
                        [
                            frac(vx - pad_x, span_x),
                            flip(span_z - (vz - pad_z), span_z),
                            frac(vx + 1 - pad_x, span_x),
                            flip(span_z - 1 - (vz - pad_z), span_z),
                        ],
                    );
                }
                if !solid(vx + 1, vy, vz) {
                    quad(
                        Face::Right,
                        [
                            [x_max, y_min, z_max],
                            [x_max, y_min, z_min],
                            [x_max, y_max, z_min],
                            [x_max, y_max, z_max],
                        ],
                        [1.0, 0.0, 0.0],
                        [
                            frac(span_z - 1 - (vz - pad_z), span_z),
                            rows_y[0],
                            frac(span_z - (vz - pad_z), span_z),
                            rows_y[1],
                        ],
                    );
                }
                if !solid(vx - 1, vy, vz) {
                    quad(
                        Face::Left,
                        [
                            [x_min, y_min, z_min],
                            [x_min, y_min, z_max],
                            [x_min, y_max, z_max],
                            [x_min, y_max, z_min],
                        ],
                        [-1.0, 0.0, 0.0],
                        [
                            frac(vz - pad_z, span_z),
                            rows_y[0],
                            frac(vz + 1 - pad_z, span_z),
                            rows_y[1],
                        ],
                    );
                }
            }
        }
    }
}

/// The OBJ file: header, material library and material, then each part as `o <name>` and its
/// mesh, with indices running across the parts.
pub fn obj_text(mtl_file: &str, atlas: (u32, u32), parts: &[ObjPart]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Aseprite 2.0 Easymetric Sculpted 3D Model");
    let _ = writeln!(out, "mtllib {mtl_file}");
    let _ = writeln!(out, "usemtl {MATERIAL_NAME}");
    let mut idx = ObjIndices::default();
    for part in parts {
        let _ = writeln!(out, "o {}", part.name);
        write_obj_mesh(&mut out, part, atlas, &mut idx);
    }
    out
}

/// The MTL file: one unlit material textured with `texture_file`.
pub fn mtl_text(texture_file: &str) -> String {
    format!(
        "# Aseprite 2.0 Easymetric Material\n\
         newmtl {MATERIAL_NAME}\n\
         Ka 1.000 1.000 1.000\n\
         Kd 1.000 1.000 1.000\n\
         Ks 0.000 0.000 0.000\n\
         d 1.0\n\
         illum 1\n\
         map_Kd {texture_file}\n"
    )
}

#[cfg(test)]
mod tests {
    use pixelee_core::{Depth, Image};

    use super::*;
    use crate::carve::{PIVOT_CENTER, carve};
    use crate::surface::{FaceSizes, SheetImage, SheetInputs, SurfaceSamples};

    #[test]
    fn format_g_prints_like_a_cpp_stream() {
        let cases: [(f32, &str); 16] = [
            (0.0, "0"),
            (-0.0, "-0"),
            (1.0, "1"),
            (-2.5, "-2.5"),
            (0.5, "0.5"),
            (1.0 / 3.0, "0.333333"),
            (123456.0, "123456"),
            (100000.0, "100000"),
            (1234567.0, "1.23457e+06"),
            (0.0001, "0.0001"),
            (0.000_123_456_79, "0.000123457"),
            (0.00001, "1e-05"),
            (-0.0000125, "-1.25e-05"),
            (f32::NAN, "nan"),
            (f32::INFINITY, "inf"),
            (f32::NEG_INFINITY, "-inf"),
        ];
        for (value, text) in cases {
            assert_eq!(format_g(value), text, "{value}");
        }
        assert_eq!(format_g(3.0e20), "3e+20");
    }

    /// An 8 cube textured on every face, its face rects and its sheet size.
    fn cube() -> (SurfaceSamples, [Rect; 6], (u32, u32)) {
        let layout = FaceSizes::uniform(8, 8).layout();
        let rects = Face::ALL.map(|face| layout.face_rect(face));
        let size = layout.sheet_size();
        let mut image = Image::blank(size.w as u16, size.h as u16, Depth::Rgba, 0).unwrap();
        for r in rects {
            for y in r.y..r.y + i32::from(r.h) {
                for x in r.x..r.x + i32::from(r.w) {
                    image.set_pixel(x as u16, y as u16, &[200, 100, 50, 255]);
                }
            }
        }
        let texture = SheetImage::new(image, 0, 0).unwrap();
        let inputs = SheetInputs {
            base_layer: false,
            base: None,
            texture: Some(&texture),
            depth: None,
        };
        (
            SurfaceSamples::sample(&inputs, &rects),
            rects,
            (size.w, size.h),
        )
    }

    /// The ten lines of one quad: four vertices, four texture coordinates in face rect
    /// columns `u` and rows `v` (top to bottom), the normal and the face line.
    #[allow(clippy::too_many_arguments)]
    fn quad_lines(
        corners: [[f32; 3]; 4],
        rect: Rect,
        atlas: (u32, u32),
        u: [f32; 2],
        v: [f32; 2],
        normal: &str,
        first: u32,
        vn: u32,
    ) -> Vec<String> {
        let tu = |x: f32| format_g((rect.x as f32 + x) / atlas.0 as f32);
        let tv = |y: f32| format_g(1.0 - (rect.y as f32 + y) / atlas.1 as f32);
        let mut lines: Vec<String> = corners
            .iter()
            .map(|c| format!("v {} {} {}", c[0], c[1], c[2]))
            .collect();
        for (x, y) in [(u[0], v[0]), (u[1], v[0]), (u[1], v[1]), (u[0], v[1])] {
            lines.push(format!("vt {} {}", tu(x), tv(y)));
        }
        lines.push(format!("vn {normal}"));
        let k = |i: u32| format!("{}/{}/{vn}", first + i, first + i);
        lines.push(format!("f {} {} {} {}", k(0), k(1), k(2), k(3)));
        lines
    }

    #[test]
    fn mesh_maps_each_voxel_face_into_its_face_rect() {
        let (samples, rects, atlas) = cube();
        let linked = LinkedSamples::new(&samples, [false; 3]);
        let volume = carve(&linked, PIVOT_CENTER);
        assert_eq!((volume.size(), volume.pad()), ([8; 3], [0; 3]));
        assert_eq!(volume.solid_count(), 512);
        let part = ObjPart {
            name: "Cube",
            samples: &linked,
            volume: &volume,
            rects,
            offset: [0.0; 3],
        };
        let mut out = String::new();
        let mut idx = ObjIndices::default();
        write_obj_mesh(&mut out, &part, atlas, &mut idx);
        let quads = 6 * 64;
        assert_eq!(
            idx,
            ObjIndices {
                v: 1 + 4 * quads,
                vt: 1 + 4 * quads,
                vn: 1 + quads,
            }
        );
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 10 * quads as usize);
        let rect = |face: Face| rects[face.index()];

        // The first voxel, top left at the back, shows Back (mirrored), Top and Left.
        let mut expected = quad_lines(
            [
                [-3.0, 3.0, -4.0],
                [-4.0, 3.0, -4.0],
                [-4.0, 4.0, -4.0],
                [-3.0, 4.0, -4.0],
            ],
            rect(Face::Back),
            atlas,
            [7.0, 8.0],
            [1.0, 0.0],
            "0 0 -1",
            1,
            1,
        );
        expected.extend(quad_lines(
            [
                [-4.0, 4.0, -3.0],
                [-3.0, 4.0, -3.0],
                [-3.0, 4.0, -4.0],
                [-4.0, 4.0, -4.0],
            ],
            rect(Face::Top),
            atlas,
            [0.0, 1.0],
            [1.0, 0.0],
            "0 1 0",
            5,
            2,
        ));
        expected.extend(quad_lines(
            [
                [-4.0, 3.0, -4.0],
                [-4.0, 3.0, -3.0],
                [-4.0, 4.0, -3.0],
                [-4.0, 4.0, -4.0],
            ],
            rect(Face::Left),
            atlas,
            [0.0, 1.0],
            [1.0, 0.0],
            "-1 0 0",
            9,
            3,
        ));
        assert_eq!(lines[..30], expected);

        // The last voxel, bottom right at the front, shows Front, Down and Right.
        let first = 4 * (quads - 3) + 1;
        let mut expected = quad_lines(
            [
                [3.0, -4.0, 4.0],
                [4.0, -4.0, 4.0],
                [4.0, -3.0, 4.0],
                [3.0, -3.0, 4.0],
            ],
            rect(Face::Front),
            atlas,
            [7.0, 8.0],
            [8.0, 7.0],
            "0 0 1",
            first,
            quads - 2,
        );
        expected.extend(quad_lines(
            [
                [3.0, -4.0, 3.0],
                [4.0, -4.0, 3.0],
                [4.0, -4.0, 4.0],
                [3.0, -4.0, 4.0],
            ],
            rect(Face::Down),
            atlas,
            [7.0, 8.0],
            [1.0, 0.0],
            "0 -1 0",
            first + 4,
            quads - 1,
        ));
        expected.extend(quad_lines(
            [
                [4.0, -4.0, 4.0],
                [4.0, -4.0, 3.0],
                [4.0, -3.0, 3.0],
                [4.0, -3.0, 4.0],
            ],
            rect(Face::Right),
            atlas,
            [0.0, 1.0],
            [8.0, 7.0],
            "1 0 0",
            first + 8,
            quads,
        ));
        assert_eq!(lines[lines.len() - 30..], expected);
    }

    #[test]
    fn obj_text_names_parts_and_runs_indices_on() {
        let (samples, rects, atlas) = cube();
        let linked = LinkedSamples::new(&samples, [false; 3]);
        let volume = carve(&linked, PIVOT_CENTER);
        let part = |name, offset| ObjPart {
            name,
            samples: &linked,
            volume: &volume,
            rects,
            offset,
        };
        let text = obj_text(
            "model.mtl",
            atlas,
            &[part("One", [0.0; 3]), part("Two", [10.0, -20.0, 0.5])],
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[..5],
            [
                "# Aseprite 2.0 Easymetric Sculpted 3D Model",
                "mtllib model.mtl",
                "usemtl EasymetricMat",
                "o One",
                "v -3 3 -4",
            ]
        );
        let second = 4 + 10 * 384;
        assert_eq!(lines[second], "o Two");
        assert_eq!(lines[second + 1], "v 7 -17 -3.5");
        assert_eq!(
            lines[second + 10],
            "f 1537/1537/385 1538/1538/385 1539/1539/385 1540/1540/385"
        );
        assert_eq!(lines.len(), 3 + 2 * (1 + 10 * 384));
        assert_eq!(obj_object_name("Arm Left  2"), "Arm_Left__2");
        assert_eq!(
            mtl_text("t.png"),
            "# Aseprite 2.0 Easymetric Material\nnewmtl EasymetricMat\nKa 1.000 1.000 1.000\n\
             Kd 1.000 1.000 1.000\nKs 0.000 0.000 0.000\nd 1.0\nillum 1\nmap_Kd t.png\n"
        );
    }
}
