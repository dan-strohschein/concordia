//! Garments (M8 8.7–8.10): the garment asset, the cloth solver and its collision.

mod backend;
mod collide;
mod colour;
mod embed;
mod error;
pub mod gpu;
mod maps;
mod methods;
mod module;
mod proxies;
mod recipe;
mod self_collision;
mod sim_mesh;
mod solver;
mod store;
mod surroundings;
mod tethers;
pub mod world;

pub use backend::{Backend, Simulation};
pub use collide::{Plane, Primitive};
pub use colour::{Batch, ConstraintKind, colour};
pub use embed::{Embedded, Embedding, embed};
pub use error::ClothError;
pub use gpu::{GpuCloth, GpuSolver};
pub use maps::{Map, Maps, project_max_distance};
pub use methods::{
    ClothCreate, ClothCreateParams, ClothInspect, ClothInspectParams, ClothSetMap,
    ClothSetMapParams, ClothSummary,
};
pub use module::ClothModule;
pub use proxies::{BodyProxies, BodyProxy, PROXIES_EXTENSION, ProxyShape};
pub use recipe::{EXTENSION, Garment, SimSpec};
pub use sim_mesh::sim_mesh;
pub use solver::{Cloth, ClothState, SolverSettings};
pub use store::{CLOTH_VERSION, Derived, Stored, derived, derived_key};
pub use surroundings::{ColliderSource, ForceSource, Push, Surroundings, Wind, pushes};
pub use tethers::{Tether, TetherMode, tethers};
pub use world::WorldColliders;
