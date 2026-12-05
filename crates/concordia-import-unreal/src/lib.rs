//! Concordia's Unreal Engine importer (M5 5.11): reads the `.ixbundle` the exporter plugin
//! (`tools/unreal-exporter`, ADR-0124) writes, validates it against the bundle's JSON Schema, and
//! maps its levels, components, materials and landscapes onto interchange v1 as the `unreal`
//! import format. Interchange normalizes Unreal space (cm, Z up, left-handed) and lowers it.

pub mod blueprint;
pub mod bundle;
pub mod error;
pub mod format;
pub mod sidecar;

mod component;
mod engine_ref;
mod glb;
mod landscape;
mod level;
mod license;
mod material;
mod post;
mod report;

pub use blueprint::Blueprint;
pub use bundle::Bundle;
pub use error::UnrealError;
pub use format::UnrealFormat;
