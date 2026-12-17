// SPDX-License-Identifier: GPL-2.0-only

//! Six Surface sampling: each face's colour (Texture over Base, clipped to Base), its Base alpha
//! and its decoded depth, with the mirrored fallback to the opposite face and the depth offset.

use pixelee_core::convert::{IndexedPalette, to_rgba};
use pixelee_core::{CelData, Depth, Image, Layer, LayerId, Rect, Rgba, Sprite};

use super::{Axis, FACE_SIZE_MAX, Face, FaceSizes};

/// A pixel is drawn, solid or holds depth when its alpha is above this.
pub const DRAWN_ALPHA: u8 = 16;
/// Depth grey of the face's own surface, and of absent or flat depth.
pub const FLAT_GRAY: u8 = 128;
/// Smallest box side used for the depth range.
pub const BOX_DIM_MIN: u32 = 8;
/// Largest box side used for the depth range.
pub const BOX_DIM_MAX: u32 = 128;

/// An RGBA sheet image at its canvas position. Outside the image every pixel is transparent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetImage {
    image: Image,
    x: i32,
    y: i32,
}

impl SheetImage {
    /// `None` unless `image` is RGBA.
    pub fn new(image: Image, x: i32, y: i32) -> Option<Self> {
        (image.depth() == Depth::Rgba).then_some(Self { image, x, y })
    }

    /// The layer's cel on `frame` (a linked cel reads the cel it links to) as RGBA, converted
    /// with the frame's palette as core converts images. `None` without a pixel cel.
    pub fn from_cel(sprite: &Sprite, layer: LayerId, frame: u16) -> Option<Self> {
        let (image, x, y) = cel_image(sprite, layer, frame)?;
        let palette = IndexedPalette {
            palette: sprite.palette(frame),
            transparent: sprite.transparent,
            background: sprite.layer(layer).is_some_and(Layer::background),
        };
        Self::new(to_rgba(image, palette).ok()?, x, y)
    }

    /// The layer's cel on `frame` for depth: only an RGBA cel counts.
    pub fn depth_from_cel(sprite: &Sprite, layer: LayerId, frame: u16) -> Option<Self> {
        let (image, x, y) = cel_image(sprite, layer, frame)?;
        Self::new(image.clone(), x, y)
    }

    /// The pixel at canvas point (`x`, `y`).
    pub fn pixel(&self, x: i32, y: i32) -> Rgba {
        match (u16::try_from(x - self.x), u16::try_from(y - self.y)) {
            (Ok(x), Ok(y)) => self
                .image
                .pixel(x, y)
                .map_or([0; 4], |p| [p[0], p[1], p[2], p[3]]),
            _ => [0; 4],
        }
    }
}

fn cel_image(sprite: &Sprite, layer: LayerId, frame: u16) -> Option<(&Image, i32, i32)> {
    let source = sprite.cel_source_frame(frame, layer)?;
    let cel = sprite.cel(source, layer)?;
    match &cel.data {
        CelData::Pixels(image) => Some((image, i32::from(cel.x), i32::from(cel.y))),
        _ => None,
    }
}

/// The sheets of one object on one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct SheetInputs<'a> {
    /// Whether the object has a Base layer. With one, Base clips Texture and defines solidity,
    /// even when it has no cel on the frame (then nothing is solid).
    pub base_layer: bool,
    pub base: Option<&'a SheetImage>,
    pub texture: Option<&'a SheetImage>,
    /// `None` when depth is absent: no Depth layer or cel, a non-RGBA cel, or the face depth
    /// option off.
    pub depth: Option<&'a SheetImage>,
}

/// A decoded depth pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthTexel {
    /// A through-hole.
    Hole,
    Gray(u8),
}

