//! Evolve's plugin model: `evolve.toml` manifests, `[plugins]` sources, resolution,
//! `evolve.lock` and licences (M6 6.1, ADR-0011, ADR-0141), all pure; the native plugin
//! host ([`NativeHost`], M6 6.3), which loads approved plugin libraries over the script hosts;
//! and the engine side ([`PluginsModule`], M6 6.5b), which loads plugins through [`PluginHost`]s.

mod build;
mod capability;
mod engine;
mod first_party;
mod hash;
mod license;
mod lock;
mod manifest;
mod native;
mod policy;
mod project;
mod resolve;
mod source;
mod suggest;
mod time;

pub use build::{BuildError, NativeBuild, build_native_plugin, plan_native_build};
pub use capability::{
    ApiCaps, AssetsCaps, Capabilities, Capability, CapabilityError, FsCaps, Scope, grant_line,
    parse_grant,
};
pub use concordia_evolve_api::{IdError, PluginId, RESERVED_BACKLOG_ROW};
pub use engine::{
    LoadedPlugin, MissingPlugin, PluginCalls, PluginCheckMethod, PluginCheckParams,
    PluginCheckResult, PluginDisable, PluginEnable, PluginHost, PluginList, PluginListParams,
    PluginListResult, PluginProblem, PluginReload, PluginReloadParams, PluginReloadResult,
    PluginSpec, PluginStatus, PluginToggleParams, PluginToggleResult, PluginsModule, ReloadCtx,
    TOOL_TOKEN_BUDGET, tool_tokens,
};
pub use first_party::{FIRST_PARTY_APPROVER, FirstParty};
pub use hash::{ContentHash, HashError, content_hash, library_hash, manifest_folder_hash};
pub use license::{ALLOWED_LICENSES, LicenseError, LicenseExpr, LicenseVerdict, check_license};
pub use lock::{
    Approval, ApprovalReason, LockEntry, LockError, Lockfile, Verdict, approve,
    approve_first_party, approve_with_library, grant,
};
pub use manifest::{
    ManifestError, ModuleDecl, ModuleKind, PluginInfo, PluginManifest, Provides, Target,
};
pub use native::{
    EngineHost, HostError, LinkedPlugin, LoadStage, NativeHost, NativePlugin, PluginCaller,
    PluginDir, register_plugin_methods,
};
pub use policy::{ASSET_IMPORT_METHOD, Denial, Policy, glob_matches};
pub use project::{
    AddReport, ApprovalState, CONCORDIA_TOML, CheckedPlugin, EVOLVE_LOCK, EVOLVE_TOML, PluginCheck,
    PluginProject, PluginRow, Problem, ProblemKind, ProjectError, Severity, check_project,
    check_project_with, git_checkout_dir, plugins_section, project_relative, read_manifest,
    with_plugin, without_plugin,
};
pub use resolve::{
    EVOLVE_API_VERSION, Environment, Requirement, Resolution, ResolveError, check_compat, resolve,
};
pub use source::{GitRev, PluginEntry, PluginSource, PluginsSection, SourceError};
pub use time::rfc3339_utc;
