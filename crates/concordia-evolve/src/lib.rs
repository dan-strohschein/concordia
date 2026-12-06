//! Evolve's plugin model: `evolve.toml` manifests, `[plugins]` sources, resolution,
//! `evolve.lock` and licences (M6 6.1, ADR-0011, ADR-0141), all pure; and the native plugin
//! host ([`NativeHost`], M6 6.3), which loads approved plugin libraries over the script hosts.

mod build;
mod capability;
mod hash;
mod license;
mod lock;
mod manifest;
mod native;
mod policy;
mod process;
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
pub use hash::{ContentHash, HashError, content_hash, library_hash};
pub use license::{ALLOWED_LICENSES, LicenseError, LicenseExpr, LicenseVerdict, check_license};
pub use lock::{
    Approval, ApprovalReason, LockEntry, LockError, Lockfile, Verdict, approve,
    approve_with_library, grant,
};
pub use manifest::{
    GenDecl, ManifestError, ModuleDecl, ModuleKind, PluginInfo, PluginManifest, ProcessDecl,
    Provides, Target,
};
pub use native::{
    EngineHost, HostError, LoadStage, NativeHost, NativePlugin, PluginCaller, PluginDir,
};
pub use policy::{ASSET_IMPORT_METHOD, Denial, Policy, glob_matches};
pub use process::process_providers;
pub use project::{
    AddReport, ApprovalState, CONCORDIA_TOML, CheckedPlugin, EVOLVE_LOCK, EVOLVE_TOML, PluginCheck,
    PluginProject, PluginRow, Problem, ProblemKind, ProjectError, Severity, check_project,
    git_checkout_dir, plugins_section, project_relative, read_manifest, with_plugin,
    without_plugin,
};
pub use resolve::{
    EVOLVE_API_VERSION, Environment, Requirement, Resolution, ResolveError, check_compat, resolve,
};
pub use source::{GitRev, PluginEntry, PluginSource, PluginsSection, SourceError};
pub use time::rfc3339_utc;
