// SPDX-License-Identifier: GPL-2.0-only

//! The carved voxel volume: face silhouettes, column union and depth sculpting.

use crate::surface::{BOX_DIM_MAX, BOX_DIM_MIN, DepthTexel, Face, box_dims, depth_offset};

use super::linked::LinkedSamples;

/// Pivot X, Y and Z as whole percentages of the box.
pub type Pivot = [i32; 3];

/// The default pivot, the box centre.
pub const PIVOT_CENTER: Pivot = [50, 50, 50];

/// A voxel grid indexed (x, y, z): x runs Left to Right, y Top to Down and z Back to Front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    size: [u32; 3],
    box_dims: [u32; 3],
    pad: [u32; 3],
    solid: Vec<bool>,
}

impl Volume {
    /// The grid size on each axis, 8..=128.
    pub fn size(&self) -> [u32; 3] {
        self.size
    }

    /// The Base box size on each axis, before outward depth growth.
    pub fn box_dims(&self) -> [u32; 3] {
        self.box_dims
    }

    /// Voxels added before the box on each axis by outward depth growth (as many after).
    pub fn pad(&self) -> [u32; 3] {
        self.pad
    }

    /// Whether the voxel is solid. Outside the grid nothing is.
    pub fn is_solid(&self, x: i64, y: i64, z: i64) -> bool {
        let [vx, vy, vz] = self.size.map(i64::from);
        if !(0..vx).contains(&x) || !(0..vy).contains(&y) || !(0..vz).contains(&z) {
            return false;
        }
        self.solid[((y * vz + z) * vx + x) as usize]
    }

    /// How many voxels are solid.
    pub fn solid_count(&self) -> usize {
        self.solid.iter().filter(|&&s| s).count()
    }
}

/// The texel along a face side of `n` pixels for box coordinate `b` of a side of `dim` voxels.
/// Lookups clamp it into the face.
fn texel(b: i64, dim: u32, n: u32) -> i64 {
    ((b as f32 + 0.5) / dim as f32 * n as f32) as i64
}

/// The largest outward offset painted on `face`, with `half` the half box side.
fn max_growth(samples: &LinkedSamples, face: Face, half: u32) -> u32 {
    let size = samples.size(face);
    let mut most = 0;
    for v in 0..i64::from(size.h) {
        for u in 0..i64::from(size.w) {
            if let DepthTexel::Gray(g) = samples.depth(face, u, v) {
                most = most.max(depth_offset(g, half));
            }
        }
    }
    most as u32
}

/// One opposite pair of faces in a voxel's column, with the texel each face shows.
struct Pair {
    upper: (Face, i64, i64),
    lower: (Face, i64, i64),
    /// Whether the upper face is on the low side of the depth interval.
    low_is_upper: bool,
    /// The axis the pair looks along.
    axis: usize,
}

