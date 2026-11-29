//! Fracture authoring (M8 8.1, ADR-0180): a closed mesh cut into pieces by a seeded pattern of
//! convex cells, each clipped through Manifold (`manifold-sys`).

mod bake;
mod bounds;
mod cut;
mod error;
mod methods;
mod module;
mod pattern;
mod piece;
mod recipe;
mod store;
mod structure;
mod weld;

pub use bake::{piece_mesh, piece_mesh_ref};
pub use bounds::Bounds;
pub use cut::{Fracture, Piece, Slot, fracture};
pub use error::FractureError;
pub use manifold_sys::safe::Mesh;
pub use methods::{
    FractureGenerate, FractureGenerateParams, FractureGenerateResult, FractureInspect,
    FractureInspectParams, FractureInspectResult, PieceSummary, load, read_recipe, write_recipe,
};
pub use module::FractureModule;
pub use pattern::{Cell, MAX_CELLS, MAX_LINEAR_CELLS, Pattern};
pub use recipe::{Breakable, CacheEntry, CacheReplay, EXTENSION, FRACTURE_VERSION, recipe_hash};
pub use store::{Stored, cache_key, pieces};
pub use structure::{
    Cluster, ClusterLevel, Edge, EdgeOverride, Grouping, Level, PieceMass, Structure,
    StructureSpec, structure,
};
pub use weld::weld;
