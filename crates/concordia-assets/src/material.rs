//! The Substrate-style material model (ADR-0068): slabs combined by vertical layering, horizontal
//! mixing and coverage, stored as a flat map of named nodes (the contents of a `.material.ron`).

use std::collections::{BTreeMap, BTreeSet};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::AssetRef;
use crate::data::{AlphaMode, DepthWrite, FaceCull};
use crate::material_light::LightModel;
use crate::material_m1::M1Material;
use crate::material_slang::SlangMaterial;
use concordia_material_graph::slang::SlangBindError;
use concordia_material_graph::{
    FOG_DENSITY, PIXEL_DEPTH_OFFSET, ParamValue, ShaderDomain, ShaderError, ShaderGraph,
    ShaderProgram, SlangProblem, WORLD_POSITION_OFFSET, domain_code_problem,
    scene_domain_code_problem,
};

/// A layered material: named nodes, the root node, and how the surface is drawn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Material {
    /// Slabs and the operators combining them, by name.
    pub nodes: BTreeMap<String, MaterialNode>,
    /// The node whose result is the surface.
    pub root: String,
    /// Alpha handling: the blend mode.
    pub alpha_mode: AlphaMode,
    /// Which faces are culled (`Disabled` draws both; replaces `double_sided`, still read).
    pub cull: FaceCull,
    /// Test depth against what is drawn before (off: drawn over it).
    pub depth_test: bool,
    /// Whether it writes depth (`Auto`: as its alpha mode does).
    pub depth_write: DepthWrite,
    /// Ignore lighting: the root's base color plus emission.
    pub unlit: bool,
    /// Seen through the fog: height fog, the froxel fog and fog volumes (M21 21.48; Unreal's
    /// translucent "Apply Fogging"; Godot's `fog_disabled` turns it off).
    pub fog: bool,
    /// Shadows darken it (M21 21.48; Unreal's primitive "Receives Shadows"-style setting per
    /// material; Godot's `shadows_disabled` turns it off). Casting stays the mesh's.
    pub receive_shadows: bool,
    /// Lit by the ambient light, the environment and GI (M21 21.85; Unreal's per-primitive
    /// indirect lighting off; Godot's `ambient_light_disabled` turns it off). Lights and
    /// emission stay.
    pub ambient: bool,
    /// The longest World Position Offset in metres: `vertex.world_position_offset` is clamped to
    /// it and culling bounds grow by it; 0 is none (unclamped, bounds not grown; Unreal's 0).
    #[reflect(range(min = 0.0, max = 1000.0))]
    pub max_world_position_offset: f32,
    /// Expression nodes driving node inputs (ADR-0386); with `slang`, the code's CPU stand-in.
    pub shader: Option<ShaderGraph>,
    /// A hand-written Slang file the GPU runs in place of the graph.
    pub slang: Option<SlangMaterial>,
    /// What the material shades: a surface (the default) or a decal projected onto surfaces.
    pub domain: MaterialDomain,
    /// The material it instances, by reference or source path (M21 21.61; Unreal's
    /// `UMaterialInstance::Parent`, a Godot `ShaderMaterial`'s `shader`); `None` for a base one.
    pub parent: Option<String>,
    /// Where a `PostProcess` material runs in the post chain (M21 21.86; Unreal's Blendable
    /// Location); other domains keep the default.
    pub blendable_location: BlendableLocation,
}

/// What a material shades (ADR-0441 7; Unreal's Material Domain).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum MaterialDomain {
    /// A mesh's surface.
    #[default]
    Surface,
    /// A decal (M21 21.18): one slab whose base colour and alpha, normal map, metallic-roughness
    /// and occlusion maps and emission are projected onto the surfaces a `Decal` overlaps.
    Decal,
    /// The sky (M21 21.17; Unreal's IsSky): one slab whose emission (driven by the view
    /// direction, the sun and the time) is the sky's radiance toward the camera.
    Sky,
    /// A fog volume's medium (M21 21.17; Unreal's Volume domain): one slab whose base colour is the
    /// albedo and emission the emitted light per metre, with `fog.density` the extinction per
    /// metre at each point of the volume.
    Fog,
    /// A UI widget's box (M21 21.40; Unreal's User Interface domain, Godot's `canvas_item`
    /// shaders): one unlit slab whose base colour and alpha (driven by the widget's UV, size,
    /// tint and the time) are the pixel's straight-alpha colour.
    Ui,
    /// A pass over the scene at its `blendable_location`, before tone mapping by default (M21
    /// 21.61, 21.86; Unreal's Post Process domain): one unlit slab, run like a `Ui` one over its
    /// widget's box, reading the scene colour (`SceneTexture:PostProcessInput0`); its base colour
    /// is mixed over the scene by its alpha.
    PostProcess,
}

/// Where a post-process material runs (M21 21.86; Unreal's Blendable Location).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum BlendableLocation {
    /// Over the scene's HDR colour, before tone mapping (after motion blur, before bloom).
    #[default]
    BeforeTonemapping,
    /// Over the tonemapped, display-encoded (sRGB) colour, under the UI (Unreal's After
    /// Tonemapping; Godot's 2D canvas reading `hint_screen_texture`).
    AfterTonemapping,
}

impl MaterialDomain {
    /// The domain its shader graph runs in (decals run none: surface rules apply).
    pub fn shader_domain(self) -> ShaderDomain {
        match self {
            Self::Surface | Self::Decal => ShaderDomain::Surface,
            Self::Sky => ShaderDomain::Sky,
            Self::Fog => ShaderDomain::Fog,
            Self::Ui | Self::PostProcess => ShaderDomain::Ui,
        }
    }
}

/// One node of a material: a slab or an operator over other nodes (by name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[allow(
    clippy::large_enum_variant,
    reason = "a material has a few nodes; reflection has no Box"
)]
pub enum MaterialNode {
    /// A slab: one BSDF closure.
    Slab(Slab),
    /// `top` layered over `bottom`; light reaches the bottom through the top.
    Vertical {
        /// The upper node.
        top: String,
        /// The lower node.
        bottom: String,
    },
    /// `a` and `b` side by side; `mix` of the surface is `b`.
    Horizontal {
        /// The node at mix 0.
        a: String,
        /// The node at mix 1.
        b: String,
        /// Fraction of the surface that is `b`.
        #[reflect(range(min = 0.0, max = 1.0))]
        mix: f32,
        /// Per-pixel mix (R, linear), multiplied by `mix`.
        mix_texture: Option<AssetRef>,
        /// The UV set and transform `mix_texture` is read with.
        #[serde(default)]
        mix_uv: TextureUv,
    },
    /// `node` covers only `coverage` of the surface; the rest shows what is below.
    Coverage {
        /// The covering node.
        node: String,
        /// Covered fraction.
        #[reflect(range(min = 0.0, max = 1.0))]
        coverage: f32,
    },
}

