// SPDX-License-Identifier: GPL-2.0-only

//! Column-major 4×4 matrices, vectors and `[x, y, z, w]` quaternions, as glTF stores them.

pub type Vec3 = [f32; 3];
pub type Quat = [f32; 4];
pub type Mat = [f32; 16];

pub const IDENTITY: Mat = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `v` at unit length, or zero when it has none.
pub fn unit(v: Vec3) -> Vec3 {
    let length = dot(v, v).sqrt();
    if length > 1e-20 {
        scale(v, 1.0 / length)
    } else {
        [0.0; 3]
    }
}

fn column(m: &Mat, index: usize) -> Vec3 {
    [m[4 * index], m[4 * index + 1], m[4 * index + 2]]
}

pub fn multiply(a: &Mat, b: &Mat) -> Mat {
    let mut result = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            for k in 0..4 {
                result[4 * c + r] += a[4 * k + r] * b[4 * c + k];
            }
        }
    }
    result
}

/// Transforms a point.
pub fn transform(m: &Mat, v: Vec3) -> Vec3 {
    let x = scale(column(m, 0), v[0]);
    let y = scale(column(m, 1), v[1]);
    let z = scale(column(m, 2), v[2]);
    add(add(add(x, y), z), column(m, 3))
}

/// The inverse transpose of the upper 3×3, for normals; zero when singular.
pub fn normal_matrix(m: &Mat) -> Mat {
    let (a, b, c) = (column(m, 0), column(m, 1), column(m, 2));
    let (x, y, z) = (cross(b, c), cross(c, a), cross(a, b));
    let det = dot(a, x);
    let s = if det.abs() > 1e-20 { 1.0 / det } else { 0.0 };
    [
        x[0] * s,
        x[1] * s,
        x[2] * s,
        0.0,
        y[0] * s,
        y[1] * s,
        y[2] * s,
        0.0,
        z[0] * s,
        z[1] * s,
        z[2] * s,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

/// True when the upper 3×3 mirrors space.
pub fn mirrors(m: &Mat) -> bool {
    dot(column(m, 0), cross(column(m, 1), column(m, 2))) < 0.0
}

/// `q` at unit length, or the identity when it has no usable length.
pub fn normalized(q: Quat) -> Quat {
    let n: f32 = q.iter().map(|x| x * x).sum();
    if !n.is_finite() || n <= 1e-20 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let inv = 1.0 / n.sqrt();
    q.map(|x| x * inv)
}

/// The rotation `b` followed by `a`.
pub fn quat_multiply(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Spherical interpolation along the shorter arc.
pub fn slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let a = normalized(a);
    let mut b = normalized(b);
    let mut cos: f32 = (0..4).map(|i| a[i] * b[i]).sum();
    if cos < 0.0 {
        cos = -cos;
        b = b.map(|x| -x);
    }
    let (mut x, mut y) = (1.0 - t, t);
    if cos < 0.9995 {
        let angle = cos.clamp(0.0, 1.0).acos();
        x = (x * angle).sin() / angle.sin();
        y = (y * angle).sin() / angle.sin();
    }
    normalized([0, 1, 2, 3].map(|i| x * a[i] + y * b[i]))
}

/// Translation × rotation × scale.
pub fn compose(t: Vec3, r: Quat, s: Vec3) -> Mat {
    let [x, y, z, w] = r;
    [
        (1.0 - 2.0 * (y * y + z * z)) * s[0],
        2.0 * (x * y + z * w) * s[0],
        2.0 * (x * z - y * w) * s[0],
        0.0,
        2.0 * (x * y - z * w) * s[1],
        (1.0 - 2.0 * (x * x + z * z)) * s[1],
        2.0 * (y * z + x * w) * s[1],
        0.0,
        2.0 * (x * z + y * w) * s[2],
        2.0 * (y * z - x * w) * s[2],
        (1.0 - 2.0 * (x * x + y * y)) * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

/// A rotation from Euler angles in degrees, applied X then Y then Z.
pub fn euler(v: Vec3) -> Quat {
    let [x, y, z] = v.map(|d| d.to_radians() / 2.0);
    let (sx, sy, sz) = (x.sin(), y.sin(), z.sin());
    let (cx, cy, cz) = (x.cos(), y.cos(), z.cos());
    [
        sx * cy * cz - cx * sy * sz,
        cx * sy * cz + sx * cy * sz,
        cx * cy * sz - sx * sy * cz,
        cx * cy * cz + sx * sy * sz,
    ]
}

/// Rotates `v` by the unit quaternion `q`.
pub fn rotate(q: Quat, v: Vec3) -> Vec3 {
    let axis = [q[0], q[1], q[2]];
    let t = scale(cross(axis, v), 2.0);
    add(add(v, scale(t, q[3])), cross(axis, t))
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn length(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_rotate_by_the_second_then_the_first() {
        let a = normalized([0.3, -0.5, 0.7, 0.4]);
        let b = normalized([-0.6, 0.2, 0.1, 0.8]);
        let v = [0.9, -1.3, 0.4];
        let both = rotate(quat_multiply(a, b), v);
        let each = rotate(a, rotate(b, v));
        assert!(
            (0..3).all(|k| (both[k] - each[k]).abs() < 1e-5),
            "{both:?} {each:?}"
        );
        let q = quat_multiply(a, b);
        assert!((q.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-5);
    }
}
