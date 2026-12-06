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
mod model;
mod prefab;
mod read;
mod spike_opaque;
mod syntax;
mod template;
mod world;
mod write;

pub use document::{document_json, read_document, write_document, write_document_with};
pub use error::SceneError;
pub use model::{EntityDoc, FORMAT_VERSION, PrefabDoc, SceneDoc, SceneMeta, TemplateDoc};
pub use prefab::{instantiate_prefab, remap};
pub use read::{read_components, read_prefab, read_scene};
#[doc(hidden)]
pub use spike_opaque::{SpikeMethod, spike_roundtrip};
pub use template::{read_template, write_template};
pub use world::{load_into_world, snapshot_world};
pub use write::{format, format_with, write_prefab, write_scene};

/// Spike S2 (M6 6.0b, throwaway): parses `text` to a syntax tree and drops it (parse-cost bench).
#[doc(hidden)]
pub fn spike_parse(text: &str) -> Result<(), SceneError> {
    syntax::parse(text).map(drop).map_err(read::syntax)
}
