//! A world's environment (since 1.3): fog, the sky's light, (since 1.6) post-processing and (since
//! 1.34) ambient light and height fog.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;
use crate::model::post::IxPost;

/// Fog, sky light and post-processing for the whole world (the first fog and sky in a scene
/// are used; the highest-priority post).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxEnvironment {
    /// Height fog.
    #[serde(default)]
    pub fog: Option<IxFog>,
    /// Sky light and background.
    #[serde(default)]
    pub sky: Option<IxSky>,
    /// Post-processing for the scene's cameras (since 1.6).
    #[serde(default)]
    pub post: Option<IxPost>,
    /// Among a scene's environments with `post`, the highest priority applies (since 1.6).
    #[serde(default)]
    pub post_priority: f64,
    /// Ambient light apart from the sky (since 1.34).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient: Option<IxAmbient>,
    /// Exponential or depth height fog (since 1.34); `fog` is the volumetric medium.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_fog: Option<IxHeightFog>,
}

/// Where ambient light comes from (since 1.34).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxAmbientSource {
    /// The sky, mixed with `color` by `sky_contribution`.
    Sky,
    /// `color` alone.
    Color,
    /// No ambient diffuse light.
    Disabled,
}

/// Ambient light (since 1.34; Godot's `ambient_light_*`, Unreal's Sky Light).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAmbient {
    /// Where it comes from.
    pub source: IxAmbientSource,
    /// A uniform ambient colour (linear RGB).
    #[serde(default)]
    pub color: [f64; 3],
    /// Brightness, unitless (the source pipeline's scale, like the sky's `energy`).
    pub energy: f64,
    /// How much of the diffuse light is the sky's rather than `color`, 0..=1.
    #[serde(default = "one")]
    pub sky_contribution: f64,
    /// Linear tint of the sky's light.
    #[serde(default = "white")]
    pub tint: [f64; 3],
    /// A solid colour below the horizon (linear RGB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower_hemisphere: Option<[f64; 3]>,
}

/// Height fog (since 1.34; lengths in document units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxHeightFog {
    /// Extinction per unit length at `base_height`.
    pub density: f64,
    /// Density falls by e every 1 / this much height (0: uniform).
    #[serde(default)]
    pub height_falloff: f64,
    /// The height where density is `density`.
    #[serde(default)]
    pub base_height: f64,
    /// Inscattered colour (linear RGB).
    pub color: [f64; 3],
    /// Its brightness, unitless (the source pipeline's scale).
    pub energy: f64,
    /// Extra light toward the sun, as a fraction of the sun's (0: none).
    #[serde(default)]
    pub sun_scatter: f64,
    /// No fog nearer than this.
    #[serde(default)]
    pub start_distance: f64,
    /// The most the fog hides, 0..=1.
    #[serde(default = "one")]
    pub max_opacity: f64,
    /// How much of the fog the sky takes, 0..=1.
    #[serde(default = "one")]
    pub sky_affect: f64,
    /// Depth falloff instead of exponential: (begin, end, curve).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<[f64; 3]>,
    /// Whether the environment's volumetric `fog` is drawn.
    #[serde(default)]
    pub volumetric: bool,
    /// A ground layer below this height (since 1.69; Godot's `fog_height`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ground_height: f64,
    /// Its density per unit below `ground_height`: a point there is hidden by
    /// 1 − e^((y − ground_height) · this) whatever its distance; negative thickens above; 0: none
    /// (since 1.69; Godot's `fog_height_density`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ground_density: f64,
    /// How much of the inscattered colour is the sky's own along the view, 0..=1 (since 1.69;
    /// Godot's `fog_aerial_perspective`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub sky_color_blend: f64,
    /// The volumetric fog's reach from the camera (since 1.69; none: the project's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volumetric_distance: Option<f64>,
    /// How much of the volumetric fog the sky takes, 0..=1 (since 1.69).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub volumetric_sky_affect: f64,
}

fn one() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Participating-media fog (lengths in document units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxFog {
    /// Extinction per unit length at `base_height`.
    pub density: f64,
    /// Fraction of extinction that scatters (linear RGB).
    pub albedo: [f64; 3],
    /// Henyey–Greenstein asymmetry (−0.95..0.95).
    #[serde(default)]
    pub anisotropy: f64,
    /// Density falls by e every 1 / this much height (0: uniform).
    #[serde(default)]
    pub height_falloff: f64,
    /// The height where density is `density`.
    #[serde(default)]
    pub base_height: f64,
    /// Multiplier on the ambient light it scatters (since 1.75; none: 1, Unreal's Static
    /// Lighting Scattering Intensity; Godot's `volumetric_fog_ambient_inject`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient_scale: Option<f64>,
}

/// Light from the sky.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSky {
    /// An equirectangular image asset (none: a uniform sky of `color`).
    #[serde(default)]
    pub panorama: Option<IxId>,
    /// Linear RGB tint (the uniform sky's colour).
    #[serde(default = "white")]
    pub color: [f64; 3],
    /// Brightness, unitless (the source pipeline's scale, like `Unitless` lights).
    pub energy: f64,
    /// Drawn behind everything.
    #[serde(default)]
    pub background: bool,
    /// A material (lowered in the Sky domain) giving the sky's radiance per direction (since
    /// 1.26); with no panorama it lights the scene too.
    #[serde(default)]
    pub material: Option<IxId>,
    /// A solid background colour drawn instead of the sky (linear RGB, scaled by `energy`;
    /// since 1.34).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_color: Option<[f64; 3]>,
}

fn white() -> [f64; 3] {
    [1.0; 3]
}
