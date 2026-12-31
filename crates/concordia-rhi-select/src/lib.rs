//! Chooses and opens a GPU backend: `auto`, `metal` or `vulkan` (ADR-0088).
//!
//! `CONCORDIA_BACKEND` beats the project's `[render] backend`, which beats `auto` (Metal on
//! macOS, Vulkan elsewhere).

pub use concordia_render_types::settings::{BackendChoice, UnknownChoice};
use concordia_rhi::{Backend, CapsMask, Device, RhiCaps, RhiError};

/// Environment variable that overrides the project's backend.
pub const BACKEND_ENV: &str = "CONCORDIA_BACKEND";

/// The backend on this platform.
pub fn resolve(choice: BackendChoice) -> Backend {
    resolve_for(choice, cfg!(target_os = "macos"))
}

/// The backend on macOS (`macos`) or elsewhere.
pub fn resolve_for(choice: BackendChoice, macos: bool) -> Backend {
    match choice {
        BackendChoice::Metal => Backend::Metal,
        BackendChoice::Vulkan => Backend::Vulkan,
        BackendChoice::Auto if macos => Backend::Metal,
        BackendChoice::Auto => Backend::Vulkan,
    }
}

/// Why no backend could be chosen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SelectError {
    /// `CONCORDIA_BACKEND` names no backend.
    #[error("{BACKEND_ENV}: {0}")]
    Env(UnknownChoice),
}

/// The backend for `env` (the value of `CONCORDIA_BACKEND`; empty is unset) over `project`.
pub fn choose(env: Option<&str>, project: BackendChoice) -> Result<Backend, SelectError> {
    let choice = match env.filter(|v| !v.is_empty()) {
        Some(value) => value.parse().map_err(SelectError::Env)?,
        None => project,
    };
    Ok(resolve(choice))
}

/// [`choose`] with this process's `CONCORDIA_BACKEND`.
pub fn choose_from_env(project: BackendChoice) -> Result<Backend, SelectError> {
    choose(std::env::var(BACKEND_ENV).ok().as_deref(), project)
}

/// The variable naming features to hide on the devices [`new_headless`] opens (M9 9.0b6), e.g.
/// `ray_tracing` to run the software paths on hardware that has the fast ones.
pub const CAPS_MASK_ENV: &str = "CONCORDIA_CAPS_MASK";

/// The mask for `env` (the value of [`CAPS_MASK_ENV`]; empty or unset hides nothing).
pub fn mask_from(env: Option<&str>) -> Result<CapsMask, RhiError> {
    CapsMask::parse(env.unwrap_or_default())
}

/// A headless device on `backend`, with [`CAPS_MASK_ENV`]'s features hidden.
pub fn new_headless(backend: Backend) -> Result<Box<dyn Device>, RhiError> {
    let mask = mask_from(std::env::var(CAPS_MASK_ENV).ok().as_deref())?;
    new_headless_masked(backend, &mask)
}

/// [`new_headless`] with `mask`'s features hidden (Vulkan validates as
/// `CONCORDIA_VULKAN_VALIDATION` says).
pub fn new_headless_masked(backend: Backend, mask: &CapsMask) -> Result<Box<dyn Device>, RhiError> {
    match backend {
        Backend::Metal => concordia_rhi_metal::new_headless_masked(mask),
        Backend::Vulkan => concordia_rhi_vulkan::new_headless_masked(mask),
    }
}

/// The capabilities of the device [`new_headless`] would open.
pub fn probe(backend: Backend) -> Result<RhiCaps, RhiError> {
    match backend {
        Backend::Metal => concordia_rhi_metal::probe(),
        Backend::Vulkan => concordia_rhi_vulkan::probe(),
    }
}

/// The backend's raw probe record (test fixtures), as JSON.
pub fn probe_record(backend: Backend) -> Result<serde_json::Value, RhiError> {
    let json = |r: Result<serde_json::Value, serde_json::Error>| {
        r.map_err(|e| RhiError::invalid("probe record", e.to_string()))
    };
    match backend {
        Backend::Metal => json(serde_json::to_value(concordia_rhi_metal::probe_record()?)),
        Backend::Vulkan => json(serde_json::to_value(concordia_rhi_vulkan::probe_record()?)),
    }
}
