//! Generated content without APIs (M3 phase 3.7): providers turn a request and a seed into a
//! file, `gen.run` writes and imports it with its provenance, and `gen.list` describes them.

pub mod blender;
pub mod canyon;
pub mod glb;
pub mod mesh;
mod methods;
mod module;
pub mod music;
mod procedural;
pub mod restore;
mod rng;
pub mod sfx;
pub mod texture;
mod wav;

// The provider interface lives in `concordia-gen-api` (M19 19.1a), so play-time crates link no
// generator; it is re-exported here at its old paths.
use concordia_gen_api::process;
pub use concordia_gen_api::{
    BlenderConfig, ContentProvider, GenConfig, GenContext, GenError, GenKind, Generated,
    PluginConfig, PluginProvider, ProviderRegistry, inputs_hash, skin,
};
pub use methods::{
    GenList, GenListResult, GenRestore, GenRestoreParams, GenRestoreResult, GenRun, GenRunParams,
    GenRunResult, ProviderInfo,
};
pub use module::GenModule;
pub use procedural::procedural;
