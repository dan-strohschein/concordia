//! The sky's equirectangular mapping: u = 0.5 at −Z, increasing toward +X; v = 0 straight up.

use concordia_core::math::Vec3;

/// Direction → (u, v) (the material graph's `sky.coords`, so sky materials read panoramas alike).
pub fn dir_to_uv(d: Vec3) -> [f32; 2] {
    concordia_material_graph::equirect_uv(d.to_array())
}

/// (u, v) → unit direction (inverse of [`dir_to_uv`]).
pub fn uv_to_dir(uv: [f32; 2]) -> Vec3 {
    Vec3::from_array(concordia_material_graph::equirect_dir(uv))
}
