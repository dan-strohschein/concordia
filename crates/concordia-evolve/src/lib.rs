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
mod resolve;
mod source;
mod suggest;

pub use build::{BuildError, NativeBuild, build_native_plugin, plan_native_build};
pub use capability::{
    ApiCaps, AssetsCaps, Capabilities, Capability, CapabilityError, FsCaps, Scope,
};
pub use concordia_evolve_api::{IdError, PluginId, RESERVED_BACKLOG_ROW};
pub use hash::{ContentHash, HashError, content_hash};
pub use license::{ALLOWED_LICENSES, LicenseError, LicenseExpr, LicenseVerdict, check_license};
pub use lock::{Approval, ApprovalReason, LockEntry, LockError, Lockfile, Verdict, approve, grant};
pub use manifest::{
    ManifestError, ModuleDecl, ModuleKind, PluginInfo, PluginManifest, Provides, Target,
};
pub use native::{EngineHost, HostError, NativeHost, NativePlugin, PluginCaller, PluginDir};
pub use resolve::{
    EVOLVE_API_VERSION, Environment, Requirement, Resolution, ResolveError, check_compat, resolve,
};
pub use source::{GitRev, PluginEntry, PluginSource, PluginsSection, SourceError};
