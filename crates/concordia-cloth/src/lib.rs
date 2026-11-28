//! Garments (M8 8.7–8.10): the garment asset, the cloth solver and its collision.

mod embed;
mod error;
mod maps;
mod recipe;
mod sim_mesh;
mod tethers;

pub use embed::{Embedded, Embedding, embed};
pub use error::ClothError;
pub use maps::{Map, Maps, project_max_distance};
pub use recipe::{EXTENSION, Garment, SimSpec};
pub use sim_mesh::sim_mesh;
pub use tethers::{Tether, TetherMode, tethers};
