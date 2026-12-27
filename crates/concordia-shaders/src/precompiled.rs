//! Shaders compiled ahead of time (M19 19.2, ADR-0400 D3): a store keyed by [`RequestKey`], the
//! compiler that answers from it, and the recording decorator the discovery pass runs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::ShaderCompiler;
use crate::error::ShaderError;
use crate::key::{RequestKey, ShaderRoots};
use crate::request::{CompileRequest, ShaderCode, ShaderModule, Target};

/// Precompiled modules by logical key (a cooked pack implements it).
pub trait ShaderStore: Send + Sync {
    /// The module bytes ([`module_bytes`]) stored under `key`, if any.
    fn get(&self, key: &RequestKey) -> Option<Vec<u8>>;
}

/// A module as a store holds it (JSON, as the DDC cache does).
pub fn module_bytes(module: &ShaderModule) -> Result<Vec<u8>, ShaderError> {
    serde_json::to_vec(module).map_err(|e| ShaderError::Io(e.to_string()))
}

/// A store in memory (tests, and the cook before it writes a pack).
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    entries: BTreeMap<RequestKey, Vec<u8>>,
}

impl MemoryStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stores `module` under `key`.
    pub fn insert(&mut self, key: RequestKey, module: &ShaderModule) -> Result<(), ShaderError> {
        self.entries.insert(key, module_bytes(module)?);
        Ok(())
    }

    /// Every stored key.
    pub fn keys(&self) -> impl Iterator<Item = &RequestKey> {
        self.entries.keys()
    }
}

impl ShaderStore for MemoryStore {
    fn get(&self, key: &RequestKey) -> Option<Vec<u8>> {
        self.entries.get(key).cloned()
    }
}

/// A [`ShaderCompiler`] that never compiles: it answers from a store, and a request the store
/// lacks is [`ShaderError::MissingVariant`] naming it (D3).
pub struct PrecompiledCompiler {
    roots: ShaderRoots,
    store: Arc<dyn ShaderStore>,
    version: String,
}

impl std::fmt::Debug for PrecompiledCompiler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrecompiledCompiler")
            .field("roots", &self.roots)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl PrecompiledCompiler {
    /// Answers from `store`, naming requests by `roots`; `version` is the cooking engine's.
    pub fn new(
        roots: ShaderRoots,
        store: Arc<dyn ShaderStore>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            roots,
            store,
            version: version.into(),
        }
    }
}

impl ShaderCompiler for PrecompiledCompiler {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        let key = self.roots.key(request)?;
        let bytes = self
            .store
            .get(&key)
            .ok_or_else(|| ShaderError::MissingVariant(key.to_string()))?;
        let module: ShaderModule = serde_json::from_slice(&bytes)
            .map_err(|e| ShaderError::Io(format!("precompiled {key}: {e}")))?;
        match (&module.code, request.target) {
            (ShaderCode::Msl(_), Target::Msl) | (ShaderCode::SpirV(_), Target::SpirV) => Ok(module),
            _ => Err(ShaderError::Io(format!(
                "precompiled {key} holds another target's code"
            ))),
        }
    }

    fn version(&self) -> &str {
        &self.version
    }
}

/// Records the logical key of every request it passes to `inner` (the discovery pass); a request
/// outside every root is recorded as an error naming its path.
#[derive(Debug)]
pub struct RecordingCompiler<C> {
    inner: C,
    roots: ShaderRoots,
    seen: Mutex<Recorded>,
}

/// What a [`RecordingCompiler`] saw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recorded {
    /// Every request's key.
    pub keys: BTreeSet<RequestKey>,
    /// Requests that have no key (a path under no root), as errors.
    pub unkeyed: BTreeSet<String>,
}

impl<C: ShaderCompiler> RecordingCompiler<C> {
    /// Records what reaches `inner`, naming requests by `roots`.
    pub fn new(inner: C, roots: ShaderRoots) -> Self {
        Self {
            inner,
            roots,
            seen: Mutex::new(Recorded::default()),
        }
    }

    /// What has been recorded so far.
    pub fn recorded(&self) -> Recorded {
        self.seen.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl<C: ShaderCompiler> ShaderCompiler for RecordingCompiler<C> {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        let key = self.roots.key(request);
        if let Ok(mut seen) = self.seen.lock() {
            match &key {
                Ok(k) => seen.keys.insert(k.clone()),
                Err(e) => seen.unkeyed.insert(e.to_string()),
            };
        }
        self.inner.compile(request)
    }

    fn version(&self) -> &str {
        self.inner.version()
    }
}

/// A compiler for builds that have none: every compile fails with `reason`.
#[derive(Debug, Clone)]
pub struct UnavailableCompiler {
    reason: String,
}

impl UnavailableCompiler {
    /// Fails every compile with `reason`.
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl ShaderCompiler for UnavailableCompiler {
    fn compile(&self, _: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        Err(ShaderError::Toolchain(self.reason.clone()))
    }

    fn version(&self) -> &str {
        "unavailable"
    }
}

/// The development compiler: the pinned `slangc` ([`crate::SlangToolchain::locate`]) behind the
/// project DDC at `ddc`, so later starts skip it. The one place the engine locates `slangc`.
pub fn dev_compiler(ddc: &std::path::Path) -> Result<Arc<dyn ShaderCompiler>, ShaderError> {
    let toolchain = crate::SlangToolchain::locate()?;
    Ok(Arc::new(crate::CachedCompiler::new(
        crate::SlangcCompiler::new(toolchain),
        concordia_core::ddc::Ddc::new(ddc.to_path_buf()),
    )))
}