/// A slab: an interface (specular) over a medium (diffuse), with optional features.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Slab {
    /// Linear base color; alpha is the slab's opacity.
    #[reflect(widget = "color")]
    pub base_color: [f32; 4],
    /// Base color texture (sRGB).
    pub base_color_texture: Option<AssetRef>,
    /// Metalness 0..1.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub metallic: f32,
    /// Dielectric specular 0..1 (F0 = 0.08 × specular; 0.5 is F0 0.04).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub specular: f32,
    /// Perceptual roughness 0..1.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub roughness: f32,
    /// Metallic (B) and roughness (G) texture (linear).
    pub metallic_roughness_texture: Option<AssetRef>,
    /// Tangent-space normal map (linear).
    pub normal_texture: Option<AssetRef>,
    /// Normal map strength.
    #[reflect(range(min = 0.0, max = 10.0))]
    pub normal_scale: f32,
    /// Ambient occlusion texture (R, linear).
    pub occlusion_texture: Option<AssetRef>,
    /// Occlusion strength.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub occlusion_strength: f32,
    /// Linear emissive color.
    #[reflect(widget = "color")]
    pub emissive: [f32; 3],
    /// Emissive multiplier.
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub emissive_strength: f32,
    /// Emissive texture (sRGB).
    pub emissive_texture: Option<AssetRef>,
    /// Light passing through the slab's medium at normal incidence (matters above another node).
    #[reflect(widget = "color")]
    pub transmittance: [f32; 3],
    /// A second, blended specular lobe.
    pub haze: Option<Haze>,
    /// A sheen lobe for cloth and dust.
    pub fuzz: Option<Fuzz>,
    /// Light scattering under the surface (a forward approximation).
    pub subsurface: Option<Subsurface>,
    /// An interference film on the interface.
    pub thin_film: Option<ThinFilm>,
    /// The UV set and transform `base_color_texture` is read with.
    pub base_color_uv: TextureUv,
    /// The UV set and transform `metallic_roughness_texture` is read with.
    pub metallic_roughness_uv: TextureUv,
    /// The UV set and transform `normal_texture` is read with.
    pub normal_uv: TextureUv,
    /// The UV set and transform `occlusion_texture` is read with.
    pub occlusion_uv: TextureUv,
    /// The UV set and transform `emissive_texture` is read with.
    pub emissive_uv: TextureUv,
    /// Project the slab's textures along the three axes instead of reading a UV set.
    pub triplanar: Option<Triplanar>,
    /// Its own response to each light instead of its BSDF's (M21 21.16; Godot's `light()`):
    /// toon, wrap and rim presets or the material's light function. No haze, fuzz, subsurface
    /// or thin film with it.
    pub light: Option<LightModel>,
}

/// Which of a mesh's UV sets a texture reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum UvSet {
    /// The first set (`uv0`).
    #[default]
    Uv0,
    /// The second set (`uv1`; meshes without one use `uv0`).
    Uv1,
}

/// How a texture slot reads its UVs: a set, then `KHR_texture_transform`'s offset, rotation and
/// scale (uv' = T(offset) · R(rotation) · S(scale) · uv).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct TextureUv {
    /// The UV set read.
    pub set: UvSet,
    /// Added last, in UV units.
    pub offset: [f32; 2],
    /// Counter-clockwise rotation about the UV origin, in radians.
    pub rotation: f32,
    /// Applied first, per axis.
    pub scale: [f32; 2],
    /// How the slot filters its texture (M21 21.81; Unreal's texture Filter, Godot's
    /// `texture_filter`).
    pub filter: TextureFilter,
}

/// How a texture is filtered between texels (M21 21.81; Unreal's `TextureFilter`: `TF_Default`,
/// `TF_Nearest`, `TF_Bilinear`/`TF_Trilinear`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Reflect)]
pub enum TextureFilter {
    /// The engine's material filter: trilinear, anisotropic.
    #[default]
    Default,
    /// The nearest texel of the nearest mip (pixel art).
    Nearest,
    /// Filtered between texels and mips (the default sampler).
    Linear,
}

impl TextureFilter {
    /// Whether this is [`TextureFilter::Default`].
    pub fn is_default(&self) -> bool {
        *self == Self::Default
    }
}

/// The space triplanar projection works in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum ProjectionSpace {
    /// World positions and normals: textures stay put as the object moves.
    #[default]
    World,
    /// The object's own positions and normals: textures move with it.
    Object,
}

/// How triplanar normal maps are combined with the surface normal per axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum NormalBlend {
    /// Whiteout blend (cheap).
    #[default]
    Whiteout,
    /// Reoriented normal mapping (RNM).
    Reoriented,
}

/// Triplanar projection: each texture is read along the three axes and blended by the normal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Triplanar {
    /// World or object space.
    pub space: ProjectionSpace,
    /// Texture repeats per metre (before each slot's transform).
    #[reflect(range(min = 0.0001, max = 10000.0))]
    pub scale: f32,
    /// Blend exponent on the normal's components (higher is a sharper change of axis).
    #[reflect(range(min = 0.0, max = 64.0))]
    pub sharpness: f32,
    /// How normal maps are blended.
    pub normal_blend: NormalBlend,
}

impl Default for TextureUv {
    fn default() -> Self {
        Self {
            set: UvSet::Uv0,
            offset: [0.0; 2],
            rotation: 0.0,
            scale: [1.0; 2],
            filter: TextureFilter::Default,
        }
    }
}

impl Default for Triplanar {
    fn default() -> Self {
        Self {
            space: ProjectionSpace::World,
            scale: 1.0,
            sharpness: 1.0,
            normal_blend: NormalBlend::Whiteout,
        }
    }
}

impl TextureUv {
    /// Whether this is set 0 with the identity transform and the default filter.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The set and transform alone (the default filter).
    pub fn transform(&self) -> Self {
        Self {
            filter: TextureFilter::Default,
            ..*self
        }
    }

    /// Whether texels are read nearest.
    pub fn nearest(&self) -> bool {
        self.filter == TextureFilter::Nearest
    }

    fn check_ranges(&self, field: &str) -> Result<(), MaterialError> {
        all_in_range(&format!("{field}.offset"), &self.offset, f32::MIN, f32::MAX)?;
        in_range(
            &format!("{field}.rotation"),
            self.rotation,
            f32::MIN,
            f32::MAX,
        )?;
        all_in_range(&format!("{field}.scale"), &self.scale, f32::MIN, f32::MAX)
    }
}

