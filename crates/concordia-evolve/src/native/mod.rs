//! The native plugin host (M6 6.3): an orchestration over `concordia-script-native`'s
//! `NativeBackend` and `concordia-script`'s `ScriptHost`. It adds the approval gate (D3), the V2
//! method calls bridged into the engine's dynamic method tier, hot reload and the static link;
//! it loads no library itself.

mod caller;
mod gate;
pub(crate) use gate::require_approval;
mod linked;
mod methods;

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use concordia_api::{ApiError, ApiErrorKind, MethodRegistry};
use concordia_assets::Importer;
use concordia_evolve_api::{HostApi, PluginDesc, PluginError};
use concordia_gen_api::ContentProvider;
use concordia_reflect::TypeRegistry;
use concordia_script::{
    HostConfig, ModuleSource, ReloadReport, ScriptBackend, ScriptError, ScriptHost, ScriptModule,
};
use concordia_script_native::{NativeBackend, NativeModule, check_module_source};
use concordia_terra::World;

use crate::{
    ApprovalReason, Environment, HashError, ManifestError, ModuleKind, PluginId, PluginManifest,
    ResolveError,
};
use crate::{Lockfile, check_compat};

pub use caller::PluginCaller;
pub use methods::{EngineHost, register_plugin_methods};

use caller::{CallerSlot, DylibCaller};
pub use linked::LinkedPlugin;
use linked::StaticModule;

/// A plugin's directory and its parsed `evolve.toml`.
#[derive(Debug, Clone)]
pub struct PluginDir {
    /// The directory.
    pub dir: PathBuf,
    /// Its manifest.
    pub manifest: PluginManifest,
}

impl PluginDir {
    /// Reads `dir/evolve.toml`.
    pub fn open(dir: &Path) -> Result<Self, HostError> {
        let path = dir.join("evolve.toml");
        let text = std::fs::read_to_string(&path).map_err(|e| HostError::Io {
            path: path.clone(),
            reason: e.to_string(),
        })?;
        let manifest =
            PluginManifest::parse(&text).map_err(|e| HostError::Manifest { path, source: e })?;
        Ok(Self {
            dir: dir.to_owned(),
            manifest,
        })
    }

    /// The plugin id.
    pub fn id(&self) -> &PluginId {
        &self.manifest.plugin.id
    }

    /// The native module's library file (the manifest's module path).
    pub fn library(&self) -> Result<PathBuf, HostError> {
        self.manifest
            .modules
            .iter()
            .find(|m| m.kind == ModuleKind::Native)
            .map(|m| library_path(&self.dir, &m.path))
            .ok_or_else(|| HostError::NoNativeModule(self.id().clone()))
    }
}

/// A native module's library file: `path` under `dir`, with the platform's library extension
/// when it names none (as `[[scripts.module]]` does).
pub(crate) fn library_path(dir: &Path, path: &str) -> PathBuf {
    let file = dir.join(path);
    match file.extension() {
        Some(_) => file,
        None => file.with_extension(std::env::consts::DLL_EXTENSION),
    }
}

/// Why a native plugin was not loaded or reloaded. Nothing is registered when one is returned.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// The plugin's current content is not approved (D3).
    #[error("plugin {id} is not approved: {}", gate::describe(reason))]
    NotApproved {
        /// The plugin.
        id: PluginId,
        /// Why.
        reason: ApprovalReason,
    },
    /// The plugin directory couldn't be hashed.
    #[error("plugin {id}: {source}")]
    Hash {
        /// The plugin.
        id: PluginId,
        /// Why.
        source: HashError,
    },
    /// A file couldn't be read.
    #[error("{}: {reason}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        reason: String,
    },
    /// `evolve.toml` is invalid.
    #[error("{}: {source}", path.display())]
    Manifest {
        /// The manifest.
        path: PathBuf,
        /// Why.
        source: ManifestError,
    },
    /// The engine or Evolve API version doesn't fit the manifest's ranges.
    #[error(transparent)]
    Compat(#[from] ResolveError),
    /// The manifest declares no native module.
    #[error("plugin {0} declares no native [[module]]")]
    NoNativeModule(PluginId),
    /// No plugin is linked under this id.
    #[error("no plugin {0} is linked into this build")]
    NotLinked(PluginId),
    /// The plugin's source keeps hidden state.
    #[error("plugin {id}: {reason}")]
    SourceCheck {
        /// The plugin.
        id: PluginId,
        /// The check's findings.
        reason: String,
    },
    /// Loading, describing or registering failed (a panic in `describe` included).
    #[error("plugin {id}: {source}")]
    Script {
        /// The plugin.
        id: PluginId,
        /// Why.
        source: ScriptError,
    },
    /// The library's descriptor is invalid or not this plugin's.
    #[error("plugin {id}: {reason}")]
    Descriptor {
        /// The plugin.
        id: PluginId,
        /// Why.
        reason: String,
    },
    /// Its methods could not join the dynamic tier.
    #[error("plugin {id}: {}", source.message)]
    Methods {
        /// The plugin.
        id: PluginId,
        /// The registry's refusal.
        source: ApiError,
    },
}

