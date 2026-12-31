//! `[render] temporal` and `upscale`.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Which temporal resolve runs (`[render] temporal`).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum TemporalBackend {
    /// None: the frame renders at the output size with the camera's MSAA.
    #[default]
    off,
    /// The engine's own TAA/TAAU (every backend).
    own,
    /// Apple's MetalFX temporal scaler (falls back to `own` where it is unavailable).
    metalfx,
}

/// Output size over internal size (`[render] upscale`: 1.0, 1.5 or 2.0).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub enum Upscale {
    /// Native: TAA only.
    #[default]
    X1,
    /// 1.5× (the M4 gate's 1706 × 960 → 2560 × 1440).
    X1_5,
    /// 2×.
    X2,
}

/// An `upscale` that isn't 1.0, 1.5 or 2.0.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("upscale must be 1.0, 1.5 or 2.0, not {0}")]
pub struct UpscaleError(pub f64);

impl Upscale {
    /// Output size over internal size.
    pub fn ratio(self) -> f32 {
        match self {
            Self::X1 => 1.0,
            Self::X1_5 => 1.5,
            Self::X2 => 2.0,
        }
    }

    /// Jitter phases: `ceil(8 · ratio²)` (8, 18, 32).
    pub fn phases(self) -> u32 {
        match self {
            Self::X1 => 8,
            Self::X1_5 => 18,
            Self::X2 => 32,
        }
    }

    /// `n · 1 / ratio`, rounded down (exact: the ratios are 1, 3/2 and 2).
    pub fn shrink(self, n: u32) -> u32 {
        match self {
            Self::X1 => n,
            Self::X1_5 => (u64::from(n) * 2 / 3) as u32,
            Self::X2 => n / 2,
        }
    }
}

impl TryFrom<f64> for Upscale {
    type Error = UpscaleError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        [Self::X1, Self::X1_5, Self::X2]
            .into_iter()
            .find(|u| f64::from(u.ratio()) == value)
            .ok_or(UpscaleError(value))
    }
}

impl From<Upscale> for f64 {
    fn from(upscale: Upscale) -> Self {
        upscale.ratio() as f64
    }
}