impl Triplanar {
    /// The smallest projection scale.
    pub const MIN_SCALE: f32 = 1.0e-4;
    /// The largest projection scale.
    pub const MAX_SCALE: f32 = 1.0e4;
    /// The largest blend sharpness.
    pub const MAX_SHARPNESS: f32 = 64.0;

    fn check_ranges(&self, field: &str) -> Result<(), MaterialError> {
        in_range(
            &format!("{field}.scale"),
            self.scale,
            Self::MIN_SCALE,
            Self::MAX_SCALE,
        )?;
        in_range(
            &format!("{field}.sharpness"),
            self.sharpness,
            0.0,
            Self::MAX_SHARPNESS,
        )
    }
}

/// Haze: a second specular lobe sharing the slab's F0.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Haze {
    /// Perceptual roughness of the second lobe.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub roughness: f32,
    /// Weight of the second lobe.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub weight: f32,
}

/// Fuzz: a Charlie sheen lobe over the slab.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Fuzz {
    /// Sheen color (its maximum is the fuzz amount).
    #[reflect(widget = "color")]
    pub color: [f32; 3],
    /// Perceptual sheen roughness.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub roughness: f32,
}

/// Subsurface scattering: wrapped diffuse per channel from the mean free path.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Subsurface {
    /// Mean free path per channel, in metres (0..0.1).
    pub mean_free_path: [f32; 3],
}

/// A thin dielectric film on the interface (soap bubbles, oil, anodized metal).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ThinFilm {
    /// Film thickness in nanometres.
    #[reflect(range(min = 0.0, max = 2000.0))]
    pub thickness_nm: f32,
    /// Film index of refraction.
    #[reflect(range(min = 1.0, max = 3.0))]
    pub ior: f32,
}

/// A material is malformed (each error names the node or field).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MaterialError {
    /// The root names no node.
    #[error("material root {root:?} names no node; nodes: {known}")]
    MissingRoot {
        /// The root.
        root: String,
        /// Node names.
        known: String,
    },
    /// An operator names a node that doesn't exist.
    #[error("node {from:?} refers to {node:?}, which doesn't exist")]
    MissingNode {
        /// The referring node.
        from: String,
        /// The missing name.
        node: String,
    },
    /// Nodes refer to each other in a cycle.
    #[error("material nodes form a cycle: {}", path.join(" -> "))]
    Cycle {
        /// The cycle, starting and ending at the same node.
        path: Vec<String>,
    },
    /// A node is not reachable from the root.
    #[error("node {node:?} is not used by the root {root:?}")]
    Unreachable {
        /// The unused node.
        node: String,
        /// The root.
        root: String,
    },
    /// A node name is empty or uses characters other than letters, digits, `_` and `-`.
    #[error("node name {0:?} must be non-empty and use only letters, digits, '_' and '-'")]
    BadName(String),
    /// A value is out of its range or not finite.
    #[error("{field}: {value} is outside {min}..={max}")]
    OutOfRange {
        /// The field, as `node.field[index]`.
        field: String,
        /// The value.
        value: f32,
        /// Lowest allowed.
        min: f32,
        /// Highest allowed.
        max: f32,
    },
    /// A mask cutoff outside 0..=1 or not finite.
    #[error("alpha_mode.cutoff: {0} is outside 0..=1")]
    Cutoff(f32),
    /// The text is not a material.
    #[error("material text: {0}")]
    Parse(String),
    /// The shader graph is malformed (the first of its problems).
    #[error("{first}{}", more_suffix(*more))]
    Shader {
        /// The first problem.
        first: ShaderError,
        /// How many more there are.
        more: usize,
    },
    /// An opaque or masked material reads the scene behind it (M21 21.15), as Unreal refuses.
    #[error(
        "the shader reads {reads}, which only translucent materials (Blend, Additive, \
         Premultiplied, Modulate) may read: the scene behind a surface is drawn before \
         translucent surfaces and after opaque ones; this material is {mode}: set alpha_mode \
         to a translucent mode or remove the read"
    )]
    SceneRead {
        /// What it reads (`SceneColor`, `SceneDepth`).
        reads: String,
        /// Its alpha mode.
        mode: String,
    },
    /// The Slang material is malformed (M21 21.14a): its file, stand-in or bound.
    #[error("slang: {0}")]
    Slang(String),
    /// The Slang material's values or stand-in don't fit its file's header.
    #[error("slang: {0}")]
    SlangBind(#[from] SlangBindError),
    /// The material doesn't fit its domain (M21 21.18).
    #[error("domain: {0}")]
    Domain(String),
    /// A custom-lit slab doesn't fit its material (M21 21.16): features beside it, or a light
    /// function it reads that the shader doesn't drive.
    #[error("{node}.light: {message}")]
    Light {
        /// The slab.
        node: String,
        /// What's wrong.
        message: String,
    },
    /// The Slang file has problems, each at its line.
    #[error("{}", problems.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"))]
    SlangSource {
        /// Every problem found.
        problems: Vec<SlangProblem>,
    },
}

fn more_suffix(more: usize) -> String {
    match more {
        0 => String::new(),
        n => format!(" (and {n} more)"),
    }
}

impl MaterialError {
    /// The value at fault, as `node.field[index]` (range errors).
    pub fn field(&self) -> Option<&str> {
        match self {
            Self::OutOfRange { field, .. } => Some(field),
            Self::Cutoff(_) => Some("alpha_mode.cutoff"),
            Self::SceneRead { .. } => Some("alpha_mode"),
            Self::Shader { first, .. } => first.drive.as_deref(),
            Self::Slang(_) | Self::SlangBind(_) | Self::SlangSource { .. } => Some("slang"),
            Self::Domain(_) => Some("domain"),
            Self::Light { .. } => Some("light"),
            _ => None,
        }
    }

    /// The node at fault (reference, reachability, name and range errors).
    pub fn node(&self) -> Option<&str> {
        match self {
            Self::MissingNode { from, .. } => Some(from),
            Self::Unreachable { node, .. } => Some(node),
            Self::BadName(name) => Some(name),
            Self::Cycle { path } => path.first().map(String::as_str),
            Self::OutOfRange { field, .. } => field.split('.').next(),
            Self::Shader { first, .. } => first.node.as_deref(),
            Self::Light { node, .. } => Some(node),
            Self::MissingRoot { .. }
            | Self::Cutoff(_)
            | Self::SceneRead { .. }
            | Self::Parse(_)
            | Self::Slang(_)
            | Self::SlangBind(_)
            | Self::SlangSource { .. }
            | Self::Domain(_) => None,
        }
    }
}