impl HostError {
    /// The error as the Engine API reports it: `NotPermitted` with the approve command for an
    /// unapproved plugin (D3), `ScriptFailed` otherwise.
    pub fn to_api_error(&self) -> ApiError {
        match self {
            Self::NotApproved { id, .. } => {
                ApiError::new(ApiErrorKind::NotPermitted, self.to_string())
                    .suggest([format!("concordia plugin approve {id}")])
            }
            Self::Methods { source, .. } => source.clone(),
            _ => ApiError::new(ApiErrorKind::ScriptFailed, self.to_string()),
        }
    }
}

/// A point in [`NativeHost`]'s load, reported to an [`NativeHost::on_stage`] observer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStage {
    /// The plugin directory's content hash was approved; the library isn't copied yet.
    Hashed,
    /// The library was copied; the copy isn't checked or loaded yet.
    Copied,
}

type StageHook = Box<dyn Fn(LoadStage) + Send + Sync>;

/// Loads native plugins: dylibs (approved by hash) and plugins linked into the binary.
pub struct NativeHost {
    backend: NativeBackend,
    linked: std::collections::BTreeMap<PluginId, Arc<StaticModule>>,
    on_stage: Option<StageHook>,
}

impl std::fmt::Debug for NativeHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeHost")
            .field("backend", &self.backend)
            .field("linked", &self.linked.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl NativeHost {
    /// A host that copies libraries into `copy_dir` before loading them.
    pub fn new(copy_dir: impl Into<PathBuf>) -> Self {
        Self {
            backend: NativeBackend::new(copy_dir),
            linked: std::collections::BTreeMap::new(),
            on_stage: None,
        }
    }

    /// Calls `observer` at each [`LoadStage`] of a library load: a seam for testing what
    /// happens when files change mid-load.
    #[must_use]
    pub fn on_stage(mut self, observer: impl Fn(LoadStage) + Send + Sync + 'static) -> Self {
        self.on_stage = Some(Box::new(observer));
        self
    }

    /// Links `plugin` (a `Box<dyn Plugin>` or a [`LinkedPlugin`] with in-process importers and
    /// providers) into the binary under `id` (the shipping build's static path, through
    /// `ModuleSource::Linked`). Linked code was approved when it was built in, so it is not
    /// gated again.
    #[must_use]
    pub fn link(mut self, id: PluginId, plugin: impl Into<LinkedPlugin>) -> Self {
        let linked = Arc::new(StaticModule::new(id.clone(), plugin.into()));
        self.backend = self.backend.link_value(id.as_str(), linked.clone());
        self.linked.insert(id, linked);
        self
    }

    /// Loads `plugin`'s native module if `lock` approves its current content hash: checks the
    /// version ranges and the source, loads a copy of the library, then registers its types.
    pub fn load(
        &self,
        plugin: &PluginDir,
        lock: &Lockfile,
        registry: &mut TypeRegistry,
        config: HostConfig,
    ) -> Result<NativePlugin, HostError> {
        let module = self.open(plugin, lock)?;
        let desc = describe(plugin.id(), &module)?;
        let host = script_host(plugin.id(), module.clone(), registry, config)?;
        Ok(NativePlugin::new(desc, host, Arc::new(DylibCaller(module))))
    }

    /// Whether a plugin is linked under `id`.
    pub fn is_linked(&self, id: &PluginId) -> bool {
        self.linked.contains_key(id)
    }

    /// Loads the plugin linked under `id`.
    pub fn load_linked(
        &self,
        id: &PluginId,
        registry: &mut TypeRegistry,
        config: HostConfig,
    ) -> Result<NativePlugin, HostError> {
        let linked = self
            .linked
            .get(id)
            .ok_or_else(|| HostError::NotLinked(id.clone()))?;
        let registrar = linked.registrar().map_err(|reason| HostError::Descriptor {
            id: id.clone(),
            reason,
        })?;
        let module = self
            .backend
            .load(&ModuleSource::Linked(id.as_str().to_owned()))
            .map_err(|source| script_error(id, source))?;
        let desc = registrar.desc().clone();
        let host = script_host(id, module, registry, config)?;
        let mut plugin = NativePlugin::new(desc, host, Arc::new(registrar));
        plugin.importers = linked.importers().to_vec();
        plugin.providers = linked.providers().to_vec();
        Ok(plugin)
    }

    /// Swaps in `plugin`'s current build between ticks (approved again: a rebuild changes the
    /// hash). Types migrate through `ScriptHost::reload` (all or nothing); processors take the
    /// new code from the next tick; changed methods are re-registered, which fires
    /// `tools/list_changed`.
    pub fn reload(
        &self,
        loaded: &mut NativePlugin,
        plugin: &PluginDir,
        lock: &Lockfile,
        registry: &mut TypeRegistry,
        world: &mut World,
        methods: &MethodRegistry,
    ) -> Result<ReloadReport, HostError> {
        if plugin.id() != loaded.id() {
            return Err(HostError::Descriptor {
                id: loaded.id().clone(),
                reason: format!("cannot reload it from plugin {}", plugin.id()),
            });
        }
        let module = self.open(plugin, lock)?;
        let desc = describe(plugin.id(), &module)?;
        let report = loaded
            .host
            .reload(module.clone(), registry, world)
            .map_err(|source| script_error(plugin.id(), source))?;
        loaded.swap(desc, Arc::new(DylibCaller(module)), methods)?;
        Ok(report)
    }

    /// Libraries loaded so far (old builds stay loaded until the host is dropped).
    pub fn loaded_libraries(&self) -> usize {
        self.backend.loaded_libraries()
    }

    /// The gate, the checks and the library load: everything before registration. The
    /// library is copied first; the copy's hash must be the approved one, and the copy is what
    /// loads, so a file swapped mid-load is never loaded.
    fn open(&self, plugin: &PluginDir, lock: &Lockfile) -> Result<Arc<NativeModule>, HostError> {
        gate::require_approval(plugin, lock)?;
        self.reached(LoadStage::Hashed);
        check_compat(&plugin.manifest, &Environment::current())?;
        let library = plugin.library()?;
        check_source(plugin)?;
        let staged = self
            .backend
            .stage(&library)
            .map_err(|source| script_error(plugin.id(), source))?;
        self.reached(LoadStage::Copied);
        gate::require_library(plugin.id(), staged.path(), lock)?;
        self.backend
            .load_staged(staged)
            .map_err(|source| script_error(plugin.id(), source))
    }

    fn reached(&self, stage: LoadStage) {
        if let Some(observer) = &self.on_stage {
            observer(stage);
        }
    }
}

/// Runs the hidden-state check on the plugin's `src/` when it ships its source.
fn check_source(plugin: &PluginDir) -> Result<(), HostError> {
    let src = plugin.dir.join("src");
    if !src.is_dir() {
        return Ok(());
    }
    check_module_source(&src).map_err(|e| HostError::SourceCheck {
        id: plugin.id().clone(),
        reason: e.to_string(),
    })
}

fn script_error(id: &PluginId, source: ScriptError) -> HostError {
    HostError::Script {
        id: id.clone(),
        source,
    }
}

/// The library's plugin descriptor, re-validated and checked to be `id`'s.
fn describe(id: &PluginId, module: &NativeModule) -> Result<PluginDesc, HostError> {
    let fail = |reason: String| HostError::Descriptor {
        id: id.clone(),
        reason,
    };
    let json = module
        .describe_json()
        .map_err(|fault| script_error(id, ScriptError::Describe(fault)))?;
    if module.table_version() < 2 {
        return Err(fail(
            "the library speaks only the V1 script table; build it with export_plugin!(T, id)"
                .into(),
        ));
    }
    let text = String::from_utf8(json).map_err(|e| fail(e.to_string()))?;
    let desc = PluginDesc::from_json(&text).map_err(|e| fail(e.to_string()))?;
    if desc.id != *id {
        return Err(fail(format!(
            "the library describes plugin {}, not {id}",
            desc.id
        )));
    }
    Ok(desc)
}

/// Registers the module's types and builds its script host.
fn script_host(
    id: &PluginId,
    module: Arc<dyn ScriptModule>,
    registry: &mut TypeRegistry,
    config: HostConfig,
) -> Result<ScriptHost, HostError> {
    ScriptHost::load(module, registry, config).map_err(|source| script_error(id, source))
}

/// One loaded native plugin: its descriptor, its script host and its method caller.
pub struct NativePlugin {
    desc: PluginDesc,
    host: ScriptHost,
    caller: CallerSlot,
    importers: Vec<Arc<dyn Importer>>,
    providers: Vec<Arc<dyn ContentProvider>>,
}

impl std::fmt::Debug for NativePlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativePlugin")
            .field("id", &self.desc.id)
            .finish_non_exhaustive()
    }
}

