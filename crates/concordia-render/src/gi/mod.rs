//! Dynamic diffuse GI from probes (M4 4.8, DDGI: Majercik et al. 2019 and 2021): the CPU model of
//! the math the GPU update and sampling use, so each piece is tested on its own.

mod api;
mod error;
mod gpu;
pub(crate) mod hardware;
mod moved;
pub mod octa;
#[cfg(test)]
mod origin_check;
mod probe;
mod probe_technique;
mod probe_volume;
mod scene;
pub(crate) mod scene_gpu;
mod settings;
mod state;
mod technique;
mod tier;
mod tiles;
#[cfg(test)]
mod update_tests;

pub use api::{RenderSetGi, RenderSetGiParams, RenderSetGiResult};
pub use error::GiError;
pub(crate) use gpu::Slot;
pub use gpu::{GiInputs, GiLight, GiPasses, GiProbes, GiSun, ProbeGrid};
pub use probe::{BASE_HYSTERESIS, ProbeRay, ProbeState, chebyshev, hysteresis, relocate};
pub use scene::{GiInstance, GiLook, GiScene, UpdateReport, material, proxy};
pub use settings::{Gi, GiSettings, GiTechnique, GiTier};
pub(crate) use state::GiState;
pub(crate) use technique::GiFrame;
pub use technique::{GiStats, PhotonStats};
pub(crate) use tier::{Resolved, resolve};
pub use tier::{default_tier, photon_supported, tier_on};

// Photon is built in steps; its GPU parts land before the passes that use them (9.2b on).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) mod photon;
#[cfg(test)]
pub(crate) use technique::Technique;
