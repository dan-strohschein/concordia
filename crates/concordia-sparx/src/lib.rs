//! Sparx particle effects without the GPU: the `.vfx.ron` effect format and its validation.
//!
//! ```
//! let text = r#"Effect(version: 1, emitters: {})"#;
//! let effect = concordia_sparx::read_effect(text).expect("valid");
//! assert!(concordia_sparx::write_effect(&effect)?.starts_with("Effect("));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod check;
pub mod codegen;
pub mod contract;
pub mod effect_import;
pub mod engine;
pub mod format;
pub mod interface;
pub mod layout;
pub mod module;
pub mod module_import;
pub mod reference;
pub mod sim;
pub mod validate;

pub use effect_import::{EffectImporter, ScriptEffectBuilder};
pub use format::{Effect, Emitter, write_effect};
pub use validate::{
    DiagnosticKind, InterfaceEnv, ModuleResolver, NoAssetModules, SourceLocation, VfxDiagnostic,
    locate, read_effect, read_effect_with, validate, validate_for, validate_with,
};
