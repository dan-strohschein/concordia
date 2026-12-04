//! A world's environment (since 1.3): fog and the sky's light.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// Fog and sky light for the whole world (the first in a scene is used).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxEnvironment {
    /// Height fog.
    #[serde(default)]
    pub fog: Option<IxFog>,
    /// Sky light and background.
    #[serde(default)]
    pub sky: Option<IxSky>,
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
}

fn white() -> [f64; 3] {
    [1.0; 3]
}
