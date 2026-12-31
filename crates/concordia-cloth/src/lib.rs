//! Garments (M8 8.7–8.10): the garment asset, the cloth solver and its collision, and garments
//! worn in play.

mod backend;
mod brush;
mod collide;
mod colour;
mod components;
mod debug;
mod embed;
mod error;
#[cfg(feature = "gpu")]
pub mod gpu;
mod maps;
mod methods;
mod module;
mod paint;
mod play;
mod proxies;
mod recipe;
mod self_collision;
mod sim_mesh;
mod solver;
mod store;
mod surroundings;
mod tethers;
mod view;
pub mod world;

pub use backend::{Backend, Simulation};
pub use brush::{
    Brush, BrushFalloff, BrushMode, SurfaceHit, dab, hit, mirror_x, neighbours, stroke,
};
pub use collide::{Plane, Primitive};
pub use colour::{Batch, ConstraintKind, colour};
pub use components::{ClothStatus, ClothWind, WornGarment};
pub use concordia_assets::{Embedded, Embedding};
pub use embed::embed;
pub use error::ClothError;
#[cfg(feature = "gpu")]
pub use gpu::{GpuCloth, GpuSolver, shader_requests};
pub use maps::{Map, Maps, VertexMaps, project_max_distance};
pub use methods::{
    ClothCreate, ClothCreateParams, ClothInspect, ClothInspectParams, ClothProxies,
    ClothProxiesParams, ClothProxiesResult, ClothSetMap, ClothSetMapParams, ClothSummary,
};
pub use module::{BackendChoice, ClothModule, ClothSettings};
pub use paint::{
    ClothBrush, ClothBrushParams, ClothBrushResult, ClothPaint, ClothPaintParams, ClothPainted,
    ClothVertices, ClothVerticesParams, ClothVerticesResult, MapLegend,
};
pub use proxies::{BodyProxies, BodyProxy, PROXIES_EXTENSION, ProxyShape};
pub use recipe::{EXTENSION, Garment, SimSpec};
pub use sim_mesh::sim_mesh;
pub use solver::{Cloth, ClothState, SolverSettings};
pub use store::{CLOTH_VERSION, Derived, Stored, derived, derived_key};
pub use surroundings::{ColliderSource, ForceSource, Push, Surroundings, Wind, pushes};
pub use tethers::{Tether, TetherMode, tethers};
pub use world::WorldColliders;