impl Default for Material {
    fn default() -> Self {
        Self {
            nodes: BTreeMap::from([(SURFACE.to_owned(), MaterialNode::Slab(Slab::default()))]),
            root: SURFACE.to_owned(),
            alpha_mode: AlphaMode::Opaque,
            cull: FaceCull::Back,
            depth_test: true,
            depth_write: DepthWrite::Auto,
            unlit: false,
            fog: true,
            receive_shadows: true,
            ambient: true,
            max_world_position_offset: Material::DEFAULT_MAX_WORLD_POSITION_OFFSET,
            shader: None,
            slang: None,
            domain: MaterialDomain::Surface,
            parent: None,
            blendable_location: BlendableLocation::BeforeTonemapping,
        }
    }
}

impl Default for Slab {
    fn default() -> Self {
        Self {
            base_color: [0.8, 0.8, 0.8, 1.0],
            base_color_texture: None,
            metallic: 0.0,
            specular: 0.5,
            roughness: 0.5,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive: [0.0; 3],
            emissive_strength: 1.0,
            emissive_texture: None,
            transmittance: [0.0; 3],
            haze: None,
            fuzz: None,
            subsurface: None,
            thin_film: None,
            base_color_uv: TextureUv::default(),
            metallic_roughness_uv: TextureUv::default(),
            normal_uv: TextureUv::default(),
            occlusion_uv: TextureUv::default(),
            emissive_uv: TextureUv::default(),
            triplanar: None,
            light: None,
        }
    }
}

/// The first text value in a shader graph that isn't an asset reference (text values are textures).
/// The first texture value that isn't a texture reference, with its parameter's name.
fn bad_texture_value(values: &BTreeMap<String, ParamValue>) -> Option<(&str, &str)> {
    values.iter().find_map(|(name, v)| match v {
        ParamValue::Texture(t) if t.parse::<AssetRef>().is_err() => {
            Some((name.as_str(), t.as_str()))
        }
        _ => None,
    })
}

fn bad_texture(graph: &ShaderGraph) -> Option<ShaderError> {
    graph.nodes.iter().find_map(|(name, node)| {
        node.inputs.iter().find_map(|(pin, input)| match input {
            concordia_graph::Input::Value(concordia_graph::Literal::Text(t))
                if t.parse::<AssetRef>().is_err() =>
            {
                Some(ShaderError::at(
                    name,
                    Some(pin),
                    format!(
                        "{t:?} is not a texture reference (asset:<uuid> or builtin:texture/<name>)"
                    ),
                ))
            }
            _ => None,
        })
    })
}

/// A slab's drivable inputs and their widths (`occlusion` multiplies the occlusion texture's;
/// `normal` is tangent-space and replaces the normal map's).
pub const SLAB_TARGETS: [(&str, u8); 9] = [
    ("base_color", 4),
    ("metallic", 1),
    ("roughness", 1),
    ("specular", 1),
    ("occlusion", 1),
    ("normal", 3),
    ("emissive", 3),
    ("emissive_strength", 1),
    ("transmittance", 3),
];

/// What a sky material's root slab drives: its radiance is emissive × emissive_strength.
pub const SKY_TARGETS: [(&str, u8); 2] = [("emissive", 3), ("emissive_strength", 1)];

/// What a fog material's root slab drives: base colour (albedo) and emission (per metre).
pub const FOG_TARGETS: [(&str, u8); 3] =
    [("base_color", 4), ("emissive", 3), ("emissive_strength", 1)];

/// What a UI material's root slab drives: its base colour and alpha (M21 21.40).
pub const UI_TARGETS: [(&str, u8); 1] = [("base_color", 4)];

/// The node name a migrated or default material uses for its one slab.
pub const SURFACE: &str = "surface";

impl Material {
    /// The default World Position Offset bound, in metres.
    pub const DEFAULT_MAX_WORLD_POSITION_OFFSET: f32 = 1.0;
    /// The largest World Position Offset bound, in metres.
    pub const MAX_WORLD_POSITION_OFFSET: f32 = 1000.0;

    /// Checks names, references, cycles, reachability and value ranges.
    pub fn validate(&self) -> Result<(), MaterialError> {
        for name in self.nodes.keys() {
            check_name(name)?;
        }
        if !self.nodes.contains_key(&self.root) {
            let known = self.nodes.keys().cloned().collect::<Vec<_>>().join(", ");
            return Err(MaterialError::MissingRoot {
                root: self.root.clone(),
                known,
            });
        }
        for (name, node) in &self.nodes {
            for child in node.children() {
                if !self.nodes.contains_key(child) {
                    return Err(MaterialError::MissingNode {
                        from: name.clone(),
                        node: child.to_owned(),
                    });
                }
            }
        }
        self.check_acyclic()?;
        let reachable = self.reachable();
        if let Some(node) = self.nodes.keys().find(|n| !reachable.contains(n.as_str())) {
            return Err(MaterialError::Unreachable {
                node: node.clone(),
                root: self.root.clone(),
            });
        }
        self.nodes
            .iter()
            .try_for_each(|(name, node)| node.check_ranges(name))?;
        self.check_cutoff()?;
        in_range(
            "max_world_position_offset",
            self.max_world_position_offset,
            0.0,
            Self::MAX_WORLD_POSITION_OFFSET,
        )?;
        self.check_slang()?;
        self.check_domain()?;
        self.check_lights()?;
        let program = self.shader_program()?;
        self.check_scene_reads(program.as_ref())
    }

    /// Only translucent materials may read the scene behind them (M21 21.15).
    fn check_scene_reads(&self, program: Option<&ShaderProgram>) -> Result<(), MaterialError> {
        let reads = program.map(ShaderProgram::scene_reads).unwrap_or_default();
        // A post-process pass runs over the finished scene (M21 21.61), so it may read it.
        let post = self.domain == MaterialDomain::PostProcess;
        if !reads.any() || post || self.alpha_mode.is_translucent() {
            return Ok(());
        }
        Err(MaterialError::SceneRead {
            reads: reads.names().join(" and "),
            mode: format!("{:?}", self.alpha_mode),
        })
    }

