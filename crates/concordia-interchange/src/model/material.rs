//! Textures and materials: glTF-style metallic-roughness inputs on the wire (D2), lowered to a
//! Substrate slab.

use std::collections::BTreeMap;

use concordia_assets::{ChannelMap, DepthWrite, FaceCull, ParamValue};
use concordia_material_graph::{ParamValue as SlangValue, ShaderGraph, StandIn};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// A texture the importer generated from a source resource's settings (since 1.46: Godot's
/// `NoiseTexture2D` and `NoiseTexture3D`, baked from their noise; Unreal's volume texture made
/// from a noise material). It is written as a linear PNG registered under its source, so a script
/// resolves it by the resource's path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBakedTexture {
    /// The source resource's id (a whole file: the asset registry's source).
    pub id: IxId,
    /// The file name stem.
    pub name: String,
    /// Width in texels.
    pub width: u32,
    /// Height in texels (a volume's packed height).
    pub height: u32,
    /// Grey levels, one byte a texel, rows from the top, as standard base64.
    pub levels: String,
    /// A volume packed as square slices with one-row gutters (`TextureArray::pack_volume`):
    /// how many slices. Volumes get no mips (they would bleed across slices).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slices: Option<u32>,
    /// Colour texels (since 1.50, Godot's `GradientTexture1D`/`2D`): `levels` holds RGBA, four
    /// bytes a texel, decoded for this usage. `None`: grey levels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgba: Option<IxTextureUsage>,
}

/// An image used as a texture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTexture {
    /// Source-stable id.
    pub id: IxId,
    /// The image asset.
    pub asset: IxId,
}

/// A material: PBR inputs, or only a fallback when the source shader has no PBR form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxMaterial {
    /// Source-stable id.
    pub id: IxId,
    /// Display name (also the file name).
    pub name: String,
    /// The PBR inputs (none: use `fallback`).
    #[serde(default)]
    pub model: Option<IxPbr>,
    /// What to use when the source can't be expressed (custom shaders).
    #[serde(default)]
    pub fallback: Option<IxFallback>,
    /// The source shader's name, e.g. "StandardMaterial3D" or "ShaderMaterial:toon.gdshader".
    #[serde(default)]
    pub source_shader: String,
    /// The source path of the shader or material it instances (since 1.47, M21 21.61; Unreal's
    /// `UMaterialInstance::Parent`, a Godot `ShaderMaterial`'s `shader`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// A material a model asset carries (its importer's `material/<name>` sub-asset), used
    /// instead of `model` and `fallback`, e.g. one the source's exporter baked (since 1.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_model: Option<super::document::IxMeshRef>,
    /// Slang code translated from the source's shader, run on `model`'s slab (its drives name it
    /// `base`) with its stand-in graph for the CPU (since 1.16, M21 21.14b).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slang: Option<IxSlang>,
    /// Per-instance parameters the material declares for its PBR inputs, e.g. a colour an
    /// animation keys per node (since 1.20; a fallback's are in `fallback`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instance_parameters: Vec<IxInstanceParameter>,
}

/// A material's Slang code, translated from its source shader (since 1.16).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSlang {
    /// The shader's source-stable id: materials sharing a shader share one `.slang` file.
    pub shader: IxId,
    /// The `.slang` file's name stem.
    pub name: String,
    /// The `.slang` file's text (its header declares the parameters and drives).
    pub code: String,
    /// The CPU stand-in graph (drives exactly what the header declares).
    pub graph: ShaderGraph,
    /// How the stand-in compares with the Slang.
    pub stand_in: StandIn,
    /// This material's values for the shader's parameters (textures are in `textures`).
    #[serde(default)]
    pub parameters: BTreeMap<String, SlangValue>,
    /// This material's textures for the shader's texture parameters.
    #[serde(default)]
    pub textures: BTreeMap<String, IxParamTexture>,
    /// This material's World Position Offset bound from its own values, in metres, when tighter
    /// than the bound the code declares (since 1.56; Unreal's Max World Position Offset
    /// Displacement per material instance).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_world_position_offset: Option<f32>,
    /// The shader draws a UI widget's box or a render target (a Godot `canvas_item` shader;
    /// Unreal's User Interface domain): the material lowers in the Ui domain (since 1.46).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ui: bool,
    /// With `ui`, the shader reads the screen behind it (a full-screen `canvas_item` overlay):
    /// the material lowers in the PostProcess domain, drawn over the scene before tone mapping
    /// (since 1.47, M21 21.61; Unreal's post-process material reading `PostProcessInput0`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub post_process: bool,
    /// With `post_process`, the pass runs after tone mapping on the display-encoded colour, under
    /// the UI (since 1.59, M21 21.86; Unreal's After Tonemapping blendable location; Godot's 2D
    /// canvas reads the tonemapped screen).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_tonemapping: bool,
}

