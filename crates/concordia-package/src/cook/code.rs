//! Precompiling a game's code into the pack (M19 19.5); `crate::code` reads it back.

use std::path::{Path, PathBuf};

use concordia_assets::AssetDb;
use concordia_core::ddc::Ddc;
use concordia_evolve::ModuleKind;
use concordia_script_wasm::{WasmBackend, WasmConfig};
use concordia_scripting::{ScriptEntry, ScriptKind, ScriptsConfig, module_name};

use super::{ContributeError, CookContributor, Reach};
use crate::code::{CODE_INDEX, CodeIndex, PLUGIN_PREFIX, SCRIPT_PREFIX};
use crate::pack::Entries;
use crate::plugins::Plugins;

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
