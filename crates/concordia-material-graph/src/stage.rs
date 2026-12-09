//! Shader stages (M21 21.13, ADR-0441): drives under `vertex.` run per vertex, before
//! rasterization; every other drive runs per pixel. The vertex stage refuses ops that need the
//! pixel stage.

use crate::spec::{OpSpec, PinTy, Res};

/// The drive target offsetting each vertex's world position (World Position Offset), 3 wide.
pub const WORLD_POSITION_OFFSET: &str = "vertex.world_position_offset";

/// Where a drive runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Per vertex, before rasterization (offsets).
    Vertex,
    /// Per pixel (surface inputs).
    Pixel,
}

impl Stage {
    /// The stage drive `target` (`<node>.<field>`) runs in.
    pub fn of(target: &str) -> Self {
        match target.starts_with("vertex.") {
            true => Self::Vertex,
            false => Self::Pixel,
        }
    }
}

/// Op families that read pixel-stage data (textures need derivatives; scene reads need the frame).
const PIXEL_FAMILIES: [&str; 2] = ["texture", "scene"];

/// Slang that only the pixel stage has: screen-space derivatives.
const PIXEL_SLANG: [&str; 3] = ["ddx", "ddy", "fwidth"];

impl OpSpec {
    /// Why the op can't run in the vertex stage (`None`: it can).
    pub fn pixel_only(&self) -> Option<&'static str> {
        if PIXEL_FAMILIES.contains(&self.family)
            || (self.result != Res::Texture && self.inputs.iter().any(|i| i.ty == PinTy::Texture))
        {
            return Some("reads a texture, which needs the pixel stage's derivatives");
        }
        PIXEL_SLANG
            .iter()
            .any(|d| self.slang.contains(d))
            .then_some("takes screen-space derivatives, which only the pixel stage has")
    }
}

/// `v` shortened to length `bound` when longer, as the GPU's `sg_clamp_length` (a World Position
/// Offset's bound, M21 21.13).
pub fn clamp_length(v: [f32; 3], bound: f32) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    match l > bound {
        true => v.map(|x| x * (bound / l)),
        false => v,
    }
}