/// A texture a Slang parameter names, and how its image decodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxParamTexture {
    /// The texture.
    pub texture: IxTextureRef,
    /// How the shader reads it.
    pub usage: IxTextureUsage,
}

/// How a shader reads a texture, which decides how its image decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxTextureUsage {
    /// Colour (sRGB).
    Color,
    /// Data (linear).
    Data,
    /// A normal map (linear, renormalized mips).
    Normal,
}

impl IxTextureUsage {
    /// The import model's usage, which decides the decode settings.
    pub fn decode(self) -> concordia_import_model::TextureUsage {
        use concordia_import_model::TextureUsage;
        match self {
            Self::Color => TextureUsage::Color,
            Self::Data => TextureUsage::Data,
            Self::Normal => TextureUsage::Normal,
        }
    }
}

/// Metallic-roughness PBR inputs (glTF 2.0 plus emissive strength, clearcoat and transmission).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPbr {
    /// Linear base color and opacity.
    pub base_color: [f32; 4],
    /// Base color texture (sRGB).
    #[serde(default)]
    pub base_color_texture: Option<IxTextureRef>,
    /// Metalness 0..1.
    pub metallic: f32,
    /// Dielectric specular 0..1 (F0 = 0.08 × specular; 0.5 is F0 0.04; since 1.51, M21 21.73).
    #[serde(default = "half", skip_serializing_if = "is_half")]
    pub specular: f32,
    /// Perceptual roughness 0..1.
    pub roughness: f32,
    /// Metallic (B) and roughness (G) texture.
    #[serde(default)]
    pub metallic_roughness_texture: Option<IxTextureRef>,
    /// Tangent-space normal map (OpenGL convention after its channel map).
    #[serde(default)]
    pub normal_texture: Option<IxTextureRef>,
    /// Normal map strength.
    #[serde(default = "one")]
    pub normal_scale: f32,
    /// Occlusion texture (R).
    #[serde(default)]
    pub occlusion_texture: Option<IxTextureRef>,
    /// Occlusion strength 0..1.
    #[serde(default = "one")]
    pub occlusion_strength: f32,
    /// Linear emissive color.
    #[serde(default)]
    pub emissive: [f32; 3],
    /// Emissive multiplier.
    #[serde(default = "one")]
    pub emissive_strength: f32,
    /// Emissive texture (sRGB).
    #[serde(default)]
    pub emissive_texture: Option<IxTextureRef>,
    /// Clear coat.
    #[serde(default)]
    pub clearcoat: Option<IxClearcoat>,
    /// A sheen over the surface (since 1.54, M21 21.78): glTF's `KHR_materials_sheen`, Godot's
    /// rim lighting, Substrate's fuzz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheen: Option<IxSheen>,
    /// Rim lighting (since 1.58, M21 21.85; Godot's rim): a term per light, strongest at the
    /// silhouette.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rim: Option<IxRim>,
    /// Transmission 0..1 (glass-like see-through).
    #[serde(default)]
    pub transmission: f32,
    /// Alpha handling.
    #[serde(default)]
    pub alpha_mode: IxAlphaMode,
    /// Render both faces.
    #[serde(default)]
    pub double_sided: bool,
    /// Which faces are culled, when the source says more than `double_sided` can (front faces);
    /// overrides it when given (since 1.10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cull: Option<FaceCull>,
    /// Test depth against what is drawn before (since 1.10).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub depth_test: bool,
    /// Whether depth is written (since 1.10).
    #[serde(default, skip_serializing_if = "is_auto")]
    pub depth_write: DepthWrite,
    /// Ignore lighting.
    #[serde(default)]
    pub unlit: bool,
    /// Seen through the fog (since 1.37, M21 21.48; Unreal's "Apply Fogging").
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub fog: bool,
    /// Shadows darken it (since 1.37, M21 21.48); casting stays the mesh's.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub receive_shadows: bool,
    /// Lit by the ambient light, the environment and GI (since 1.58, M21 21.85; Godot's
    /// `ambient_light_disabled` turns it off).
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub ambient: bool,
    /// How diffuse light follows N·L (since 1.58, M21 21.85).
    #[serde(default, skip_serializing_if = "is_standard")]
    pub diffuse: IxDiffuse,
    /// Project textures from three axes instead of reading UVs (since 1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triplanar: Option<IxTriplanar>,
}