    /// A decal material is one slab drawn by factors and textures, with no graph, Slang code or
    /// World Position Offset (M21 21.18): the forward pass reads its rows per decal.
    fn check_domain(&self) -> Result<(), MaterialError> {
        let fail = |m: &str| Err(MaterialError::Domain(m.to_owned()));
        let single =
            matches!(self.node(&self.root), Some(MaterialNode::Slab(_))) && self.nodes.len() == 1;
        let lit = self
            .nodes
            .values()
            .any(|n| matches!(n, MaterialNode::Slab(s) if s.light.is_some()));
        let post = self.domain == MaterialDomain::PostProcess;
        if !post && self.blendable_location != BlendableLocation::default() {
            return fail("a blendable location is for post-process materials");
        }
        if self.domain != MaterialDomain::Surface && lit {
            return fail(&format!(
                "a {} material isn't lit by the scene's lights; a light model is for surfaces",
                format!("{:?}", self.domain).to_lowercase()
            ));
        }
        match self.domain {
            MaterialDomain::Surface => return Ok(()),
            MaterialDomain::Sky
            | MaterialDomain::Fog
            | MaterialDomain::Ui
            | MaterialDomain::PostProcess => {
                return match single {
                    true => self.check_domain_code(),
                    false => fail(&format!(
                        "a {} material is a single slab (its root)",
                        self.domain.shader_domain().name()
                    )),
                };
            }
            MaterialDomain::Decal => {}
        }
        if !single {
            return fail("a decal material is a single slab (its root)");
        }
        if self.shader.is_some() || self.slang.is_some() {
            return fail(
                "a decal material takes factors and textures; shader graphs and Slang code are \
                 surface-only for now",
            );
        }
        Ok(())
    }

    /// A custom-lit slab has none of the BSDF's optional lobes (its rows hold the light model),
    /// and every light drive it reads is driven; light drives need a slab reading them (M21 21.16).
    fn check_lights(&self) -> Result<(), MaterialError> {
        let drives = |t: &str| {
            self.shader
                .as_ref()
                .is_some_and(|g| g.drives.contains_key(t))
        };
        let mut read = BTreeSet::new();
        for (name, node) in &self.nodes {
            let MaterialNode::Slab(slab) = node else {
                continue;
            };
            let Some(model) = &slab.light else {
                continue;
            };
            let fail = |message: String| MaterialError::Light {
                node: name.clone(),
                message,
            };
            if slab.haze.is_some()
                || slab.fuzz.is_some()
                || slab.subsurface.is_some()
                || slab.thin_film.is_some()
            {
                return Err(fail(
                    "a custom-lit slab has no haze, fuzz, subsurface or thin film: its light \
                     model replaces the BSDF's response to lights"
                        .into(),
                ));
            }
            for target in model.function_targets() {
                if !drives(target) {
                    return Err(fail(format!(
                        "reads the light function's `{target}`, which the material's shader \
                         doesn't drive"
                    )));
                }
                read.insert(target);
            }
        }
        for target in [
            concordia_material_graph::LIGHT_DIFFUSE,
            concordia_material_graph::LIGHT_SPECULAR,
        ] {
            if drives(target) && !read.contains(target) {
                return Err(MaterialError::Light {
                    node: self.root.clone(),
                    message: format!(
                        "the shader drives `{target}` but no slab's light model reads it (set \
                         `light: (diffuse: Function)` or `specular: Function` on a slab)"
                    ),
                });
            }
        }
        Ok(())
    }

    /// A sky or fog material's Slang reads only its domain's inputs (M21 21.17; its graph is
    /// checked when compiled).
    fn check_domain_code(&self) -> Result<(), MaterialError> {
        let module = self.slang.as_ref().and_then(|s| s.module.as_ref());
        let Some(module) = module else {
            return Ok(());
        };
        let problem = match self.domain {
            // A post-process pass has the scene behind it (M21 21.61).
            MaterialDomain::PostProcess => scene_domain_code_problem,
            _ => domain_code_problem,
        };
        match problem(&module.code, self.domain.shader_domain()) {
            Some((at, why)) => {
                let line = module.code[..at].matches('\n').count() + 1;
                Err(MaterialError::Slang(format!(
                    "{}:{line}: {why}",
                    module.file
                )))
            }
            None => Ok(()),
        }
    }

    /// Whether it is a decal material (M21 21.18).
    pub fn is_decal(&self) -> bool {
        self.domain == MaterialDomain::Decal
    }

    /// A Slang material names a `.slang` file, has a CPU stand-in, valid texture values and one
    /// World Position Offset bound (M21 21.14a).
    fn check_slang(&self) -> Result<(), MaterialError> {
        let Some(slang) = &self.slang else {
            return Ok(());
        };
        let fail = |m: String| Err(MaterialError::Slang(m));
        if !slang.file.ends_with(".slang") {
            return fail(format!("file {:?} must name a .slang file", slang.file));
        }
        if self.shader.as_ref().is_none_or(ShaderGraph::is_empty) {
            return fail(
                "a Slang material needs its CPU stand-in as the `shader` graph (constant drives \
                 or a graph driving what the Slang declares)"
                    .to_owned(),
            );
        }
        let values = slang.values();
        if let Some((name, t)) = bad_texture_value(&values) {
            return fail(format!(
                "parameter `{name}`: {t:?} is not a texture reference (asset:<uuid> or \
                 builtin:texture/<name>)"
            ));
        }
        // A declared 0 is no bound (M21 21.100), so any own bound tightens it.
        if let Some(declared) = slang.declared_bound()
            && declared != 0.0
            && self.max_world_position_offset != Self::DEFAULT_MAX_WORLD_POSITION_OFFSET
            && self.max_world_position_offset > declared
        {
            return fail(format!(
                "the Slang file declares max_world_position_offset {declared}; the material's {} \
                 may only tighten it",
                self.max_world_position_offset
            ));
        }
        Ok(())
    }

    /// A mask's cutoff must be in 0..=1.
    fn check_cutoff(&self) -> Result<(), MaterialError> {
        match self.alpha_mode {
            AlphaMode::Mask { cutoff } if !(0.0..=1.0).contains(&cutoff) => {
                Err(MaterialError::Cutoff(cutoff))
            }
            _ => Ok(()),
        }
    }

    /// Whether it writes depth, `Auto` resolved by the alpha mode.
    #[inline]
    pub fn writes_depth(&self) -> bool {
        match self.depth_write {
            DepthWrite::Auto => !self.alpha_mode.is_translucent(),
            DepthWrite::On => true,
            DepthWrite::Off => false,
            DepthWrite::Prepass => !self.alpha_mode.is_translucent(),
        }
    }

    /// Whether its opaque-enough pixels write depth in a pass before it blends
    /// ([`DepthWrite::Prepass`] on a translucent surface; M21 21.50).
    #[inline]
    pub fn depth_prepass(&self) -> bool {
        self.depth_write == DepthWrite::Prepass && self.alpha_mode.is_translucent()
    }