/// Texture over Base. With a Base layer, a Base pixel at alpha 16 or less gives transparent, and
/// otherwise the Texture colour is mixed in by its alpha (rounding down) keeping the Base alpha.
/// Without one, the Texture pixel as it is.
pub fn composite(base: Rgba, texture: Option<Rgba>, base_layer: bool) -> Rgba {
    let out = if !base_layer {
        texture.unwrap_or([0; 4])
    } else if base[3] <= DRAWN_ALPHA {
        [0; 4]
    } else {
        let t = texture.unwrap_or([0; 4]);
        let a = u32::from(t[3]);
        let mix = |c: usize| ((u32::from(t[c]) * a + u32::from(base[c]) * (255 - a)) / 255) as u8;
        [mix(0), mix(1), mix(2), base[3]]
    };
    if out[3] == 0 { [0; 4] } else { out }
}

/// The depth grey of a colour: its luma, rounding halves up.
pub fn depth_gray([r, g, b]: [u8; 3]) -> u8 {
    ((299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) + 500) / 1000) as u8
}

/// A hole at alpha 16 or less, else the colour's depth grey.
pub fn decode_depth(pixel: Rgba) -> DepthTexel {
    if pixel[3] <= DRAWN_ALPHA {
        DepthTexel::Hole
    } else {
        DepthTexel::Gray(depth_gray([pixel[0], pixel[1], pixel[2]]))
    }
}

/// How far a depth grey moves the surface, in voxels, with `half` the half box size: outward
/// (positive) above 128, inward below, rounding halves away from zero.
pub fn depth_offset(gray: u8, half: u32) -> i32 {
    let diff = i32::from(gray) - i32::from(FLAT_GRAY);
    (diff as f32 / 128.0 * half as f32).round() as i32
}

/// The box sides X, Y and Z: the largest of the four faces showing each, clamped to
/// [`BOX_DIM_MIN`]..=[`BOX_DIM_MAX`].
pub fn box_dims(sizes: &FaceSizes) -> [u32; 3] {
    let w = |f: Face| sizes.get(f).w;
    let h = |f: Face| sizes.get(f).h;
    let side = |values: [u32; 4]| {
        values
            .into_iter()
            .fold(BOX_DIM_MIN, u32::max)
            .min(BOX_DIM_MAX)
    };
    [
        side([w(Face::Front), w(Face::Back), w(Face::Top), w(Face::Down)]),
        side([h(Face::Front), h(Face::Back), h(Face::Left), h(Face::Right)]),
        side([w(Face::Left), w(Face::Right), h(Face::Top), h(Face::Down)]),
    ]
}

/// D for a face: half the box side along the face normal.
pub fn depth_half_extent(face: Face, sizes: &FaceSizes) -> u32 {
    let [x, y, z] = box_dims(sizes);
    match face.depth_axis() {
        Axis::X => x / 2,
        Axis::Y => y / 2,
        Axis::Z => z / 2,
    }
}

/// One face's samples, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaceSamples {
    pub w: u32,
    pub h: u32,
    /// Texture over Base, clipped to Base.
    pub color: Vec<Rgba>,
    /// The Base alpha as it is.
    pub base_alpha: Vec<u8>,
    pub depth: Vec<DepthTexel>,
}

impl FaceSamples {
    fn index(&self, u: i64, v: i64) -> usize {
        let u = u.clamp(0, i64::from(self.w) - 1) as usize;
        let v = v.clamp(0, i64::from(self.h) - 1) as usize;
        v * self.w as usize + u
    }
}

/// The samples of all six faces of one object on one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceSamples {
    faces: Vec<FaceSamples>,
    base_layer: bool,
    depth_present: bool,
}

