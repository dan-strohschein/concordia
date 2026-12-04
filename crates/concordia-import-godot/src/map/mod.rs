//! Godot projects mapped onto interchange v1 (M5 5.4a): the node table and its mappers,
//! instanced scenes and models flattened by [`crate::instance::flatten`], and the `godot`
//! import format.

mod format;
mod import_params;
mod inventory;
mod mappers;
mod material;
mod model_scene;
mod settings;
mod physics_layers;
pub mod registry;
mod scene;
pub mod table;
pub mod value;
pub mod view;

pub use format::GodotFormat;
pub use registry::{MapperRegistry, NodeMapper};
pub use table::{MapStatus, MapTarget, NodeEntry, NodeTable, TableError};
pub use view::{CollisionBits, MapContext, MappedNode, NodeView, Note, PhysicsDefaults, Resolved};
