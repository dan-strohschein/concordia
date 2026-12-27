//! A game's code in the pack (M19 19.5): each WASM module precompiled for the player's engine
//! configuration, and an index of the native code the player must have linked in.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use concordia_assets::AssetDb;
use concordia_core::ddc::Ddc;
use concordia_evolve::{ModuleKind, PluginId};
use concordia_script_wasm::{PrecompiledWasm, WasmBackend, WasmConfig};
use concordia_scripting::{ScriptEntry, ScriptKind, ScriptsConfig, module_name};
use serde::{Deserialize, Serialize};

use crate::cook::{ContributeError, CookContributor, Reach};
use crate::error::PackageError;
use crate::pack::{Entries, PackSet};
use crate::plugins::Plugins;

/// Where precompiled `[[scripts.module]]`s live in a pack, by their manifest path.
pub const SCRIPT_PREFIX: &str = "script/";
/// Where precompiled plugins live in a pack, by id.
pub const PLUGIN_PREFIX: &str = "plugin/";
/// The entry listing the native code a player must link ([`CodeIndex`]).
pub const CODE_INDEX: &str = "code.index";

/// The native code a package needs from its player.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodeIndex {
    /// Native modules by their `[[scripts.module]] path`, with their fingerprints.
    pub native: BTreeMap<String, String>,
    /// Native plugins' ids.
    pub plugins: BTreeSet<String>,
}

/// A package's code, ready for the player's script and plugin hosts.
#[derive(Debug, Clone, Default)]
pub struct PackedCode {
    /// What the player must link.
    pub index: CodeIndex,
    /// Precompiled gameplay modules by manifest path.
    pub scripts: BTreeMap<String, PrecompiledWasm>,
    /// Precompiled plugins by id.
    pub plugins: BTreeMap<PluginId, PrecompiledWasm>,
}

impl PackedCode {
    /// Reads `set`'s code (none in a package without any).
    pub fn read(set: &PackSet) -> Result<Self, PackageError> {
        let mut code = Self::default();
        if let Some(bytes) = set.get(CODE_INDEX)? {
            code.index = serde_json::from_slice(&bytes)
                .map_err(|e| PackageError::Code(format!("{CODE_INDEX}: {e}")))?;
        }
        for name in set.names() {
            if let Some(path) = name.strip_prefix(SCRIPT_PREFIX) {
                let module = precompiled(set, &name)?;
                code.scripts.insert(path.to_owned(), module);
            } else if let Some(id) = name.strip_prefix(PLUGIN_PREFIX) {
                let id =
                    PluginId::new(id).map_err(|e| PackageError::Code(format!("{name}: {e}")))?;
                code.plugins.insert(id, precompiled(set, &name)?);
            }
        }
        Ok(code)
    }
}

/// The precompiled module in entry `name`.
fn precompiled(set: &PackSet, name: &str) -> Result<PrecompiledWasm, PackageError> {
    let bytes = set
        .get(name)?
        .ok_or_else(|| PackageError::Code(format!("{name} vanished while reading")))?;
    // SAFETY: only `CodeContributor` writes these entries, from `WasmBackend::precompile`, and
    // `PackSet::get` checked the bytes against their BLAKE3 hash. The pack is trusted like the
    // player binary beside it.
    unsafe { PrecompiledWasm::from_trusted(&bytes) }
        .map_err(|e| PackageError::Code(format!("{name}: {e}")))
}

/// The cook's code contributor: precompiles the project's WASM modules and shipped plugins, and
/// writes the index of its native code.
pub(crate) struct CodeContributor {
    pub(crate) scripts: Option<ScriptsConfig>,
    pub(crate) plugins: Plugins,
    pub(crate) index: CodeIndex,
    /// The project DDC, which keeps compiled modules between cooks.
    pub(crate) ddc: PathBuf,
}

impl CookContributor for CodeContributor {
    fn name(&self) -> &str {
        "code"
    }

    fn contribute(&self, _: &Reach, _: &mut AssetDb) -> Result<Entries, ContributeError> {
        let mut out = Entries::new();
        self.scripts(&mut out)?;
        self.plugins(&mut out)?;
        if self.index != CodeIndex::default() {
            let bytes = serde_json::to_vec(&self.index).map_err(|e| e.to_string())?;
            out.insert(CODE_INDEX.to_owned(), bytes);
        }
        Ok(out)
    }
}

impl CodeContributor {
    fn scripts(&self, out: &mut Entries) -> Result<(), String> {
        let Some(config) = &self.scripts else {
            return Ok(());
        };
        let wasm = config.modules.iter().filter(|m| m.kind == ScriptKind::Wasm);
        let modules: Vec<&ScriptEntry> = wasm.collect();
        if modules.is_empty() {
            return Ok(());
        }
        let backend = self.backend(config.wasm_config())?;
        for module in modules {
            let name = format!("{SCRIPT_PREFIX}{}", module_name(module, &config.root));
            out.insert(name, precompile(&backend, &module.file())?);
        }
        Ok(())
    }

    fn plugins(&self, out: &mut Entries) -> Result<(), String> {
        let wasm = |p: &&crate::plugins::ShippedPlugin| p.kind == ModuleKind::Wasm;
        if !self.plugins.shipped.iter().any(|p| wasm(&p)) {
            return Ok(());
        }
        // Plugins run under the default settings, as `WasmPluginHost` runs them.
        let backend = self.backend(WasmConfig::default())?;
        for plugin in self.plugins.shipped.iter().filter(wasm) {
            let Some(file) = plugin.wasm_file() else {
                continue;
            };
            let name = format!("{PLUGIN_PREFIX}{}", plugin.id());
            out.insert(name, precompile(&backend, &file)?);
        }
        Ok(())
    }

    fn backend(&self, config: WasmConfig) -> Result<WasmBackend, String> {
        let backend = WasmBackend::portable(config).map_err(|e| e.to_string())?;
        Ok(backend.with_cache(Ddc::new(self.ddc.clone())))
    }
}

fn precompile(backend: &WasmBackend, file: &Path) -> Result<Vec<u8>, String> {
    let wasm = std::fs::read(file).map_err(|e| {
        format!(
            "{}: {e}; build the module before packaging the game",
            file.display()
        )
    })?;
    backend
        .precompile(&wasm)
        .map_err(|e| format!("{}: {e}", file.display()))
}
