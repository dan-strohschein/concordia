//! The content-provider interface (split from `concordia-gen` in M19 19.1a): what plugins and the
//! plugin hosts implement and hold, without the generators, so play-time crates link no generator.

mod config;
mod error;
mod plugin;
pub mod process;
mod provider;
mod registry;
pub mod skin;

pub use config::{BlenderConfig, GenConfig, PluginConfig};
pub use error::GenError;
pub use plugin::PluginProvider;
pub use provider::{ContentProvider, GenContext, GenKind, Generated, inputs_hash};
pub use registry::ProviderRegistry;