impl NativePlugin {
    fn new(desc: PluginDesc, host: ScriptHost, caller: Arc<dyn PluginCaller>) -> Self {
        Self {
            desc,
            host,
            caller: Arc::new(RwLock::new(caller)),
            importers: Vec::new(),
            providers: Vec::new(),
        }
    }

    /// Its in-process importers (a linked plugin's; a dylib has none).
    pub fn importers(&self) -> &[Arc<dyn Importer>] {
        &self.importers
    }

    /// Its in-process gen providers (a linked plugin's; a dylib has none).
    pub fn providers(&self) -> &[Arc<dyn ContentProvider>] {
        &self.providers
    }

    /// Its id.
    pub fn id(&self) -> &PluginId {
        &self.desc.id
    }

    /// What it registered.
    pub fn desc(&self) -> &PluginDesc {
        &self.desc
    }

    /// Its script host (types, processors, faults, logs).
    pub fn host(&self) -> &ScriptHost {
        &self.host
    }

    /// Calls one of its methods directly (in process, no engine).
    pub fn call(
        &self,
        method: &str,
        params: &serde_json::Value,
        host: &mut dyn HostApi,
    ) -> Result<serde_json::Value, PluginError> {
        caller::current(&self.caller).call(method, params, host)
    }

    /// Registers its methods in the dynamic tier, owned by its id; on a refusal none stay.
    pub fn register_methods(&self, methods: &MethodRegistry) -> Result<Vec<String>, ApiError> {
        methods::register(methods, &self.desc, &self.caller)
    }

    /// Removes its methods from the dynamic tier (its types stay registered: reflection can't
    /// unregister, by design; its processors leave at the next play).
    pub fn unload(self, methods: &MethodRegistry) -> Vec<String> {
        methods.remove_owner(self.id().as_str())
    }

    /// Points at a new build; re-registers the methods only if their declarations changed.
    fn swap(
        &mut self,
        desc: PluginDesc,
        caller: Arc<dyn PluginCaller>,
        methods: &MethodRegistry,
    ) -> Result<(), HostError> {
        *self.caller.write().unwrap_or_else(PoisonError::into_inner) = caller;
        let changed = self.desc.methods != desc.methods;
        let registered = methods
            .all()
            .iter()
            .any(|m| m.owner() == Some(self.id().as_str()));
        self.desc = desc;
        if changed && registered {
            methods.remove_owner(self.id().as_str());
            self.register_methods(methods)
                .map_err(|source| HostError::Methods {
                    id: self.id().clone(),
                    source,
                })?;
        }
        Ok(())
    }
}