/// Carves the object: each active pair (a face of it drawn) cuts its silhouette through the
/// box, and with a Depth sheet each column is cut to the depth interval. With no active pair
/// every voxel is solid; with only one, only a 3-voxel slab at the pivot is kept.
pub fn carve(samples: &LinkedSamples, pivot: Pivot) -> Volume {
    let sizes = samples.sizes();
    let dims = box_dims(&sizes);
    let sculpt = samples.samples().depth_present();
    let growth = if sculpt {
        let grow = |a: Face, b: Face, half: u32| {
            max_growth(samples, a, half).max(max_growth(samples, b, half))
        };
        [
            grow(Face::Right, Face::Left, dims[0] / 2),
            grow(Face::Top, Face::Down, dims[1] / 2),
            grow(Face::Front, Face::Back, dims[2] / 2),
        ]
    } else {
        [0; 3]
    };
    let size: [u32; 3] =
        std::array::from_fn(|a| (dims[a] + 2 * growth[a]).clamp(BOX_DIM_MIN, BOX_DIM_MAX));
    let pad: [u32; 3] = std::array::from_fn(|a| (size[a] - dims[a]) / 2);
    let count = size.iter().map(|&s| s as usize).product();

    let drawn = Face::ALL.map(|f| samples.is_drawn(f));
    let active: [bool; 3] = std::array::from_fn(|c| drawn[2 * c] || drawn[2 * c + 1]);
    if active == [false; 3] {
        return Volume {
            size,
            box_dims: dims,
            pad,
            solid: vec![true; count],
        };
    }

    // Columns are Top/Down, Front/Back and Right/Left; their axes are y, z and x.
    const AXIS: [usize; 3] = [1, 2, 0];
    let only = match active {
        [true, false, false] => Some(AXIS[0]),
        [false, true, false] => Some(AXIS[1]),
        [false, false, true] => Some(AXIS[2]),
        _ => None,
    };
    let slab = only.map(|axis| {
        let dim = dims[axis];
        let at = (pivot[axis] as f32 * 0.01 * (dim - 1) as f32) as i64;
        let at = i64::from(pad[axis]) + at.clamp(0, i64::from(dim) - 1);
        (axis, at - 1, at + 1)
    });

    let base_layer = samples.samples().base_layer();
    let [dx, dy, dz] = dims;
    let mut solid = vec![false; count];
    let mut i = 0;
    for y in 0..i64::from(size[1]) {
        for z in 0..i64::from(size[2]) {
            for x in 0..i64::from(size[0]) {
                let at = [x, y, z];
                let index = i;
                i += 1;
                if let Some((axis, lo, hi)) = slab
                    && !(lo..=hi).contains(&at[axis])
                {
                    continue;
                }
                let [bx, by, bz] = std::array::from_fn(|a| at[a] - i64::from(pad[a]));
                let uv = |face: Face, u: i64, du: u32, v: i64, dv: u32| {
                    let s = sizes.get(face);
                    (face, texel(u, du, s.w), texel(v, dv, s.h))
                };
                let pairs = [
                    Pair {
                        upper: uv(Face::Top, bx, dx, bz, dz),
                        lower: uv(Face::Down, bx, dx, i64::from(dz) - 1 - bz, dz),
                        low_is_upper: true,
                        axis: 1,
                    },
                    Pair {
                        upper: uv(Face::Front, bx, dx, by, dy),
                        lower: uv(Face::Back, i64::from(dx) - 1 - bx, dx, by, dy),
                        low_is_upper: false,
                        axis: 2,
                    },
                    Pair {
                        upper: uv(Face::Right, i64::from(dz) - 1 - bz, dz, by, dy),
                        lower: uv(Face::Left, bz, dz, by, dy),
                        low_is_upper: false,
                        axis: 0,
                    },
                ];
                let keep = pairs.iter().enumerate().all(|(c, pair)| {
                    if !active[c] {
                        return true;
                    }
                    let (upper, upper_u, upper_v) = pair.upper;
                    let (lower, lower_u, lower_v) = pair.lower;
                    let mut inside = samples.is_solid(upper, upper_u, upper_v);
                    if !samples.is_linked(upper)
                        && drawn[lower.index()]
                        && !(base_layer && drawn[upper.index()])
                    {
                        let below = samples.is_solid(lower, lower_u, lower_v);
                        inside = if drawn[upper.index()] {
                            inside || below
                        } else {
                            below
                        };
                    }
                    if !inside {
                        return false;
                    }
                    if !sculpt {
                        return true;
                    }
                    let (low, high) = if pair.low_is_upper {
                        (pair.upper, pair.lower)
                    } else {
                        (pair.lower, pair.upper)
                    };
                    let (DepthTexel::Gray(g_low), DepthTexel::Gray(g_high)) = (
                        samples.depth(low.0, low.1, low.2),
                        samples.depth(high.0, high.1, high.2),
                    ) else {
                        return false;
                    };
                    let axis = pair.axis;
                    let half = dims[axis] / 2;
                    let start = i64::from(pad[axis]) - i64::from(depth_offset(g_low, half));
                    let end = i64::from(pad[axis] + dims[axis]) - 1
                        + i64::from(depth_offset(g_high, half));
                    (start..=end).contains(&at[axis])
                });
                solid[index] = keep;
            }
        }
    }
    Volume {
        size,
        box_dims: dims,
        pad,
        solid,
    }
}
