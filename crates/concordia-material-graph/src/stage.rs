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

/// Slang that samples a texture: `IShaderData::sample` and the texture objects' methods.
const TEXTURE_SLANG: [&str; 4] = [".sample(", ".Sample(", ".SampleBias(", ".SampleGrad("];

/// Why texture reads are pixel-only.
const READS_TEXTURE: &str = "reads a texture, which needs the pixel stage's derivatives";

/// Why derivatives are pixel-only.
const TAKES_DERIVATIVES: &str = "takes screen-space derivatives, which only the pixel stage has";

impl OpSpec {
    /// Why the op can't run in the vertex stage (`None`: it can).
    pub fn pixel_only(&self) -> Option<&'static str> {
        if PIXEL_FAMILIES.contains(&self.family)
            || (self.result != Res::Texture && self.inputs.iter().any(|i| i.ty == PinTy::Texture))
        {
            return Some(READS_TEXTURE);
        }
        first_of(self.slang, &PIXEL_SLANG).map(|_| TAKES_DERIVATIVES)
    }
}

/// Where hand-written Slang `code` first does something only the pixel stage can (a texture
/// sample or a derivative), as a byte offset, and why (`None`: it can run per vertex).
pub fn pixel_only_code(code: &str) -> Option<(usize, &'static str)> {
    let texture = first_of(code, &TEXTURE_SLANG).map(|at| (at, READS_TEXTURE));
    let derivative = first_of(code, &PIXEL_SLANG).map(|at| (at, TAKES_DERIVATIVES));
    [texture, derivative]
        .into_iter()
        .flatten()
        .min_by_key(|(at, _)| *at)
}

/// The byte offset of the first of `needles` in `text` (a needle that starts with a letter
/// matches only as a whole word: `ddx`, not `my_ddx`).
fn first_of(text: &str, needles: &[&str]) -> Option<usize> {
    needles.iter().filter_map(|n| find_token(text, n)).min()
}

/// The first `needle` in `text`, as a whole word when it starts with a letter.
fn find_token(text: &str, needle: &str) -> Option<usize> {
    let word = needle.starts_with(|c: char| c.is_ascii_alphabetic());
    let ident = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    text.match_indices(needle).map(|(at, _)| at).find(|&at| {
        !word
            || (!ident(text[..at].chars().next_back())
                && !ident(text[at + needle.len()..].chars().next()))
    })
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
