//! The scripts engine module (M2 phase 2.6d, ADR-0061/0062): a project's gameplay modules,
//! configured by `[scripts]` in `concordia.toml`.
//!
//! - At engine start, each module is loaded (WASM components and native libraries from disk,
//!   or modules linked into the engine) and its types and traits registered, so scenes and the
//!   API can use script components by name. A module that fails to load is logged and skipped.
//! - When play starts, every module's processors join the play schedule.
//! - `script.reload` reloads what is on disk (it never builds): changed component types are
//!   migrated in the edit world as one undoable transaction by `script:<module>`, and in the
//!   play world, all or nothing.

mod build;
mod build_api;
mod config;
mod fingerprint;
mod graph_api;
mod level_api;
mod module;
mod packaged;
mod reload;
mod signal_api;
mod state;
mod wall_clock;

pub use build::{
    BuildDiagnostic, BuildOutcome, CargoLine, cargo_args, cargo_program, error_tail, module_name,
    pick_artifact, read_line,
};
pub use build_api::{
    ScriptBuild, ScriptBuildParams, ScriptBuildResult, ScriptModuleInfo, ScriptModules,
    ScriptModulesParams, ScriptModulesResult,
};
pub use config::{ScriptEntry, ScriptKind, ScriptsConfig};
pub use fingerprint::native_fingerprint;
pub use graph_api::{
    CompiledProcessor, GraphApply, GraphApplyParams, GraphApplyResult, GraphCheck,
    GraphCheckParams, GraphCheckResult, GraphCompile, GraphCompileParams, GraphCompileResult,
    GraphListNodes, GraphListNodesParams, GraphListNodesResult, GraphRead, GraphReadParams,
    GraphReadResult, GraphTrace, GraphTraceParams, GraphTraceResult,
};
pub use level_api::{LevelOpen, LevelOpenParams, LevelOpenResult};
pub use module::ScriptsModule;
pub use packaged::{LinkedNative, PackagedScripts};
pub use reload::{
    MigratedType, ReloadedModule, ScriptReload, ScriptReloadParams, ScriptReloadResult,
};
pub use signal_api::{ScriptSignal, ScriptSignalParams, ScriptSignalResult};
pub use wall_clock::{WALL_CLOCK_SYSTEM, probe_machine, seed as seed_wall_clock, seed_machine};
