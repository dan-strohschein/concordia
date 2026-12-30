//! Concordia scenes and prefabs: the text source of truth.
//!
//! Canonical RON (ADR-0009): one `Entity(...)` block per entity sorted by id,
//! component keys and struct fields sorted, 4-space indent, trailing commas,
//! shortest round-trip floats. `format(format(x)) == format(x)`, and canonical
//! files survive load → save byte for byte.
//!
//! ```
//! use concordia_reflect::TypeRegistry;
//! use concordia_scene::{builtin, format};
//!
//! let mut registry = TypeRegistry::new();
//! builtin::register(&mut registry)?;
//! let text = r#"Scene(id: "0193a1c2-7e40-7000-8000-000000000001", format: 1, name: "S", entities: [])"#;
//! assert!(format(text, &registry)?.contains("    entities: [],\n"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod builtin;
mod convert;
mod document;
mod error;
mod instance;
mod model;
mod opaque;
mod origin;
mod over;
mod prefab;
mod read;
mod syntax;
mod template;
mod types;
mod world;
mod write;

pub use document::{document_json, read_document, write_document, write_document_with};
pub use error::SceneError;
pub use instance::{InsertJson, fill_prefab};
pub use model::{
    EntityDoc, FORMAT_VERSION, OpaqueBody, OpaqueComponent, OpaqueValue, PrefabDoc, SceneDoc,
    SceneMeta, TemplateDoc,
};
pub use origin::{PrefabPart, SpawnOrigin, SpawnOrigins};
pub use over::write_document_over;
pub use prefab::{
    PrefabLibrary, PrefabSource, instantiate_prefab, instantiate_prefab_mapped, remap,
};
pub use read::{
    ReadOptions, read_components, read_prefab, read_prefab_with, read_scene, read_scene_with,
};
pub use template::{read_template, write_template};
pub use types::{ComponentCatalog, ComponentTypes};
pub use world::{
    load_entities, load_into_world, opaque_components, rehydrate_opaque, snapshot_world,
};
pub use write::{format, format_with, format_with_options, write_prefab, write_scene};
