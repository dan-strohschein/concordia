//! Godot projects mapped onto interchange v1 (M5 5.4a): the node table and its mappers,
//! instanced scenes and models flattened by [`crate::instance::flatten`], and the `godot`
//! import format. 5.5 adds animation (`anim`): players' clips, trees as graphs, skeleton
//! modifiers as rigs.

pub mod anim;
pub mod animated_params;
pub mod array_mesh;
mod bake_fps;
mod connections;
mod format;
mod format_settings;
mod import_overrides;
mod import_params;
mod instance_uniform;
mod inventory;
mod license;
mod mappers;
mod material;
mod model_scene;
mod physics_layers;
pub mod project_mapper;
pub mod registry;
mod render_mode;
mod scene;
mod settings;
mod shader_material;
pub mod table;
pub mod value;
pub mod view;
mod world;

pub use animated_params::AnimatedParam;
pub use format::GodotFormat;
pub use format_settings::GodotSettings;
pub use project_mapper::{ProjectMapper, ProjectView};
pub use registry::{MapperRegistry, NodeMapper};
pub use table::{MapStatus, MapTarget, NodeEntry, NodeTable, TableError};
pub use view::{CollisionBits, MapContext, MappedNode, NodeView, Note, PhysicsDefaults, Resolved};
