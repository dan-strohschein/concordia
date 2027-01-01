//! Photon (M9, ADR-0200): the GI technique's GPU side. 9.1b: mesh distance fields on the GPU.

pub(crate) mod capture;
#[cfg(test)]
mod capture_tests;
#[cfg(test)]
mod card_far_tests;
pub(crate) mod card_light;
#[cfg(test)]
mod card_light_tests;
#[cfg(test)]
mod card_lookup_tests;
#[cfg(test)]
mod card_radiosity_tests;
#[cfg(test)]
mod card_schedule_tests;
pub(crate) mod card_tables;
pub(crate) mod clipmap_gpu;
#[cfg(test)]
mod clipmap_tests;
#[cfg(test)]
mod coat_reflection_tests;
#[cfg(test)]
mod denoise_tests;
#[cfg(test)]
mod far_field_tests;
#[cfg(test)]
mod fracture_tests;
pub(crate) mod gather;
pub(crate) mod kept_tree;
pub(crate) mod loose;
#[cfg(test)]
mod loose_tests;
#[cfg(test)]
mod medium_reflection_tests;
pub(crate) mod radiance_cache;
#[cfg(test)]
mod radiance_cache_tests;
#[cfg(test)]
mod reflection_tests;
pub(crate) mod scene;
#[cfg(test)]
mod screen_tests;
pub(crate) mod sdf_atlas;
pub(crate) mod surface_cache;
pub(crate) mod technique;
#[cfg(test)]
mod technique_tests;
#[cfg(test)]
mod test_support;
pub(crate) mod tracer;
#[cfg(test)]
mod tracer_tests;
#[cfg(test)]
mod translucent_tests;
pub(crate) mod view;
#[cfg(test)]
mod views_tests;
