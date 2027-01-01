//! Mesh signed distance fields (M9 9.1, ADR-0201): sparse narrow-band bricks built offline from a
//! mesh, deterministic and cached in the derived-data cache, with CPU queries and sphere tracing;
//! and the analytic distances `concordia-gen` meshes. Independent of the renderer, so the path
//! tracer, VFX and physics can use it too.

pub mod analytic;
mod cache;
mod error;
mod field;
mod mesh;
mod settings;
mod sides;
mod winding;

pub use error::SdfError;
pub use field::{BRICK, BRICK_SAMPLES, EMPTY_INSIDE, EMPTY_OUTSIDE, MeshSdf, SdfLevel};
pub use mesh::triangles;
pub use settings::{MAX_MIPS, MAX_RESOLUTION, SdfSettings};
