//! A world's environment (since 1.3): fog, the sky's light and (since 1.6) post-processing.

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
}

fn white() -> [f64; 3] {
    [1.0; 3]
}
