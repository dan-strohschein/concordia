//! Logic translation tools (M5 5.7, ADR-0123): the engine serves agents structure, never
//! translations. A GDScript front end (tree-sitter) gives a stable, versioned structure output
//! ([`gdscript`]); [`blueprint`] models an Unreal Blueprint dump (5.12); [`project`] builds the dependency graph and slice closure; [`maps`] holds the
//! Godot API and idiom tables (checked against reflect and the WIT world); [`scaffold`] writes
//! failing tests and module skeletons; [`unit`] keeps translation units and their statuses;
//! [`oracle`] reads the Godot runner's baseline; [`trace`] turns behaviour traces into replays and
//! assertions; [`TranslateModule`] serves it all as `translate.*` methods.

pub mod blueprint;
pub mod error;
pub mod gdscript;
pub mod maps;
pub mod methods;
pub mod module;
pub mod oracle;
pub mod project;
pub mod scaffold;
pub mod trace;
pub mod unit;

pub use error::TranslateError;
pub use module::TranslateModule;

/// The map examples, compiled as doc tests (generated from `maps/*.ron`; see
/// [`maps::examples_markdown`]).
#[doc = include_str!("../maps/examples.md")]
pub mod examples {}
