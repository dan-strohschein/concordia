//! Concordia's Godot 4 text-format readers: tscn, tres, `project.godot`, `.import` and `.uid`
//! files into a typed document model. Mapping onto the engine is built on this model elsewhere.

pub mod document;
pub mod import_file;
pub mod instance;
pub mod project;
pub mod res_path;
pub mod text;
pub mod uid;

mod typed;

pub use document::ResourceDocument;
pub use import_file::ImportFile;
pub use project::ProjectSettings;
pub use res_path::ResPath;
pub use text::{GodotVariant, ParseError, ParseErrorKind, Span};
pub use uid::{Uid, UidIndex};
