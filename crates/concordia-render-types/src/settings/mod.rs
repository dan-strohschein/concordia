//! `[render]`'s settings (`concordia.toml`), apart from the renderer that follows them, so a
//! program without one reads the same manifest (M22 22.4a).

mod backend;
mod fog;
mod gi;
mod shadows;
mod temporal;

pub use backend::{BackendChoice, UnknownChoice};
pub use fog::{FogSettings, MAX_FOG_GRID};
pub use gi::{GiSettings, GiTechnique, GiTier};
pub use shadows::{ShadowTechnique, SoftShadows, VsmSettings};
pub use temporal::{TemporalBackend, Upscale, UpscaleError};

/// Settings out of range.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid settings: {0}")]
pub struct SettingsError(pub String);