    /// The inputs a shader graph may drive, as `<node>.<field>`, with their widths: a surface's
    /// node fields, its World Position Offset, Pixel Depth Offset (M21 21.71) and own fog (M21
    /// 21.78); a sky's root emission; a fog volume's root
    /// albedo and emission and `fog.density` (M21 21.17).
    pub fn shader_targets(&self) -> BTreeMap<String, u8> {
        let root = |fields: &[(&str, u8)]| -> BTreeMap<String, u8> {
            fields
                .iter()
                .map(|(f, w)| (format!("{}.{f}", self.root), *w))
                .collect()
        };
        match self.domain {
            MaterialDomain::Sky => return root(&SKY_TARGETS),
            MaterialDomain::Ui | MaterialDomain::PostProcess => return root(&UI_TARGETS),
            MaterialDomain::Fog => {
                let mut out = root(&FOG_TARGETS);
                out.insert(FOG_DENSITY.to_owned(), 1);
                return out;
            }
            MaterialDomain::Surface | MaterialDomain::Decal => {}
        }
        let mut out = BTreeMap::new();
        for (name, node) in &self.nodes {
            let fields: &[(&str, u8)] = match node {
                MaterialNode::Slab(_) => &SLAB_TARGETS,
                MaterialNode::Horizontal { .. } => &[("mix", 1)],
                MaterialNode::Coverage { .. } => &[("coverage", 1)],
                MaterialNode::Vertical { .. } => &[],
            };
            for (field, width) in fields {
                out.insert(format!("{name}.{field}"), *width);
            }
        }
        out.insert(WORLD_POSITION_OFFSET.to_owned(), 3);
        out.insert(PIXEL_DEPTH_OFFSET.to_owned(), 1);
        out.insert(concordia_material_graph::PIXEL_FOG.to_owned(), 4);
        for light in [
            concordia_material_graph::LIGHT_DIFFUSE,
            concordia_material_graph::LIGHT_SPECULAR,
        ] {
            out.insert(light.to_owned(), 3);
        }
        out
    }

    /// The World Position Offset bound when the shader graph drives the offset (M21 21.13):
    /// how far any vertex may move, so culling bounds grow by it (`None`: nothing moves).
    pub fn displacement(&self) -> Option<f32> {
        // A Slang file's declared bound is the ceiling; the material's own, when set, is tighter
        // (M21 21.81: a bound from its parameter values).
        let declared = self.slang.as_ref().and_then(SlangMaterial::declared_bound);
        let own = self.max_world_position_offset;
        let bound = match declared {
            // A declared 0 is no bound (M21 21.100): the material's own, when set, is the bound.
            Some(d) if d == 0.0 && own != Self::DEFAULT_MAX_WORLD_POSITION_OFFSET => own,
            Some(d) if own != Self::DEFAULT_MAX_WORLD_POSITION_OFFSET => d.min(own),
            Some(d) => d,
            None => own,
        };
        self.shader
            .as_ref()
            .is_some_and(|g| g.drives.contains_key(WORLD_POSITION_OFFSET))
            .then_some(bound)
    }

    /// How the World Position Offset bound follows each instance (M21 21.84): a Slang file's
    /// declaration, else world units.
    pub fn offset_scaling(&self) -> concordia_material_graph::OffsetScaling {
        self.slang
            .as_ref()
            .map(SlangMaterial::offset_scaling)
            .unwrap_or_default()
    }

    /// Whether the shader graph pushes pixels' depth (Pixel Depth Offset, M21 21.71): its draws
    /// write depth from the material, so every depth pass runs it.
    pub fn offsets_depth(&self) -> bool {
        self.shader
            .as_ref()
            .is_some_and(|g| g.drives.contains_key(PIXEL_DEPTH_OFFSET))
    }

    /// The compiled shader graph (`None` without one). A Slang material's is its stand-in with
    /// the Slang's parameters, and, once its file is read, the Slang as its GPU code.
    pub fn shader_program(&self) -> Result<Option<ShaderProgram>, MaterialError> {
        let Some(graph) = self.shader.as_ref().filter(|g| !g.is_empty()) else {
            return Ok(None);
        };
        let graph = match &self.slang {
            Some(slang) => std::borrow::Cow::Owned(graph.with_parameters(&slang.values())),
            None => std::borrow::Cow::Borrowed(graph),
        };
        if let Some(first) = bad_texture(&graph) {
            return Err(MaterialError::Shader { first, more: 0 });
        }
        let first = |mut errors: Vec<ShaderError>| MaterialError::Shader {
            more: errors.len() - 1,
            first: errors.swap_remove(0),
        };
        let program = ShaderProgram::compile(&graph, &self.shader_targets()).map_err(first)?;
        program
            .check_domain(self.domain.shader_domain())
            .map_err(first)?;
        match self
            .slang
            .as_ref()
            .and_then(|s| Some((s.module.as_ref()?, s)))
        {
            Some((module, slang)) => Ok(Some(program.with_slang(module, &slang.parameters)?)),
            None => Ok(Some(program)),
        }
    }

    /// One slab named `surface`, opaque and single-sided.
    pub fn from_slab(slab: Slab) -> Self {
        Self {
            nodes: BTreeMap::from([(SURFACE.to_owned(), MaterialNode::Slab(slab))]),
            ..Self::default()
        }
    }

    /// The texture slots that read UV set `set`, as "<node>.<slot>", in node order: slots with a
    /// texture, on reachable nodes, outside triplanar slabs (which read no UV set).
    pub fn slots_reading(&self, set: UvSet) -> Vec<String> {
        let mut out = Vec::new();
        for (name, node) in self
            .reachable()
            .into_iter()
            .filter_map(|n| self.nodes.get_key_value(n))
        {
            let slots = match node {
                MaterialNode::Slab(slab) => slab.textured_uv_slots(),
                MaterialNode::Horizontal {
                    mix_texture: Some(_),
                    mix_uv,
                    ..
                } => vec![("mix_uv", mix_uv)],
                _ => Vec::new(),
            };
            out.extend(
                slots
                    .into_iter()
                    .filter(|(_, uv)| uv.set == set)
                    .map(|(slot, _)| format!("{name}.{slot}")),
            );
        }
        out
    }

    /// Nodes reachable from the root, in name order (missing names are skipped).
    pub fn reachable(&self) -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![self.root.as_str()];
        while let Some(name) = stack.pop() {
            let Some((key, node)) = self.nodes.get_key_value(name) else {
                continue;
            };
            if seen.insert(key.as_str()) {
                stack.extend(node.children());
            }
        }
        seen
    }

    /// The node named `name`.
    pub fn node(&self, name: &str) -> Option<&MaterialNode> {
        self.nodes.get(name)
    }

    fn check_acyclic(&self) -> Result<(), MaterialError> {
        let mut done = BTreeSet::new();
        for start in self.nodes.keys() {
            let mut path = Vec::new();
            self.visit(start, &mut path, &mut done)?;
        }
        Ok(())
    }

    /// Depth-first search; `path` holds the nodes being visited, `done` the finished ones.
    fn visit<'a>(
        &'a self,
        name: &'a str,
        path: &mut Vec<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> Result<(), MaterialError> {
        if done.contains(name) {
            return Ok(());
        }
        if let Some(at) = path.iter().position(|n| *n == name) {
            let mut cycle: Vec<String> = path[at..].iter().map(|n| (*n).to_owned()).collect();
            cycle.push(name.to_owned());
            return Err(MaterialError::Cycle { path: cycle });
        }
        path.push(name);
        for child in self
            .nodes
            .get(name)
            .map(MaterialNode::children)
            .into_iter()
            .flatten()
        {
            self.visit(child, path, done)?;
        }
        path.pop();
        done.insert(name);
        Ok(())
    }
}

