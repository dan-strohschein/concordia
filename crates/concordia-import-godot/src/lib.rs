//! Concordia's Godot 4 format readers: tscn, tres, binary `.res`, `project.godot`, `.import` and `.uid`
//! files into a typed document model, and (`map`, M5 5.4) that model mapped onto interchange v1
//! as the `godot` import format.

pub mod binary;
pub mod document;
pub mod import_file;
pub mod instance;
pub mod map;
pub mod project;
pub mod res_path;
pub mod shader;
pub mod text;
pub mod uid;

mod typed;

pub use document::ResourceDocument;
pub use import_file::ImportFile;
pub use project::ProjectSettings;
pub use res_path::ResPath;
pub use text::{GodotVariant, ParseError, ParseErrorKind, Span};
pub use uid::{Uid, UidIndex};
