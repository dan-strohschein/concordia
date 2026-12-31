//! GI's settings (`[render] gi`, `[render.gi]`; M4 4.8), as the renderer uses them.

use serde::{Deserialize, Serialize};

pub use concordia_render_types::settings::{GiSettings, GiTechnique, GiTier};

/// GI's technique and settings.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Gi {
    /// The technique.
    pub technique: GiTechnique,
    /// The probe volume.
    pub settings: GiSettings,
    /// Photon's tier (`[render] gi_tier`; `None`: the device's default; M9 9.9b).
    #[serde(default)]
    pub tier: Option<GiTier>,
}
