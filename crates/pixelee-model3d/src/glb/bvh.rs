// SPDX-License-Identifier: GPL-2.0-only

//! A bounding volume hierarchy over posed triangles, for any-hit shadow rays.

use super::issue::{self, Result, require};
use super::math::{Vec3, add, cross, dot, scale, sub};
use super::render::{PosedMesh, base_color};

#[derive(Clone, Copy)]
struct TriRef {
    mesh: u32,
    tri: u32,
}

#[derive(Clone, Copy, Default)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// The first child index for an inner node, or the first triangle for a leaf.
    first: u32,
    /// Triangles in a leaf; 0 marks an inner node.
    count: u32,
}

#[derive(Clone, Copy)]
struct Item {
    tri: TriRef,
    min: Vec3,
    max: Vec3,
    centroid: Vec3,
}

const LEAF: usize = 4;
const MAX_DEPTH: u32 = 24;
const STACK: usize = 128;

#[derive(Default)]
pub struct Bvh {
    refs: Vec<TriRef>,
    nodes: Vec<Node>,
}

fn widen(min: &mut Vec3, max: &mut Vec3, lo: Vec3, hi: Vec3) {
    for axis in 0..3 {
        min[axis] = min[axis].min(lo[axis]);
        max[axis] = max[axis].max(hi[axis]);
    }
}

impl Bvh {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn build(meshes: &[PosedMesh], extent: f32, canceled: &dyn Fn() -> bool) -> Result<Self> {
        let mut items = Vec::new();
        for (m, mesh) in meshes.iter().enumerate() {
            for (t, tri) in mesh.primitive.indices.chunks_exact(3).enumerate() {
                if items.len().is_multiple_of(4096) {
                    require(!canceled(), issue::CANCELED)?;
                }
                let [a, b, c] = [0, 1, 2].map(|k| mesh.positions[tri[k] as usize]);
                let (mut min, mut max) = (a, a);
                widen(&mut min, &mut max, b, b);
                widen(&mut min, &mut max, c, c);
                items.push(Item {
                    tri: TriRef {
                        mesh: m as u32,
                        tri: t as u32,
                    },
                    min,
                    max,
                    centroid: scale(add(add(a, b), c), 1.0 / 3.0),
                });
            }
        }
        let mut bvh = Bvh::default();
        if items.is_empty() {
            return Ok(bvh);
        }
        bvh.nodes.reserve(items.len() * 2);
        bvh.nodes.push(Node::default());
        let epsilon = (1e-12 * extent).max(1e-24);
        let count = items.len();
        bvh.subdivide(&mut items, 0, 0, count, 0, epsilon, canceled)?;
        bvh.refs = items.iter().map(|item| item.tri).collect();
        Ok(bvh)
    }

    #[allow(clippy::too_many_arguments)]
    fn subdivide(
        &mut self,
        items: &mut [Item],
        node: usize,
        start: usize,
        count: usize,
        depth: u32,
        epsilon: f32,
        canceled: &dyn Fn() -> bool,
    ) -> Result<()> {
        if self.nodes.len().is_multiple_of(1024) {
            require(!canceled(), issue::CANCELED)?;
        }
        let span = &mut items[start..start + count];
        let (mut min, mut max) = (span[0].min, span[0].max);
        let (mut low, mut high) = (span[0].centroid, span[0].centroid);
        for item in span.iter() {
            widen(&mut min, &mut max, item.min, item.max);
            widen(&mut low, &mut high, item.centroid, item.centroid);
        }
        self.nodes[node].min = min;
        self.nodes[node].max = max;
        let leaf = |nodes: &mut Vec<Node>| {
            nodes[node].first = start as u32;
            nodes[node].count = count as u32;
        };
        if count <= LEAF {
            leaf(&mut self.nodes);
            return Ok(());
        }
        let diag = sub(high, low);
        let axis = if diag[0] >= diag[1] && diag[0] >= diag[2] {
            0
        } else if diag[1] >= diag[2] {
            1
        } else {
            2
        };
        if diag[axis] <= epsilon {
            leaf(&mut self.nodes);
            return Ok(());
        }
        let mut mid = 0;
        if depth < MAX_DEPTH {
            let split = 0.5 * (low[axis] + high[axis]);
            for i in 0..count {
                if span[i].centroid[axis] < split {
                    span.swap(i, mid);
                    mid += 1;
                }
            }
        }
        if depth >= MAX_DEPTH || mid == 0 || mid == count {
            mid = count / 2;
            span.select_nth_unstable_by(mid, |a, b| a.centroid[axis].total_cmp(&b.centroid[axis]));
        }
        let left = self.nodes.len();
        self.nodes.push(Node::default());
        self.nodes.push(Node::default());
        self.nodes[node].first = left as u32;
        self.nodes[node].count = 0;
        self.subdivide(items, left, start, mid, depth + 1, epsilon, canceled)?;
        self.subdivide(
            items,
            left + 1,
            start + mid,
            count - mid,
            depth + 1,
            epsilon,
            canceled,
        )
    }

