//! As much 3D math as one scene takes. Matrices are columns, as in WGSL, and
//! clip space is that of wgpu, with depths from 0 to 1.

pub type Vec3 = [f32; 3];
pub type Mat4 = [[f32; 4]; 4];

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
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

pub fn normalize(a: Vec3) -> Vec3 {
    let length = dot(a, a).sqrt();
    a.map(|n| n / length)
}

pub fn multiply(a: Mat4, b: Mat4) -> Mat4 {
    b.map(|column| transform(a, column))
}

pub fn transform(m: Mat4, v: [f32; 4]) -> [f32; 4] {
    [0, 1, 2, 3].map(|row| (0..4).map(|column| m[column][row] * v[column]).sum())
}

/// Puts `eye` at the origin, looking down the negative z axis at `target`.
pub fn look_at(eye: Vec3, target: Vec3) -> Mat4 {
    let forward = normalize(sub(target, eye));
    let right = normalize(cross(forward, [0.0, 1.0, 0.0]));
    let up = cross(right, forward);
    let row = |axis: Vec3| [axis[0], axis[1], axis[2], -dot(axis, eye)];
    let back = forward.map(|n| -n);
    let rows = [row(right), row(up), row(back), [0.0, 0.0, 0.0, 1.0]];
    [0, 1, 2, 3].map(|column| rows.map(|row| row[column]))
}

/// `slopes` say how far the view opens to the sides and up, one unit away.
pub fn perspective(slopes: [f32; 2], near: f32, far: f32) -> Mat4 {
    let range = far / (near - far);
    [
        [1.0 / slopes[0], 0.0, 0.0, 0.0],
        [0.0, 1.0 / slopes[1], 0.0, 0.0],
        [0.0, 0.0, range, -1.0],
        [0.0, 0.0, near * range, 0.0],
    ]
}

/// Shows `half` to the sides and up, however far away.
pub fn orthographic(half: [f32; 2], near: f32, far: f32) -> Mat4 {
    let range = 1.0 / (near - far);
    [
        [1.0 / half[0], 0.0, 0.0, 0.0],
        [0.0, 1.0 / half[1], 0.0, 0.0],
        [0.0, 0.0, range, 0.0],
        [0.0, 0.0, near * range, 1.0],
    ]
}
