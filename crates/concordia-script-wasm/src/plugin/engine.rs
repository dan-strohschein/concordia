//! The WASM host behind the engine's seam (M6 6.5b): `PluginsModule` loads `wasm` modules through
//! [`WasmPluginHost`], each sandboxed by the grants `evolve.lock` records for it.

use std::any::Any;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use concordia_api::{ApiError, ApiErrorKind, MethodRegistry};
use concordia_core::ddc::Ddc;
use concordia_evolve::{
    LoadedPlugin, ModuleKind, PluginCaller, PluginCalls, PluginHost, PluginId, PluginSpec, Policy,
    ReloadCtx, content_hash, register_plugin_methods,
};
use concordia_evolve_api::{GeneratedFile, HostApi, ImportedAsset, PluginDesc, PluginError};
use concordia_reflect::TypeRegistry;
use concordia_script::{HostConfig, ScriptHost};
use concordia_terra::World;
use serde_json::{Value, json};

use super::{PluginComponent, PluginConfig};
use crate::{PrecompiledWasm, WasmBackend, WasmConfig};

/// Loads WASM plugins for the engine; its backend is created on the first load.
pub struct WasmPluginHost {
    cache: Option<PathBuf>,
    /// A packaged game's plugins; then nothing is read from disk or compiled.
    packaged: Option<BTreeMap<PluginId, PrecompiledWasm>>,
    backend: OnceLock<Result<WasmBackend, String>>,
}

impl std::fmt::Debug for WasmPluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmPluginHost")
            .field("cache", &self.cache)
            .field("packaged", &self.packaged)
            .finish_non_exhaustive()
    }
}

impl WasmPluginHost {
    /// A host that precompiles into the derived-data cache at `cache`, if any.
    pub fn new(cache: Option<PathBuf>) -> Self {
        Self {
            cache,
            packaged: None,
            backend: OnceLock::new(),
        }
    }

    /// Loads only `plugins`, which a package holds precompiled (M19 19.5). The packager checked
    /// each plugin's content against its grants, so the lock's grants apply as recorded.
    #[must_use]
    pub fn with_packaged(mut self, plugins: BTreeMap<PluginId, PrecompiledWasm>) -> Self {
        self.packaged = Some(plugins);
        self
    }

    fn backend(&self) -> Result<&WasmBackend, ApiError> {
        self.backend
            .get_or_init(|| {
                let backend = WasmBackend::new(WasmConfig::default()).map_err(|e| e.to_string())?;
                Ok(match &self.cache {
                    Some(dir) => backend.with_cache(Ddc::new(dir.clone())),
                    None => backend,
                })
            })
            .as_ref()
            .map_err(|e| failed(format!("the WASM plugin host: {e}")))
    }

    /// Loads `plugin`'s WASM module under the grants its lock entry records for its current
    /// content (none without one, or when the content changed since).
    fn component(&self, plugin: &PluginSpec<'_>) -> Result<Arc<PluginComponent>, ApiError> {
        if let Some(packaged) = &self.packaged {
            return self.packaged_component(packaged, plugin);
        }
        let module = plugin
            .manifest
            .modules
            .iter()
            .find(|m| m.kind == ModuleKind::Wasm)
            .ok_or_else(|| failed(format!("plugin {} has no wasm module", plugin.id)))?;
        let path = plugin.dir.join(&module.path);
        let wasm = std::fs::read(&path).map_err(|e| {
            failed(format!("plugin {}: {}: {e}", plugin.id, path.display())).suggest([format!(
                "build it first: concordia plugin build {}",
                plugin.id
            )])
        })?;
        let policy = policy(plugin)?;
        self.backend()?
            .load_plugin(&wasm, PluginConfig::new(plugin.root, policy))
            .map_err(|e| failed(e.to_string()))
    }

    /// `plugin`'s module from the package, under the grants its lock entry records.
    fn packaged_component(
        &self,
        packaged: &BTreeMap<PluginId, PrecompiledWasm>,
        plugin: &PluginSpec<'_>,
    ) -> Result<Arc<PluginComponent>, ApiError> {
        let module = packaged
            .get(plugin.id)
            .ok_or_else(|| failed(format!("plugin {} is not in this package", plugin.id)))?;
        let policy = match plugin.lock.get(plugin.id) {
            Some(entry) => Policy::for_content(plugin.lock, plugin.id, &entry.hash),
            None => Policy::none(plugin.id.clone()),
        };
        self.backend()?
            .load_precompiled_plugin(module, PluginConfig::new(plugin.root, policy))
            .map_err(|e| failed(e.to_string()))
    }
}

