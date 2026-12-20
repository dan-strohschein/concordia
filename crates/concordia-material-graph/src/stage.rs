//! Shader stages (M21 21.13, ADR-0441): drives under `vertex.` run per vertex, before
//! rasterization; `light.diffuse` and `light.specular` run per light (M21 21.16); every other
//! drive runs per pixel. The vertex and light stages refuse ops that need the pixel stage.

use crate::spec::{OpSpec, PinTy, Res};

/// The drive target offsetting each vertex's world position (World Position Offset), 3 wide.
pub const WORLD_POSITION_OFFSET: &str = "vertex.world_position_offset";

/// The drive pushing each pixel's depth away from the viewer (Pixel Depth Offset, M21 21.71), 1
/// wide, in metres along the view's forward axis; a negative offset is held at 0 (Unreal's).
pub const PIXEL_DEPTH_OFFSET: &str = "pixel.depth_offset";

/// The drive giving each pixel its own fog (M21 21.78), 4 wide: the fog's colour as an unlit
/// surface of that colour shows (rgb) and how much of it covers the pixel (a, 0..1). It replaces
/// the scene's fog on the surface (Unreal's Apply Fogging off with the haze in the material;
/// Godot's `FOG`).
pub const PIXEL_FOG: &str = "pixel.fog";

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

/// What only the pixel stage has (M21 21.13, 21.15): the vertex and light stages lack all of it;
/// sky captures and fog froxels (M21 21.17) sample textures at a level but lack the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PixelNeed {
    /// A texture sample (derivatives pick its mip).
    Texture,
    /// Screen-space derivatives.
    Derivatives,
    /// The scene behind the pixel, or the pixel's place.
    Scene,
}

impl PixelNeed {
    /// Every need.
    pub(crate) const ALL: [Self; 3] = [Self::Texture, Self::Derivatives, Self::Scene];

    /// Why it needs the pixel stage.
    pub(crate) fn why(self) -> &'static str {
        match self {
            Self::Texture => READS_TEXTURE,
            Self::Derivatives => TAKES_DERIVATIVES,
            Self::Scene => READS_SCENE,
        }
    }

    /// The Slang that has it.
    fn slang(self) -> &'static [&'static str] {
        match self {
            Self::Texture => &TEXTURE_SLANG,
            Self::Derivatives => &PIXEL_SLANG,
            Self::Scene => &SCENE_SLANG,
        }
    }
}

impl OpSpec {
    /// What the op needs of the pixel stage (`None`: nothing).
    pub(crate) fn pixel_need(&self) -> Option<PixelNeed> {
        if self.family == "scene" {
            return Some(PixelNeed::Scene);
        }
        if PIXEL_FAMILIES.contains(&self.family)
            || (self.result != Res::Texture && self.inputs.iter().any(|i| i.ty == PinTy::Texture))
        {
            return Some(PixelNeed::Texture);
        }
        first_of(self.slang, &PIXEL_SLANG).map(|_| PixelNeed::Derivatives)
    }

    /// Why the op can't run in the vertex stage (`None`: it can).
    pub fn pixel_only(&self) -> Option<&'static str> {
        self.pixel_need().map(PixelNeed::why)
    }
}

/// Where hand-written Slang `code` first does one of `needs`, as a byte offset.
pub(crate) fn pixel_need_in(code: &str, needs: &[PixelNeed]) -> Option<(usize, PixelNeed)> {
    needs
        .iter()
        .filter_map(|n| first_of(code, n.slang()).map(|at| (at, *n)))
        .min_by_key(|(at, _)| *at)
}

/// Where hand-written Slang `code` first does something only the pixel stage can (a texture
/// sample or a derivative), as a byte offset, and why (`None`: it can run per vertex).
pub fn pixel_only_code(code: &str) -> Option<(usize, &'static str)> {
    pixel_need_in(code, &PixelNeed::ALL).map(|(at, n)| (at, n.why()))
}

/// Where an op family alone may run (M21 21.16, 21.17): the light inputs in the light stage,
/// each domain's inputs in its domain. The one table both the stage and domain checks read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Home {
    /// Only drives of this stage may reach it.
    Stage(Stage),
    /// Only materials of this domain may use it.
    Domain(crate::ShaderDomain),
}

/// The home of op `family` (`None`: it runs anywhere its pixel needs are met).
pub(crate) fn home(family: &str) -> Option<Home> {
    match family {
        crate::ops::LIGHT_FAMILY => Some(Home::Stage(Stage::Light)),
        crate::domain::SKY_FAMILY => Some(Home::Domain(crate::ShaderDomain::Sky)),
        crate::domain::FOG_FAMILY => Some(Home::Domain(crate::ShaderDomain::Fog)),
        crate::domain::UI_FAMILY => Some(Home::Domain(crate::ShaderDomain::Ui)),
        _ => None,
    }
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
pub(crate) fn find_token(text: &str, needle: &str) -> Option<usize> {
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

/// What a World Position Offset's bound is measured in (M21 21.84).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    concordia_reflect::Reflect,
)]
pub enum OffsetSpace {
    /// World units: the offset is clamped to the bound (Unreal's Max World Position Offset
    /// Displacement).
    #[default]
    World,
    /// The mesh's own units, turned and scaled into the world by the instance's transform.
    Object,
    /// A billboard turning the mesh about its pivot, with or without the instance's scale.
    Billboard,
}

/// How a World Position Offset's reach follows each instance (M21 21.84; Unreal's per-component
/// bounds): culling grows an instance's bounds by its own reach, so a scaled or large instance
/// is never culled early.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Default,
    serde::Serialize,
    serde::Deserialize,
    concordia_reflect::Reflect,
)]
#[serde(default, deny_unknown_fields)]
pub struct OffsetScaling {
    /// What the bound is measured in.
    pub space: OffsetSpace,
    /// Reach per unit of the mesh's radius (its farthest bounds corner from its origin).
    pub per_radius: f32,
}

impl OffsetScaling {
    /// Whether the offset is clamped to the bound (world units, no mesh-relative part); else the
    /// bound only sizes culling and the offset moves as the code says (Godot never clamps).
    pub fn clamps(&self) -> bool {
        self.space == OffsetSpace::World && self.per_radius == 0.0
    }

    /// The world reach of an instance whose largest axis scale is `scale`, of a mesh whose
    /// radius is `radius` (its own units), for a material bound of `bound`.
    pub fn reach(&self, bound: f32, scale: f32, radius: f32) -> f32 {
        let finite = |x: f32| if x.is_finite() { x.max(0.0) } else { 0.0 };
        let (bound, scale, radius) = (finite(bound), finite(scale), finite(radius));
        let relative = finite(self.per_radius) * radius;
        match self.space {
            OffsetSpace::World => bound + relative * scale,
            OffsetSpace::Object => (bound + relative) * scale,
            // A billboard may drop the instance's scale (drawn at the mesh's own size) or keep it.
            OffsetSpace::Billboard => (bound + relative) * scale.max(1.0),
        }
    }
}