impl SurfaceSamples {
    /// Samples each face in its canvas rect. Face sides are clamped to 1..=[`FACE_SIZE_MAX`].
    /// Depth of a face with no pixel above alpha 16 is flat.
    pub fn sample(inputs: &SheetInputs, rects: &[Rect; 6]) -> Self {
        let faces = rects
            .iter()
            .map(|rect| {
                let w = u32::from(rect.w).clamp(1, FACE_SIZE_MAX);
                let h = u32::from(rect.h).clamp(1, FACE_SIZE_MAX);
                let mut face = FaceSamples {
                    w,
                    h,
                    color: Vec::new(),
                    base_alpha: Vec::new(),
                    depth: Vec::new(),
                };
                let mut raw_depth = Vec::new();
                for v in 0..h as i32 {
                    for u in 0..w as i32 {
                        let (x, y) = (rect.x + u, rect.y + v);
                        let base = inputs.base.map_or([0; 4], |s| s.pixel(x, y));
                        let texture = inputs.texture.map(|s| s.pixel(x, y));
                        face.color.push(composite(base, texture, inputs.base_layer));
                        face.base_alpha.push(base[3]);
                        raw_depth.push(inputs.depth.map_or([0; 4], |s| s.pixel(x, y)));
                    }
                }
                let painted = raw_depth.iter().any(|p| p[3] > DRAWN_ALPHA);
                face.depth = if painted {
                    raw_depth.into_iter().map(decode_depth).collect()
                } else {
                    vec![DepthTexel::Gray(FLAT_GRAY); raw_depth.len()]
                };
                face
            })
            .collect();
        Self {
            faces,
            base_layer: inputs.base_layer,
            depth_present: inputs.depth.is_some(),
        }
    }

    pub fn face(&self, face: Face) -> &FaceSamples {
        &self.faces[face.index()]
    }

    pub fn base_layer(&self) -> bool {
        self.base_layer
    }

    /// Whether a Depth sheet was read.
    pub fn depth_present(&self) -> bool {
        self.depth_present
    }

    /// The face sizes as sampled.
    pub fn sizes(&self) -> FaceSizes {
        let mut sizes = FaceSizes::uniform(1, 1);
        for face in Face::ALL {
            let f = self.face(face);
            sizes.set(face, f.w, f.h);
        }
        sizes
    }

    /// Whether any colour of the face has alpha above 16.
    pub fn is_drawn(&self, face: Face) -> bool {
        self.face(face).color.iter().any(|c| c[3] > DRAWN_ALPHA)
    }

    /// The face whose colours `face` shows: itself, or its opposite when only that is drawn.
    pub fn source_face(&self, face: Face) -> Face {
        if !self.is_drawn(face) && self.is_drawn(face.opposite()) {
            face.opposite()
        } else {
            face
        }
    }

    /// The colour at (`u`, `v`), clamped into the face. An empty face shows its opposite
    /// mirrored: Top and Down flip v, the others flip u; sizes map by texel centre.
    pub fn color(&self, face: Face, u: i64, v: i64) -> Rgba {
        let own = self.face(face);
        let source = self.source_face(face);
        if source == face {
            return own.color[own.index(u, v)];
        }
        let u = u.clamp(0, i64::from(own.w) - 1);
        let v = v.clamp(0, i64::from(own.h) - 1);
        let mut fu = (u as f64 + 0.5) / f64::from(own.w);
        let mut fv = (v as f64 + 0.5) / f64::from(own.h);
        if matches!(face, Face::Top | Face::Down) {
            fv = 1.0 - fv;
        } else {
            fu = 1.0 - fu;
        }
        let other = self.face(source);
        let ou = (fu * f64::from(other.w)) as i64;
        let ov = (fv * f64::from(other.h)) as i64;
        other.color[other.index(ou, ov)]
    }

    /// Whether the texel is solid: its own Base alpha above 16 with a Base layer, else the
    /// alpha of [`SurfaceSamples::color`].
    pub fn is_solid(&self, face: Face, u: i64, v: i64) -> bool {
        if self.base_layer {
            let own = self.face(face);
            own.base_alpha[own.index(u, v)] > DRAWN_ALPHA
        } else {
            self.color(face, u, v)[3] > DRAWN_ALPHA
        }
    }

    /// The face's own decoded depth at (`u`, `v`), clamped into the face.
    pub fn depth(&self, face: Face, u: i64, v: i64) -> DepthTexel {
        let own = self.face(face);
        own.depth[own.index(u, v)]
    }

    /// D for a face, from the sampled sizes.
    pub fn half_extent(&self, face: Face) -> u32 {
        depth_half_extent(face, &self.sizes())
    }
}
