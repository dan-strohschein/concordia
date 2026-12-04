//! Godot projects mapped onto interchange v1 (M5 5.4a): the node table and its mappers,
//! instanced scenes and models flattened by [`crate::instance::flatten`], and the `godot`
//! import format. 5.5 adds animation (`anim`): players' clips, trees as graphs, skeleton
//! modifiers as rigs.

pub mod anim;
mod format;
mod mappers;
mod model_scene;
mod physics_layers;
pub mod registry;
pub mod resource;
mod scene;
pub mod table;
pub mod value;
pub mod view;

pub use format::GodotFormat;
pub use registry::{MapperRegistry, NodeMapper};
pub use resource::ResourceView;
pub use table::{MapStatus, MapTarget, NodeEntry, NodeTable, TableError};
pub use view::{CollisionBits, MapContext, MappedNode, NodeView, Note, PhysicsDefaults, Resolved};
