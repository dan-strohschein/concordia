//! Shader stages (M21 21.13, ADR-0441): drives under `vertex.` run per vertex, before
//! rasterization; `light.diffuse` and `light.specular` run per light (M21 21.16); every other
//! drive runs per pixel. The vertex and light stages refuse ops that need the pixel stage.

use crate::spec::{OpSpec, PinTy, Res};

/// The drive target offsetting each vertex's world position (World Position Offset), 3 wide.
pub const WORLD_POSITION_OFFSET: &str = "vertex.world_position_offset";

/// The light function's diffuse response (M21 21.16), 3 wide: multiplied by the slab's diffuse
/// albedo (Godot's DIFFUSE_LIGHT).
pub const LIGHT_DIFFUSE: &str = "light.diffuse";

/// The light function's specular response (M21 21.16), 3 wide: added as it is (Godot's
/// SPECULAR_LIGHT).
pub const LIGHT_SPECULAR: &str = "light.specular";

/// Where a drive runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Per vertex, before rasterization (offsets).
    Vertex,
    /// Per pixel (surface inputs).
    Pixel,
    /// Per light, in the lighting loop (a custom-lit slab's response; M21 21.16).
    Light,
}

impl Stage {
    /// The stage drive `target` (`<node>.<field>`) runs in.
    pub fn of(target: &str) -> Self {
        if target == LIGHT_DIFFUSE || target == LIGHT_SPECULAR {
            return Self::Light;
        }
        match target.starts_with("vertex.") {
            true => Self::Vertex,
            false => Self::Pixel,
        }
    }

    /// The stage's name in messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::Vertex => "per vertex",
            Self::Pixel => "per pixel",
            Self::Light => "per light",
        }
    }
}

/// Op families that read pixel-stage data (textures need derivatives; scene reads need the frame).
const PIXEL_FAMILIES: [&str; 1] = ["texture"];

/// Slang that only the pixel stage has: screen-space derivatives.
const PIXEL_SLANG: [&str; 3] = ["ddx", "ddy", "fwidth"];

/// Slang that samples a texture: `IShaderData::sample` and the texture objects' methods.
const TEXTURE_SLANG: [&str; 4] = [".sample(", ".Sample(", ".SampleBias(", ".SampleGrad("];

/// Slang that reads the scene or the pixel's place (M21 21.15).
const SCENE_SLANG: [&str; 4] = [".scene_color(", ".scene_depth(", "i.pixel", "sg_screen_uv("];

/// Why scene reads are pixel-only.
const READS_SCENE: &str = "reads the scene or the pixel's place, which only the pixel stage has";

/// Why light inputs are light-stage only (M21 21.16).
pub(crate) const READS_LIGHT: &str = "reads the light being applied, which only light.diffuse and light.specular (the light stage) have";

/// Why texture reads are pixel-only.
const READS_TEXTURE: &str = "reads a texture, which needs the pixel stage's derivatives";

/// Why derivatives are pixel-only.
const TAKES_DERIVATIVES: &str = "takes screen-space derivatives, which only the pixel stage has";

impl OpSpec {
    /// Why the op can't run in the vertex stage (`None`: it can).
    pub fn pixel_only(&self) -> Option<&'static str> {
        if self.family == "scene" {
            return Some(READS_SCENE);
        }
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
    let scene = first_of(code, &SCENE_SLANG).map(|at| (at, READS_SCENE));
    [texture, derivative, scene]
        .into_iter()
        .flatten()
        .min_by_key(|(at, _)| *at)
}

/// What hand-written Slang `code` reads of the scene (its `scene_color(` and `scene_depth(`
/// calls on the shader data).
pub(crate) fn scene_reads_in(code: &str) -> crate::program::SceneReads {
    crate::program::SceneReads {
        color: code.contains("scene_color("),
        depth: code.contains("scene_depth("),
    }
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