impl PluginHost for WasmPluginHost {
    fn kind(&self) -> ModuleKind {
        ModuleKind::Wasm
    }

    fn load(
        &self,
        plugin: &PluginSpec<'_>,
        registry: &mut TypeRegistry,
    ) -> Result<Box<dyn LoadedPlugin>, ApiError> {
        let component = self.component(plugin)?;
        let host = ScriptHost::load(component.clone(), registry, HostConfig::default())
            .map_err(|e| failed(format!("plugin {}: {e}", plugin.id)))?;
        Ok(Box::new(LoadedWasm {
            desc: component.desc().clone(),
            calls: Arc::new(WasmCalls(RwLock::new(component))),
            host,
        }))
    }

    fn reload(
        &self,
        loaded: &mut dyn LoadedPlugin,
        plugin: &PluginSpec<'_>,
        ctx: ReloadCtx<'_>,
    ) -> Result<(), ApiError> {
        let wasm = loaded
            .as_any_mut()
            .downcast_mut::<LoadedWasm>()
            .ok_or_else(|| {
                ApiError::new(
                    ApiErrorKind::Internal,
                    format!("plugin {} was not loaded by the WASM host", plugin.id),
                )
            })?;
        let component = self.component(plugin)?;
        let mut idle = World::new();
        let world = ctx.play.unwrap_or(&mut idle);
        wasm.host
            .reload(component.clone(), ctx.registry, world)
            .map_err(|e| failed(format!("plugin {}: {e}", plugin.id)))?;
        wasm.swap(component, ctx.methods)
    }
}

/// A loaded WASM plugin: its descriptor, its script host and the component its calls reach.
struct LoadedWasm {
    desc: PluginDesc,
    calls: Arc<WasmCalls>,
    host: ScriptHost,
}

impl LoadedWasm {
    /// Points the calls at `component`; re-registers the methods if their declarations changed.
    fn swap(
        &mut self,
        component: Arc<PluginComponent>,
        methods: &MethodRegistry,
    ) -> Result<(), ApiError> {
        let desc = component.desc().clone();
        *self.calls.0.write().unwrap_or_else(PoisonError::into_inner) = component;
        let changed = desc.methods != self.desc.methods;
        self.desc = desc;
        if changed {
            methods.remove_owner(self.desc.id.as_str());
            self.register_methods(methods)?;
        }
        Ok(())
    }
}

impl LoadedPlugin for LoadedWasm {
    fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    fn register_methods(&self, methods: &MethodRegistry) -> Result<Vec<String>, ApiError> {
        register_plugin_methods(methods, &self.desc, self.calls.clone())
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn extensions(&self) -> Option<Arc<dyn PluginCalls>> {
        Some(self.calls.clone())
    }

    fn script_host(&self) -> Option<&ScriptHost> {
        Some(&self.host)
    }
}

/// The current build of a WASM plugin, for its methods, importers and gen providers.
struct WasmCalls(RwLock<Arc<PluginComponent>>);

impl WasmCalls {
    fn current(&self) -> Arc<PluginComponent> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }
}

impl PluginCaller for WasmCalls {
    fn call(
        &self,
        method: &str,
        params: &Value,
        host: &mut dyn HostApi,
    ) -> Result<Value, PluginError> {
        self.current().call_method(method, params, host)
    }
}

impl PluginCalls for WasmCalls {
    fn import_asset(
        &self,
        importer: &str,
        path: &str,
        bytes: &[u8],
        settings: &Value,
    ) -> Result<ImportedAsset, PluginError> {
        self.current().import_asset(importer, path, bytes, settings)
    }

    /// World 0.1's `generate` returns only bytes, so the info is `{}`.
    fn generate(
        &self,
        provider: &str,
        request: &Value,
        seed: u64,
    ) -> Result<GeneratedFile, PluginError> {
        let bytes = self.current().generate(provider, request, seed)?;
        Ok(GeneratedFile {
            bytes,
            info: json!({}),
        })
    }
}

/// The grants `plugin` holds for its content as it is on disk now: none when it changed since
/// they were granted (ADR-0141), until a human re-grants.
fn policy(plugin: &PluginSpec<'_>) -> Result<Policy, ApiError> {
    let current =
        content_hash(plugin.dir).map_err(|e| failed(format!("plugin {}: {e}", plugin.id)))?;
    Ok(Policy::for_content(plugin.lock, plugin.id, &current))
}

fn failed(message: String) -> ApiError {
    ApiError::new(ApiErrorKind::ScriptFailed, message)
}
