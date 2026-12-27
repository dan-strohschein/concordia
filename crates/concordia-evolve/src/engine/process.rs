//! Process modules in the engine (M6 6.7b): an approved plugin's gen providers, run by
//! `concordia-gen`'s one `[[gen.plugin]]` runner and registered through 6.5b's forwarding.

use std::any::Any;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use concordia_api::{ApiError, ApiErrorKind, MethodRegistry};
use concordia_evolve_api::{GeneratedFile, ImportedAsset, PluginDesc, PluginError, Registrar};
use concordia_gen_api::{ContentProvider, GenContext, GenError, PluginProvider};
use concordia_reflect::TypeRegistry;
use serde_json::Value;

use super::host::{LoadedPlugin, PluginCalls, PluginHost, PluginSpec, ReloadCtx};
use crate::{HostError, Lockfile, ModuleKind, PluginDir, process_providers};

/// Loads plugins whose modules are `process` (after the D3 approval gate).
#[derive(Debug, Default)]
pub struct ProcessHost;

impl PluginHost for ProcessHost {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Process
    }

    fn load(
        &self,
        plugin: &PluginSpec<'_>,
        _registry: &mut TypeRegistry,
    ) -> Result<Box<dyn LoadedPlugin>, ApiError> {
        let built = Build::new(plugin).map_err(|e| e.to_api_error())?;
        let desc = describe(&built.dir)?;
        Ok(Box::new(ProcessPlugin {
            desc,
            calls: Arc::new(ProcessCalls {
                root: plugin.root.to_owned(),
                build: RwLock::new(built),
            }),
        }))
    }

    /// Re-approves the plugin and swaps in its current modules (same providers, new commands).
    fn reload(
        &self,
        loaded: &mut dyn LoadedPlugin,
        plugin: &PluginSpec<'_>,
        _ctx: ReloadCtx<'_>,
    ) -> Result<(), ApiError> {
        let process = loaded
            .as_any_mut()
            .downcast_mut::<ProcessPlugin>()
            .ok_or_else(|| {
                ApiError::new(
                    ApiErrorKind::Internal,
                    format!("plugin {} was not loaded by the process host", plugin.id),
                )
            })?;
        let built = Build::new(plugin).map_err(|e| e.to_api_error())?;
        if describe(&built.dir)? != process.desc {
            return Err(ApiError::new(
                ApiErrorKind::NotPermitted,
                format!(
                    "plugin {}'s gen providers changed; disable and enable it to load them",
                    plugin.id
                ),
            ));
        }
        *process
            .calls
            .build
            .write()
            .unwrap_or_else(PoisonError::into_inner) = built;
        Ok(())
    }
}

/// The plugin's descriptor: its process modules' gen providers, checked by the registrar.
fn describe(dir: &PluginDir) -> Result<PluginDesc, ApiError> {
    let mut registrar = Registrar::new(dir.id().clone());
    for module in &dir.manifest.modules {
        if let Some(process) = &module.process {
            registrar
                .gen_provider(process.generator.desc())
                .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))?;
        }
    }
    Ok(registrar.desc().clone())
}

/// What one approval covers: the plugin folder, the lock it was approved in, and its providers.
struct Build {
    dir: PluginDir,
    lock: Lockfile,
    providers: Vec<PluginProvider>,
}

impl Build {
    /// Opens and approves `plugin`, and maps its modules onto the runner.
    fn new(plugin: &PluginSpec<'_>) -> Result<Self, HostError> {
        let dir = PluginDir::open(plugin.dir)?;
        let providers = process_providers(&dir, plugin.lock)?;
        Ok(Self {
            dir,
            lock: plugin.lock.clone(),
            providers,
        })
    }
}

/// A loaded process plugin.
struct ProcessPlugin {
    desc: PluginDesc,
    calls: Arc<ProcessCalls>,
}

impl LoadedPlugin for ProcessPlugin {
    fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    fn register_methods(&self, _methods: &MethodRegistry) -> Result<Vec<String>, ApiError> {
        Ok(Vec::new())
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn extensions(&self) -> Option<Arc<dyn PluginCalls>> {
        Some(Arc::clone(&self.calls) as Arc<dyn PluginCalls>)
    }
}

/// Runs a process plugin's providers in the project, re-checking the approval on every run.
struct ProcessCalls {
    root: PathBuf,
    build: RwLock<Build>,
}

impl PluginCalls for ProcessCalls {
    fn import_asset(
        &self,
        _importer: &str,
        _path: &str,
        _bytes: &[u8],
        _settings: &Value,
    ) -> Result<ImportedAsset, PluginError> {
        Err(PluginError::unsupported("import-asset"))
    }

    fn generate(
        &self,
        provider: &str,
        request: &Value,
        seed: u64,
    ) -> Result<GeneratedFile, PluginError> {
        let build = self.build.read().unwrap_or_else(PoisonError::into_inner);
        let id = build.dir.id().clone();
        crate::native::require_approval(&build.dir, &build.lock).map_err(|e| {
            PluginError::Failed(format!(
                "{e}; nothing was run: review it, then run `concordia plugin approve {id}` and `plugin.reload`"
            ))
        })?;
        let runner = build
            .providers
            .iter()
            .find(|p| p.id() == provider)
            .ok_or_else(|| {
                PluginError::Failed(format!("plugin {id} has no gen provider {provider:?}"))
            })?;
        let made = runner
            .generate(request, seed, &GenContext::new(&self.root))
            .map_err(|e| match e {
                GenError::Invalid { .. } => PluginError::InvalidParams(e.to_string()),
                other => PluginError::Failed(other.to_string()),
            })?;
        Ok(GeneratedFile {
            bytes: made.bytes,
            info: made.info,
        })
    }
}
