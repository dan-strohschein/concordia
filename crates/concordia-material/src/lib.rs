//! Substrate-style material evaluation (ADR-0068): materials compiled into closure programs, the
//! per-pixel closure budget with its downgrade report, and the CPU reference BSDF the renderer's
//! shaders must match. The material model itself lives in `concordia-assets`.

mod bsdf;
mod budget;
mod decal;
pub mod dfg;
mod domain;
mod film;
mod light;
mod program;
pub mod rows;
pub mod sampling;
mod shadow;
mod texture;
pub mod uv;

pub use bsdf::{SSS_SCALE, eval_slab, slab_transmittance};
pub use budget::{BudgetError, ClosureBudget, ClosureMerge, ClosureReport, MergeKind, fit_budget};
pub use decal::{DecalChannels, DecalLayer};
pub use domain::{
    FogPoint, Sampler, fog_point, sky_radiance, sky_texels, texture_sampler, ui_color,
};
pub use film::{WAVELENGTHS_NM, thin_film_reflectance};
pub use light::{
    BURLEY_POWER, BURLEY_RETRO, LightInputs, LightSample, NoLightInputs, burley, custom_light,
    toon_bands, toon_highlight,
};
pub use program::{DrivenPoint, MaterialProgram, Op, ProgramLight, Shaded, TextureSlot};
pub use shadow::blended_transmittance;
pub use texture::SceneTexture;

/// The folder holding `material.slang`, the GPU mirror of this crate's BSDF (add it to a shader's
/// include directories and `import material;`).
pub fn shader_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders"))
}
