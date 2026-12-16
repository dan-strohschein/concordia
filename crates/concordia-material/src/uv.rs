//! Texture coordinates per slot (M5 5.0): the slot's UV set and `KHR_texture_transform`
//! (uv' = T(offset) · R(rotation) · S(scale) · uv), or triplanar projection with Golus's axes and
//! normal blends. `shaders/material.slang` mirrors these functions for the renderer and the GPU
//! path tracer.

use concordia_assets::{NormalBlend, ProjectionSpace, TextureUv, Triplanar, UvSet};
use concordia_core::math::{Vec2, Vec3, Vec4};

/// Where a surface point is, for reading its textures: both UV sets, and its position and normal
/// in world and object space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvPoint {
    /// The first UV set.
    pub uv0: Vec2,
    /// The second UV set (`uv0` again for a mesh without one).
    pub uv1: Vec2,
    /// World position.
    pub world: Vec3,
    /// World normal (any length).
    pub world_normal: Vec3,
    /// Object-space position.
    pub object: Vec3,
    /// Object-space normal (any length).
    pub object_normal: Vec3,
    /// The mesh's vertex colour, linear RGBA (white for a mesh without one; M21 21.13).
    pub color: Vec4,
}

impl UvPoint {
    /// The UV set `set`.
    pub fn uv(&self, set: UvSet) -> Vec2 {
        match set {
            UvSet::Uv0 => self.uv0,
            UvSet::Uv1 => self.uv1,
        }
    }

    /// Position and normal in `space`.
    pub fn in_space(&self, space: ProjectionSpace) -> (Vec3, Vec3) {
        match space {
            ProjectionSpace::World => (self.world, self.world_normal),
            ProjectionSpace::Object => (self.object, self.object_normal),
        }
    }
}

/// The transform as two rows of a 2×3 matrix: uv' = (row0 · (u, v, 1), row1 · (u, v, 1)).
pub fn uv_matrix(t: &TextureUv) -> [[f32; 3]; 2] {
    let (s, c) = t.rotation.sin_cos();
    let [sx, sy] = t.scale;
    let [ox, oy] = t.offset;
    [[c * sx, s * sy, ox], [-s * sx, c * sy, oy]]
}

/// `uv` through the slot's transform (its set is the caller's).
pub fn transform_uv(t: &TextureUv, uv: Vec2) -> Vec2 {
    let [r0, r1] = uv_matrix(t);
    Vec2::new(
        r0[0] * uv.x + r0[1] * uv.y + r0[2],
        r1[0] * uv.x + r1[1] * uv.y + r1[2],
    )
}

/// Blend weights of the X, Y and Z projections: |n|^sharpness, summing to one (even when n is 0).
pub fn triplanar_weights(n: Vec3, sharpness: f32) -> Vec3 {
    let w = n.abs().powf(sharpness.max(0.0));
    let sum = w.x + w.y + w.z;
    if sum > 1e-12 && sum.is_finite() {
        w / sum
    } else {
        Vec3::splat(1.0 / 3.0)
    }
}

/// The X, Y and Z projections of `p` at `scale` repeats per unit: (z, y), (x, z) and (x, y).
pub fn triplanar_coords(p: Vec3, scale: f32) -> [Vec2; 3] {
    let p = p * scale;
    [
        Vec2::new(p.z, p.y),
        Vec2::new(p.x, p.z),
        Vec2::new(p.x, p.y),
    ]
}

/// The texel a slot reads at `point`: its UV set and transform, or the triplanar blend of three
/// projections (each through the transform). `sample` reads the texture at a UV.
pub fn sample_slot(
    point: &UvPoint,
    uv: &TextureUv,
    triplanar: Option<&Triplanar>,
    sample: &dyn Fn(Vec2) -> [f32; 4],
) -> [f32; 4] {
    let Some(t) = triplanar else {
        return sample(transform_uv(uv, point.uv(uv.set)));
    };
    let (p, n) = point.in_space(t.space);
    let w = triplanar_weights(n, t.sharpness);
    triplanar_coords(p, t.scale)
        .into_iter()
        .zip(w.to_array())
        .filter(|(_, w)| *w > 0.0)
        .fold([0.0; 4], |acc, (c, w)| {
            let s = sample(transform_uv(uv, c));
            std::array::from_fn(|i| acc[i] + s[i] * w)
        })
}

/// The shading normal from three tangent-space normal-map reads (X, Y, Z projections; unpacked,
/// strength applied) blended with surface normal `n` by `weights`, in `n`'s space (Golus 2017).
pub fn triplanar_normal(n: Vec3, maps: [Vec3; 3], weights: Vec3, blend: NormalBlend) -> Vec3 {
    let [tx, ty, tz] = match blend {
        NormalBlend::Whiteout => whiteout(n, maps),
        NormalBlend::Reoriented => reoriented(n, maps),
    };
    let sum = Vec3::new(tx.z, tx.y, tx.x) * weights.x
        + Vec3::new(ty.x, ty.z, ty.y) * weights.y
        + Vec3::new(tz.x, tz.y, tz.z) * weights.z;
    sum.normalize_or(n.normalize_or_zero())
}

/// Whiteout: the map's xy added to the normal's matching pair, z scaled by the axis component.
fn whiteout(n: Vec3, [tx, ty, tz]: [Vec3; 3]) -> [Vec3; 3] {
    [
        Vec3::new(tx.x + n.z, tx.y + n.y, tx.z.abs() * n.x),
        Vec3::new(ty.x + n.x, ty.y + n.z, ty.z.abs() * n.y),
        Vec3::new(tz.x + n.x, tz.y + n.y, tz.z.abs() * n.z),
    ]
}

/// Reoriented normal mapping of each map onto the normal's swizzle, the axis sign restored.
fn reoriented(n: Vec3, [tx, ty, tz]: [Vec3; 3]) -> [Vec3; 3] {
    let a = n.abs();
    let sign = |c: f32| if c < 0.0 { -1.0 } else { 1.0 };
    let x = rnm(Vec3::new(n.z, n.y, a.x), tx);
    let y = rnm(Vec3::new(n.x, n.z, a.y), ty);
    let z = rnm(Vec3::new(n.x, n.y, a.z), tz);
    [
        Vec3::new(x.x, x.y, x.z * sign(n.x)),
        Vec3::new(y.x, y.y, y.z * sign(n.y)),
        Vec3::new(z.x, z.y, z.z * sign(n.z)),
    ]
}

/// Reoriented normal mapping: `detail` rotated onto `base` (both tangent-space, unpacked).
fn rnm(base: Vec3, detail: Vec3) -> Vec3 {
    let b = base + Vec3::Z;
    let d = detail * Vec3::new(-1.0, -1.0, 1.0);
    debug_assert!(b.z >= 1.0, "the base's z is an absolute value");
    b * b.dot(d) / b.z - d
}