    /// Calls `visit` with each triangle in the leaves whose boxes the ray from `origin` along
    /// `dir` crosses between `near` and `far`, until it returns true.
    fn walk(
        &self,
        origin: Vec3,
        dir: Vec3,
        near: f32,
        far: f32,
        mut visit: impl FnMut(usize, usize) -> bool,
    ) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let zero = dir.map(|d| d.abs() < 1e-12);
        let inverse = [0, 1, 2].map(|k| if zero[k] { 0.0 } else { 1.0 / dir[k] });
        let hit_box = |node: &Node| {
            let (mut lo, mut hi) = (near, far);
            for k in 0..3 {
                if zero[k] {
                    if origin[k] < node.min[k] || origin[k] > node.max[k] {
                        return false;
                    }
                } else {
                    let mut t0 = (node.min[k] - origin[k]) * inverse[k];
                    let mut t1 = (node.max[k] - origin[k]) * inverse[k];
                    if t0 > t1 {
                        std::mem::swap(&mut t0, &mut t1);
                    }
                    lo = lo.max(t0);
                    hi = hi.min(t1);
                    if lo > hi {
                        return false;
                    }
                }
            }
            true
        };
        if !hit_box(&self.nodes[0]) {
            return false;
        }
        let mut stack = [0u32; STACK];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            if node.count == 0 {
                if top < STACK - 2 {
                    for child in [node.first, node.first + 1] {
                        if hit_box(&self.nodes[child as usize]) {
                            stack[top] = child;
                            top += 1;
                        }
                    }
                }
                continue;
            }
            for tri in &self.refs[node.first as usize..(node.first + node.count) as usize] {
                if visit(tri.mesh as usize, tri.tri as usize) {
                    return true;
                }
            }
        }
        false
    }

    /// True when the ray from `origin` along `dir` hits a casting triangle between `near` and
    /// `far`, other than `skip`. Single-sided triangles cast only from their front, and masked
    /// materials only through opaque texels.
    #[allow(clippy::too_many_arguments)]
    pub fn occluded(
        &self,
        meshes: &[PosedMesh],
        det_epsilon: f32,
        origin: Vec3,
        dir: Vec3,
        near: f32,
        far: f32,
        skip: Option<(usize, usize)>,
    ) -> bool {
        self.walk(origin, dir, near, far, |m, t| {
            if skip == Some((m, t)) {
                return false;
            }
            let mesh = &meshes[m];
            let index = &mesh.primitive.indices[3 * t..3 * t + 3];
            let [a, b, c] = [0, 1, 2].map(|k| index[k] as usize);
            let (pa, pb, pc) = (mesh.positions[a], mesh.positions[b], mesh.positions[c]);
            let e1 = sub(pb, pa);
            let e2 = sub(pc, pa);
            let p = cross(dir, e2);
            let det = dot(e1, p);
            if det.abs() < det_epsilon {
                return false;
            }
            let material = &mesh.primitive.material;
            // Single-sided triangles cast only when they face the light, which also keeps
            // terminator rays from hitting the inside of the far wall.
            let front = if mesh.flipped { det > 0.0 } else { det < 0.0 };
            if !material.double_sided && !front {
                return false;
            }
            let inv = 1.0 / det;
            let s = sub(origin, pa);
            let u = dot(s, p) * inv;
            // u above 1 fails the u + v test below.
            if u < -1e-5 {
                return false;
            }
            let q = cross(s, e1);
            let v = dot(dir, q) * inv;
            if v < -1e-5 || u + v > 1.0 + 1e-5 {
                return false;
            }
            let distance = dot(e2, q) * inv;
            if distance <= near || distance >= far {
                return false;
            }
            if material.masked {
                let w = 1.0 - u - v;
                let uv = |i: usize| mesh.primitive.uvs.get(i).copied().unwrap_or([0.0; 2]);
                let (ua, ub, uc) = (uv(a), uv(b), uv(c));
                let coord = [0, 1].map(|k| ua[k] * w + ub[k] * u + uc[k] * v);
                return base_color(material, coord)[3] >= material.cutoff;
            }
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glb::{Material, Primitive};

    /// Small triangles in the XZ plane, one at each corner point.
    fn primitive(corners: &[Vec3], double_sided: bool) -> Primitive {
        let mut positions = Vec::new();
        for &c in corners {
            positions.extend([c, add(c, [0.01, 0.0, 0.0]), add(c, [0.0, 0.0, 0.01])]);
        }
        Primitive {
            indices: (0..positions.len() as u32).collect(),
            positions,
            normals: Vec::new(),
            uvs: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
            material: Material {
                double_sided,
                ..Material::default()
            },
        }
    }

    fn posed(primitive: &Primitive) -> PosedMesh<'_> {
        PosedMesh {
            primitive,
            positions: primitive.positions.clone(),
            normals: Vec::new(),
            flipped: false,
        }
    }

    fn build(meshes: &[PosedMesh]) -> Bvh {
        match Bvh::build(meshes, 100.0, &|| false) {
            Ok(bvh) => bvh,
            Err(e) => panic!("{e}"),
        }
    }

    fn visited(bvh: &Bvh, origin: Vec3, dir: Vec3) -> Vec<usize> {
        let mut out = Vec::new();
        bvh.walk(origin, dir, 0.0, f32::INFINITY, |_, t| {
            out.push(t);
            false
        });
        out.sort_unstable();
        out
    }

    fn row(axis: usize) -> Vec<Vec3> {
        (0..64)
            .map(|i| {
                let mut c = [0.0; 3];
                c[axis] = i as f32;
                c
            })
            .collect()
    }

    #[test]
    fn leaves_split_along_the_widest_axis() {
        for axis in 0..3 {
            let primitive = primitive(&row(axis), false);
            let bvh = build(&[posed(&primitive)]);
            assert!(bvh.nodes.len() > 1, "axis {axis}");
            for node in &bvh.nodes {
                assert!(node.count as usize <= LEAF, "axis {axis}: {}", node.count);
            }
            assert_eq!(bvh.refs.len(), 64);
        }
        let primitive = primitive(&[[1.0, 2.0, 3.0]; 10], false);
        let bvh = build(&[posed(&primitive)]);
        assert_eq!(bvh.nodes.len(), 1, "coincident triangles share one leaf");
        assert_eq!(bvh.nodes[0].count, 10);
    }

    #[test]
    fn rays_visit_only_the_boxes_they_cross() {
        let primitive = primitive(&row(0), false);
        let bvh = build(&[posed(&primitive)]);
        let straight = visited(&bvh, [10.003, -1.0, 0.003], [0.0, 1.0, 0.0]);
        assert!(
            straight.contains(&10) && straight.len() <= LEAF,
            "{straight:?}"
        );
        let length = (1.0f32 + 2e-6).sqrt();
        let tilted = [1e-3 / length, 1.0 / length, 1e-3 / length];
        let slanted = visited(&bvh, [10.002, -1.0, 0.002], tilted);
        assert!(
            slanted.contains(&10) && slanted.len() <= LEAF,
            "{slanted:?}"
        );
        assert!(visited(&bvh, [100.0, -1.0, 0.0], [0.0, 1.0, 0.0]).is_empty());

        let pair = super::tests::primitive(&[[0.0; 3], [0.02, 0.0, 0.0]], false);
        let bvh = build(&[posed(&pair)]);
        assert_eq!(bvh.nodes.len(), 1);
        assert!(
            visited(&bvh, [5.0, -1.0, 5.0], unit_y()).is_empty(),
            "a ray outside a leaf root"
        );
        assert_eq!(visited(&bvh, [0.002, -1.0, 0.002], unit_y()), [0, 1]);
    }

    fn unit_y() -> Vec3 {
        [0.0, 1.0, 0.0]
    }

    #[test]
    fn shadow_rays_respect_range_skip_and_grazing() {
        let primitive = primitive(&[[0.0, 1.0, 0.0]], true);
        let meshes = [posed(&primitive)];
        let bvh = build(&meshes);
        let hit = |origin: Vec3, dir: Vec3, far: f32, skip: Option<(usize, usize)>| {
            bvh.occluded(&meshes, 1e-12, origin, dir, 0.0, far, skip)
        };
        let below = [0.002, 0.0, 0.002];
        assert!(hit(below, unit_y(), 2.0, None));
        assert!(!hit(below, unit_y(), 0.5, None), "beyond the far end");
        assert!(
            !hit(below, unit_y(), 2.0, Some((0, 0))),
            "the skipped triangle"
        );
        assert!(
            !hit(below, [0.0, -1.0, 0.0], 2.0, None),
            "behind the origin"
        );
        assert!(
            !hit([0.02, 0.0, 0.02], unit_y(), 2.0, None),
            "past the edge"
        );
        // A ray almost in the triangle's plane crosses it inside, but too flat to count.
        let level = super::tests::primitive(&[[0.0; 3]], true);
        let meshes = [posed(&level)];
        let bvh = build(&meshes);
        let hit =
            |origin: Vec3, dir: Vec3| bvh.occluded(&meshes, 1e-12, origin, dir, 0.0, 2.0, None);
        assert!(!hit([-0.495, -5e-10, 0.002], [1.0, 1e-9, 0.0]));
        let length = 1.01f32.sqrt();
        assert!(hit(
            [-0.095, -0.01, 0.002],
            [1.0 / length, 0.1 / length, 0.0]
        ));
    }
}