/// Triplanar projection: textures tile in space along each axis, blended by the normal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTriplanar {
    /// Project in world space (else the object's).
    pub world_space: bool,
    /// Texture repeats per unit along each axis.
    pub scale: [f32; 3],
    /// Blend sharpness between the axes (higher is sharper).
    pub sharpness: f32,
}

fn one() -> f32 {
    1.0
}

fn half() -> f32 {
    0.5
}

fn is_half(value: &f32) -> bool {
    *value == 0.5
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

fn is_standard(value: &IxDiffuse) -> bool {
    *value == IxDiffuse::Standard
}

fn is_auto(value: &DepthWrite) -> bool {
    *value == DepthWrite::Auto
}

impl Default for IxPbr {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            base_color_texture: None,
            metallic: 1.0,
            specular: 0.5,
            roughness: 1.0,
            metallic_roughness_texture: None,
            normal_texture: None,
            normal_scale: 1.0,
            occlusion_texture: None,
            occlusion_strength: 1.0,
            emissive: [0.0; 3],
            emissive_strength: 1.0,
            emissive_texture: None,
            clearcoat: None,
            sheen: None,
            rim: None,
            transmission: 0.0,
            alpha_mode: IxAlphaMode::Opaque,
            double_sided: false,
            cull: None,
            depth_test: true,
            depth_write: DepthWrite::Auto,
            unlit: false,
            fog: true,
            receive_shadows: true,
            ambient: true,
            diffuse: IxDiffuse::Standard,
            triplanar: None,
        }
    }
}

/// A clear coat layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxClearcoat {
    /// Coverage 0..1.
    pub factor: f32,
    /// Coat roughness 0..1.
    pub roughness: f32,
}

/// A sheen lobe (since 1.54).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSheen {
    /// Linear sheen colour (its largest channel is the amount).
    pub color: [f32; 3],
    /// Sheen roughness 0..1.
    pub roughness: f32,
    /// A mask of the sheen's amount, read from its red channel (since 1.56; Godot's
    /// `rim_texture`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<IxTextureRef>,
}

/// Rim lighting (since 1.58, M21 21.85): per light, white tinted toward the albedo by `tint`,
/// × `strength` × (1 − N·V)^`power` / π on the lit side, not scaled by N·L (since 1.72, M21
/// 21.103; before, × N·L).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxRim {
    /// Brightness, 0..64 (since 1.72; 0..16 before).
    pub strength: f32,
    /// How much the rim takes the albedo, 0 (white) ..1.
    pub tint: f32,
    /// Falloff exponent (higher: thinner), 0..64 (since 1.76, M21 21.119: 0 is flat over the lit
    /// side; 0.01..64 before).
    pub power: f32,
    /// A mask of the rim's amount, read from its red channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<IxTextureRef>,
}