impl MaterialNode {
    /// The nodes this one combines (empty for a slab).
    pub fn children(&self) -> Vec<&str> {
        match self {
            Self::Slab(_) => Vec::new(),
            Self::Vertical { top, bottom } => vec![top, bottom],
            Self::Horizontal { a, b, .. } => vec![a, b],
            Self::Coverage { node, .. } => vec![node],
        }
    }

    fn check_ranges(&self, name: &str) -> Result<(), MaterialError> {
        match self {
            Self::Slab(slab) => slab.check_ranges(name),
            Self::Vertical { .. } => Ok(()),
            Self::Horizontal { mix, mix_uv, .. } => {
                in_range(&format!("{name}.mix"), *mix, 0.0, 1.0)?;
                mix_uv.check_ranges(&format!("{name}.mix_uv"))
            }
            Self::Coverage { coverage, .. } => {
                in_range(&format!("{name}.coverage"), *coverage, 0.0, 1.0)
            }
        }
    }
}

impl Slab {
    fn check_ranges(&self, name: &str) -> Result<(), MaterialError> {
        let field = |f: &str| format!("{name}.{f}");
        all_in_range(&field("base_color"), &self.base_color, 0.0, 1.0)?;
        in_range(&field("metallic"), self.metallic, 0.0, 1.0)?;
        in_range(&field("specular"), self.specular, 0.0, 1.0)?;
        in_range(&field("roughness"), self.roughness, 0.0, 1.0)?;
        in_range(&field("normal_scale"), self.normal_scale, 0.0, 10.0)?;
        in_range(
            &field("occlusion_strength"),
            self.occlusion_strength,
            0.0,
            1.0,
        )?;
        all_in_range(&field("emissive"), &self.emissive, 0.0, f32::MAX)?;
        in_range(
            &field("emissive_strength"),
            self.emissive_strength,
            0.0,
            1.0e6,
        )?;
        all_in_range(&field("transmittance"), &self.transmittance, 0.0, 1.0)?;
        if let Some(h) = &self.haze {
            in_range(&field("haze.roughness"), h.roughness, 0.0, 1.0)?;
            in_range(&field("haze.weight"), h.weight, 0.0, 1.0)?;
        }
        if let Some(f) = &self.fuzz {
            all_in_range(&field("fuzz.color"), &f.color, 0.0, 1.0)?;
            in_range(&field("fuzz.roughness"), f.roughness, 0.0, 1.0)?;
        }
        if let Some(s) = &self.subsurface {
            all_in_range(
                &field("subsurface.mean_free_path"),
                &s.mean_free_path,
                0.0,
                MAX_MEAN_FREE_PATH,
            )?;
        }
        if let Some(t) = &self.thin_film {
            in_range(
                &field("thin_film.thickness_nm"),
                t.thickness_nm,
                0.0,
                2000.0,
            )?;
            in_range(&field("thin_film.ior"), t.ior, 1.0, 3.0)?;
        }
        for (slot, uv) in self.uv_slots() {
            uv.check_ranges(&field(slot))?;
        }
        if let Some(t) = &self.triplanar {
            t.check_ranges(&field("triplanar"))?;
        }
        if let Some(l) = &self.light {
            l.check_ranges(&field("light"))?;
        }
        Ok(())
    }

    /// The UV settings of the slots that read a UV set: those with a texture, unless triplanar.
    pub fn textured_uv_slots(&self) -> Vec<(&'static str, &TextureUv)> {
        if self.triplanar.is_some() {
            return Vec::new();
        }
        let textures = [
            &self.base_color_texture,
            &self.metallic_roughness_texture,
            &self.normal_texture,
            &self.occlusion_texture,
            &self.emissive_texture,
        ];
        self.uv_slots()
            .into_iter()
            .zip(textures)
            .filter(|(_, texture)| texture.is_some())
            .map(|(slot, _)| slot)
            .collect()
    }

    /// Each texture slot's UV settings, by field name.
    pub fn uv_slots(&self) -> [(&'static str, &TextureUv); 5] {
        [
            ("base_color_uv", &self.base_color_uv),
            ("metallic_roughness_uv", &self.metallic_roughness_uv),
            ("normal_uv", &self.normal_uv),
            ("occlusion_uv", &self.occlusion_uv),
            ("emissive_uv", &self.emissive_uv),
        ]
    }
}

/// The longest subsurface mean free path, in metres.
pub const MAX_MEAN_FREE_PATH: f32 = 0.1;

fn check_name(name: &str) -> Result<(), MaterialError> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(MaterialError::BadName(name.to_owned()))
    }
}

pub(crate) fn in_range(field: &str, value: f32, min: f32, max: f32) -> Result<(), MaterialError> {
    if (min..=max).contains(&value) {
        return Ok(());
    }
    Err(MaterialError::OutOfRange {
        field: field.to_owned(),
        value,
        min,
        max,
    })
}

fn all_in_range(field: &str, values: &[f32], min: f32, max: f32) -> Result<(), MaterialError> {
    values
        .iter()
        .enumerate()
        .try_for_each(|(i, v)| in_range(&format!("{field}[{i}]"), *v, min, max))
}

/// Which format a `.material.ron` file was written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialFormat {
    /// The layered format (ADR-0068).
    Layered,
    /// M1's flat metallic-roughness format, migrated to one slab named `surface`.
    M1,
}

/// Reads `.material.ron` text: the layered format, or an M1 flat material migrated to one slab.
pub fn read_material(text: &str) -> Result<Material, MaterialError> {
    read_material_with_format(text).map(|(material, _)| material)
}

/// [`read_material`], also saying which format the text was in.
pub fn read_material_with_format(text: &str) -> Result<(Material, MaterialFormat), MaterialError> {
    let read = match read_layered(text) {
        Ok(material) => (material, MaterialFormat::Layered),
        Err(layered) => match concordia_scene::read_document::<M1Material>(text) {
            Ok(m1) => (m1.migrate(), MaterialFormat::M1),
            Err(_) => return Err(layered),
        },
    };
    read.0.validate()?;
    Ok(read)
}

