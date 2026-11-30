//! Sparx particle effects without the GPU: the `.vfx.ron` effect format and its validation.
//!
//! ```
//! let text = r#"Effect(version: 1, emitters: {})"#;
//! let effect = concordia_sparx::read_effect(text).expect("valid");
//! assert!(concordia_sparx::write_effect(&effect)?.starts_with("Effect("));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod contract;
pub mod format;
pub mod layout;
pub mod module;
pub mod validate;

pub use format::{Effect, Emitter, write_effect};
pub use validate::{DiagnosticKind, VfxDiagnostic, read_effect, validate};
