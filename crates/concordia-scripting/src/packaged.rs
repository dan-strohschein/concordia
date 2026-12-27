//! A packaged game's module code (M19 19.5): WASM the packager precompiled and native modules
//! linked into the player. A project configured with it never reads a module file, compiles or
//! loads a library.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_script::{LinkedModule, ModuleSource, ScriptBackend, ScriptModule, TestBackend};
use concordia_script_wasm::PrecompiledWasm;

/// A native module linked into the player.
#[derive(Clone)]
pub struct LinkedNative {
    /// The module.
    pub module: Arc<dyn LinkedModule>,
    /// Its fingerprint as the project's own engine reports it ([`crate::native_fingerprint`]).
    pub fingerprint: String,
}

/// A packaged game's modules, by their `[[scripts.module]] path`.
#[derive(Clone, Default)]
pub struct PackagedScripts {
    /// The precompiled WASM modules.
    pub wasm: BTreeMap<String, PrecompiledWasm>,
    /// The linked native modules.
    pub native: BTreeMap<String, LinkedNative>,
}

impl std::fmt::Debug for PackagedScripts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackagedScripts")
            .field("wasm", &self.wasm.keys().collect::<Vec<_>>())
            .field("native", &self.native.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl PackagedScripts {
    /// The WASM module packed for `path`.
    pub(crate) fn wasm(&self, path: &str) -> Result<&PrecompiledWasm, String> {
        self.wasm
            .get(path)
            .ok_or_else(|| format!("{path}: this WASM module is not in the package"))
    }

    /// The native module linked for `path`, ready to run, and its fingerprint.
    pub(crate) fn native(&self, path: &str) -> Result<(Arc<dyn ScriptModule>, String), String> {
        let linked = self
            .native
            .get(path)
            .ok_or_else(|| format!("{path}: this native module is not linked into the player"))?;
        let module = TestBackend::new()
            .link_value(path, Arc::clone(&linked.module))
            .load(&ModuleSource::Linked(path.to_owned()))
            .map_err(|e| format!("{path}: {e}"))?;
        Ok((module, linked.fingerprint.clone()))
    }
}