/// Layered text; text spelling the cull as `double_sided` (before M21 21.12) is migrated.
fn read_layered(text: &str) -> Result<Material, MaterialError> {
    let parse = |e: String| MaterialError::Parse(e);
    let error = match concordia_scene::read_document::<Material>(text) {
        Ok(material) => return Ok(material),
        Err(e) => parse(e.to_string()),
    };
    let Ok(mut json) = concordia_scene::document_json::<Material>(text) else {
        return Err(error);
    };
    match migrate_double_sided(&mut json) {
        Ok(false) => Err(error),
        Ok(true) => {
            let info = <Material as concordia_reflect::Reflect>::type_info();
            concordia_reflect::validate_json(&json, info)
                .map_err(|e| parse(format!("Material: {e}")))?;
            serde_json::from_value(json).map_err(|e| parse(format!("Material: {e}")))
        }
        Err(e) => Err(e),
    }
}

/// Rewrites a `double_sided` flag as `cull`; whether there was one. Both at once are refused.
fn migrate_double_sided(json: &mut serde_json::Value) -> Result<bool, MaterialError> {
    let Some(fields) = json.as_object_mut() else {
        return Ok(false);
    };
    let Some(flag) = fields.remove("double_sided") else {
        return Ok(false);
    };
    if fields.contains_key("cull") {
        return Err(MaterialError::Parse(
            "both double_sided and cull are given; double_sided is the old spelling of cull: \
             Disabled, so keep only cull"
                .to_owned(),
        ));
    }
    let Some(both) = flag.as_bool() else {
        return Err(MaterialError::Parse(format!(
            "double_sided: expected true or false, got {flag}"
        )));
    };
    let cull = serde_json::to_value(FaceCull::from_double_sided(both))
        .map_err(|e| MaterialError::Parse(e.to_string()))?;
    fields.insert("cull".to_owned(), cull);
    Ok(true)
}

/// Writes a material as canonical `.material.ron` text (default UV settings, an absent shader
/// graph and default render state are left out).
pub fn write_material(material: &Material) -> Result<String, MaterialError> {
    material.validate()?;
    concordia_scene::write_document_with(material, omit_defaults)
        .map_err(|e| MaterialError::Parse(e.to_string()))
}

/// The UV fields of a node's JSON (a slab's slots or a mix's).
const UV_FIELDS: [&str; 6] = [
    "base_color_uv",
    "metallic_roughness_uv",
    "normal_uv",
    "occlusion_uv",
    "emissive_uv",
    "mix_uv",
];

/// Removes default UV settings, an absent shader graph and default render state from a material's
/// JSON, so files written before them don't change.
fn omit_defaults(json: &mut serde_json::Value) {
    if let Some(fields) = json.as_object_mut() {
        for absent in ["shader", "slang"] {
            if fields.get(absent).is_some_and(serde_json::Value::is_null) {
                fields.remove(absent);
            }
        }
        omit_slang_derived(fields);
        omit_state_defaults(fields);
    }
    let Some(nodes) = json.get_mut("nodes").and_then(|n| n.as_object_mut()) else {
        return;
    };
    for node in nodes
        .values_mut()
        .filter_map(serde_json::Value::as_object_mut)
    {
        for fields in node
            .values_mut()
            .filter_map(serde_json::Value::as_object_mut)
        {
            omit_node_defaults(fields);
        }
    }
}

/// Drops what a Slang material's import reads from its file (the module), and its empty overrides.
fn omit_slang_derived(fields: &mut serde_json::Map<String, serde_json::Value>) {
    let Some(slang) = fields.get_mut("slang").and_then(|s| s.as_object_mut()) else {
        return;
    };
    slang.remove("module");
    if slang
        .get("parameters")
        .and_then(serde_json::Value::as_object)
        .is_some_and(serde_json::Map::is_empty)
    {
        slang.remove("parameters");
    }
}

/// Drops the render state at its defaults (back faces culled, depth tested and written as the
/// alpha mode says), so text written before it is unchanged but for `double_sided`.
fn omit_state_defaults(fields: &mut serde_json::Map<String, serde_json::Value>) {
    let defaults = Material::default();
    let state = [
        ("cull", serde_json::to_value(defaults.cull)),
        ("depth_test", serde_json::to_value(defaults.depth_test)),
        ("depth_write", serde_json::to_value(defaults.depth_write)),
        ("fog", serde_json::to_value(defaults.fog)),
        (
            "receive_shadows",
            serde_json::to_value(defaults.receive_shadows),
        ),
        ("ambient", serde_json::to_value(defaults.ambient)),
        (
            "max_world_position_offset",
            serde_json::to_value(defaults.max_world_position_offset),
        ),
        ("domain", serde_json::to_value(defaults.domain)),
        ("parent", serde_json::to_value(defaults.parent)),
        (
            "blendable_location",
            serde_json::to_value(defaults.blendable_location),
        ),
    ];
    for (name, default) in state {
        if default.is_ok_and(|d| fields.get(name) == Some(&d)) {
            fields.remove(name);
        }
    }
}

/// Drops a node's default UV slots and absent triplanar, and each slot's default fields.
fn omit_node_defaults(fields: &mut serde_json::Map<String, serde_json::Value>) {
    let defaults = serde_json::to_value(TextureUv::default()).unwrap_or_default();
    for name in UV_FIELDS {
        let Some(slot) = fields.get_mut(name).and_then(|s| s.as_object_mut()) else {
            continue;
        };
        slot.retain(|key, value| defaults.get(key) != Some(value));
        if slot.is_empty() {
            fields.remove(name);
        }
    }
    for absent in ["triplanar", "light"] {
        if fields.get(absent) == Some(&serde_json::Value::Null) {
            fields.remove(absent);
        }
    }
}

#[cfg(test)]
mod blendable_location_tests {
    use super::*;

    /// M21 21.86: only a post-process material has a blendable location; the default writes none.
    #[test]
    fn a_blendable_location_is_for_post_process_materials() {
        let mut m = Material::from_slab(Slab::default());
        m.blendable_location = BlendableLocation::AfterTonemapping;
        assert!(matches!(m.validate(), Err(MaterialError::Domain(_))));
        m.domain = MaterialDomain::PostProcess;
        m.unlit = true;
        m.validate().unwrap();
        let text = write_material(&m).unwrap();
        assert!(text.contains("AfterTonemapping"), "{text}");
        assert_eq!(read_material(&text).unwrap(), m);
        m.blendable_location = BlendableLocation::BeforeTonemapping;
        assert!(!write_material(&m).unwrap().contains("blendable_location"));
    }
}
