//! The material node library, by family. Every op computes the same thing on the CPU (`eval`)
//! and the GPU (`slang`); sources are listed in the crate's `AGENTS.md`.

mod color;
mod domains;
mod input;
mod light;
mod math;
mod noise;
pub(crate) mod scene;
mod texture;
mod transform;
mod uv;
mod view;

use std::sync::OnceLock;

pub(crate) use light::LIGHT_FAMILY;

use crate::spec::OpSpec;

/// Every op, in palette order.
pub fn all() -> &'static [OpSpec] {
    static OPS: OnceLock<Vec<OpSpec>> = OnceLock::new();
    OPS.get_or_init(|| {
        [
            input::ops(),
            math::ops(),
            color::ops(),
            noise::ops(),
            texture::ops(),
            uv::ops(),
            view::ops(),
            transform::ops(),
            scene::ops(),
            light::ops(),
            domains::ops(),
        ]
        .concat()
    })
}

/// The op `name`.
pub fn find(name: &str) -> Option<&'static OpSpec> {
    all().iter().find(|o| o.op == name)
}

/// a ÷ b, or 0 where b is 0 (never inf or NaN).
pub(crate) fn sdiv(a: f32, b: f32) -> f32 {
    if b == 0.0 { 0.0 } else { a / b }
}

/// `v` scaled to unit length, or zero.
pub(crate) fn snorm(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 0.0 {
        v.map(|x| x / len)
    } else {
        [0.0; 3]
    }
}

/// x clamped to 0..1.
pub(crate) fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}
