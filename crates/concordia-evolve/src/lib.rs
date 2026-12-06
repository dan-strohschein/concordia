//! Evolve's pure plugin model: `evolve.toml` manifests, `[plugins]` sources, resolution,
//! `evolve.lock` and licences (M6 6.1, ADR-0011, ADR-0141). Nothing here loads code.

mod capability;
mod hash;
mod license;
mod lock;
mod manifest;
mod policy;
mod resolve;
mod source;
mod suggest;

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
pub use policy::{ASSET_IMPORT_METHOD, Denial, Policy, glob_matches};
pub use resolve::{
    EVOLVE_API_VERSION, Environment, Requirement, Resolution, ResolveError, check_compat, resolve,
};
pub use source::{GitRev, PluginEntry, PluginSource, PluginsSection, SourceError};