/// A surface's diffuse model (since 1.58, M21 21.85).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxDiffuse {
    /// Lambert sharing energy with the specular lobe (Substrate's slab).
    #[default]
    Standard,
    /// Plain Lambert, albedo / π × N·L, not reduced by the specular lobe or by roughness
    /// (Unreal's legacy Default Lit; Godot's `diffuse_lambert`).
    Lambert,
    /// Burley's diffuse as Godot's default `diffuse_burley` draws it (since 1.74, M21 21.110):
    /// brighter at grazing angles on rough surfaces, not sharing energy with the highlight.
    Burley,
}

/// Alpha handling.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum IxAlphaMode {
    /// Opaque.
    #[default]
    Opaque,
    /// Alpha-tested.
    Mask {
        /// Cutoff.
        cutoff: f32,
    },
    /// Alpha-blended.
    Blend,
    /// Added to what is behind, scaled by alpha (since 1.10).
    Additive,
    /// Premultiplied-alpha over (since 1.10).
    Premultiplied,
    /// Multiplies what is behind by the colour faded by alpha (since 1.18).
    Modulate,
}

/// A texture slot: which texture, which UV set, its UV transform and channel repacking.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTextureRef {
    /// The texture.
    pub texture: IxId,
    /// UV set 0 or 1.
    #[serde(default)]
    pub uv_set: u32,
    /// UV transform (`KHR_texture_transform` order: offset, rotation, scale).
    #[serde(default)]
    pub transform: IxUvTransform,
    /// Swizzle and invert, e.g. a DirectX normal map's green.
    #[serde(default)]
    pub channels: ChannelMap,
    /// How the slot filters the texture (since 1.56).
    #[serde(default, skip_serializing_if = "IxTextureFilter::is_default")]
    pub filter: IxTextureFilter,
}

/// How a texture is filtered between texels (since 1.56): Unreal's texture Filter, Godot's
/// `texture_filter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxTextureFilter {
    /// The engine's material filter (trilinear, anisotropic).
    #[default]
    Default,
    /// The nearest texel (pixel art).
    Nearest,
    /// Filtered between texels and mips.
    Linear,
}

impl IxTextureFilter {
    /// Whether this is [`IxTextureFilter::Default`].
    pub fn is_default(&self) -> bool {
        *self == Self::Default
    }
}

/// A UV transform.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUvTransform {
    /// UV offset.
    pub offset: [f32; 2],
    /// Rotation in radians.
    pub rotation: f32,
    /// UV scale.
    pub scale: [f32; 2],
}

impl IxUvTransform {
    /// No change.
    pub const IDENTITY: Self = Self {
        offset: [0.0; 2],
        rotation: 0.0,
        scale: [1.0; 2],
    };
}

impl Default for IxUvTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// The stand-in for a material that can't be expressed (a custom shader).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxFallback {
    /// Why it is a fallback.
    pub reason: String,
    /// The closest PBR inputs.
    pub nearest: IxPbr,
    /// The source shader's per-instance parameters (Godot's `instance uniform`; since 1.14).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instance_parameters: Vec<IxInstanceParameter>,
}

/// A parameter each drawn instance may set (Godot's `instance uniform`, Unreal's Per-Instance
/// Custom Data; since 1.14). Entities set it with an `IxComponent::MaterialParams`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxInstanceParameter {
    /// Its name in the source shader.
    pub name: String,
    /// Its default value (and type).
    pub default: ParamValue,
    /// The PBR input it stands for in the stand-in (none: the stand-in can't use it; reported).
    #[serde(default)]
    pub drives: Option<IxPbrInput>,
}

/// A PBR input a per-instance parameter can drive in a stand-in material (since 1.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxPbrInput {
    /// Linear base colour (a `Color` or `Vec3` parameter).
    BaseColor,
    /// Linear emission (a `Color` or `Vec3` parameter).
    Emissive,
    /// Metalness (a `Float` parameter).
    Metallic,
    /// Perceptual roughness (a `Float` parameter).
    Roughness,
}
