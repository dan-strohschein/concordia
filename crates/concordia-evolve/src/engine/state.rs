//! What the engine holds for plugins: the hosts, the loaded plugins and those that failed, and
//! the load, unload and reconcile steps the `plugin.*` methods and `concordia.toml` edits share.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use concordia_api::{ApiError, ApiErrorKind, Engine};

use super::extend::{InProcess, Owners};
use super::host::{LoadedPlugin, PluginHost, PluginSpec};
use crate::{
    FirstParty, PluginEntry, PluginId, PluginManifest, PluginProject, PluginsSection, ProjectError,
    plugins_section, read_manifest,
};

/// `concordia.toml`, as `Engine::read_text`/`write_text` name it.
pub(crate) const PROJECT_FILE: &str = "concordia.toml";
/// Its extension.
pub(crate) const TOML: &str = ".toml";

/// One loaded plugin and the host kind that loaded it.
pub(crate) struct Loaded {
    pub(crate) plugin: Box<dyn LoadedPlugin>,
    pub(crate) host: Arc<dyn PluginHost>,
    /// Its version (part of its importers' and gen providers' versions).
    pub(crate) version: semver::Version,
    /// Its in-process importers and providers, as registered.
    pub(crate) in_process: InProcess,
}

/// The engine's plugins.
pub(crate) struct Plugins {
    pub(crate) root: PathBuf,
    pub(crate) hosts: Vec<Arc<dyn PluginHost>>,
    pub(crate) loaded: BTreeMap<PluginId, Loaded>,
    /// Enabled plugins that failed to load, with why (shown by `plugin.list`).
    pub(crate) failed: BTreeMap<PluginId, String>,
    /// A reconcile left disabled plugins loaded because a play world ran.
    pub(crate) deferred: bool,
    /// The first-party plugins whose engine approvals this build accepts (6.7a).
    pub(crate) first_party: FirstParty,
}

/// The shared handle the module and its methods (through `Engine::state`) hold.
#[derive(Clone)]
pub(crate) struct PluginsHandle(pub(crate) Arc<Mutex<Plugins>>);

impl PluginsHandle {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Plugins> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine's handle (present whenever the plugins module is).
    pub(crate) fn of(engine: &Engine) -> Result<Self, ApiError> {
        engine
            .state::<Self>()
            .cloned()
            .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the plugins module has no state"))
    }
}

impl Plugins {
    /// The project's `[plugins]` and `evolve.lock` as on disk.
    pub(crate) fn project(&self) -> Result<PluginProject, ApiError> {
        PluginProject::open(&self.root)
            .map(|p| p.with_first_party(self.first_party.clone()))
            .map_err(project_error)
    }

    /// Loads `id` (listed in `project`) and registers its types and methods; on an error nothing
    /// stays registered but its types (which can't be unregistered).
    pub(crate) fn load(
        &mut self,
        engine: &mut Engine,
        project: &PluginProject,
        id: &PluginId,
    ) -> Result<(), ApiError> {
        let entry = entry(project.plugins(), id)?;
        let dir = project.plugin_dir(&entry.source);
        let manifest = read_manifest(&dir).map_err(project_error)?;
        let host = self.host_for(id, &manifest)?;
        let spec = PluginSpec {
            id,
            dir: &dir,
            manifest: &manifest,
            lock: project.lock(),
            root: &self.root,
        };
        let (registry, _) = engine.registry_and_play_mut();
        let plugin = host.load(&spec, registry)?;
        if plugin.desc().id != *id {
            return Err(ApiError::new(
                ApiErrorKind::ScriptFailed,
                format!("plugin {id} describes itself as {}", plugin.desc().id),
            ));
        }
        plugin.register_methods(engine.methods())?;
        let version = manifest.plugin.version.clone();
        let owners = self.owners(id);
        let in_process = match forward(engine, plugin.as_ref(), &version, &owners) {
            Ok(in_process) => in_process,
            Err(e) => {
                engine.methods().remove_owner(id.as_str());
                return Err(e);
            }
        };
        concordia_studio::offer_plugin(engine, studio_offer(plugin.desc()));
        self.failed.remove(id);
        let loaded = Loaded {
            plugin,
            host,
            version,
            in_process,
        };
        self.loaded.insert(id.clone(), loaded);
        Ok(())
    }

    /// Removes `id`'s methods (its tools go at once); its types stay registered.
    pub(crate) fn unload(&mut self, engine: &mut Engine, id: &PluginId) -> Vec<String> {
        self.failed.remove(id);
        match self.loaded.remove(id) {
            Some(loaded) => {
                for other in self.loaded.values_mut() {
                    other.in_process.inherit(&loaded.in_process);
                }
                super::extend::remove(engine, loaded.plugin.desc());
                super::extend::remove_in_process(engine, loaded.in_process);
                concordia_studio::withdraw_plugin(engine, id.as_str());
                engine.methods().remove_owner(id.as_str())
            }
            None => Vec::new(),
        }
    }

    /// What the loaded plugins other than `except` serve (gen provider ids, importer extensions).
    pub(crate) fn owners(&self, except: &PluginId) -> Owners {
        let mut owners = Owners::default();
        for (_, loaded) in self.loaded.iter().filter(|(id, _)| *id != except) {
            owners.add(loaded.plugin.as_ref(), &loaded.in_process);
        }
        owners
    }

    /// The host for `manifest`'s modules, which must all be of one kind.
    fn host_for(
        &self,
        id: &PluginId,
        manifest: &PluginManifest,
    ) -> Result<Arc<dyn PluginHost>, ApiError> {
        if let Some(mixed) = manifest.mixed_kinds() {
            return Err(ApiError::new(ApiErrorKind::NotPermitted, mixed.message(id))
                .suggest([mixed.suggestion()]));
        }
        manifest
            .modules
            .iter()
            .find_map(|m| self.hosts.iter().find(|h| h.kind() == m.kind))
            .cloned()
            .ok_or_else(|| {
                let kinds: Vec<&str> = manifest.modules.iter().map(|m| m.kind.as_str()).collect();
                ApiError::new(
                    ApiErrorKind::NotPermitted,
                    format!(
                        "plugin {id} has no module this engine can load (modules: [{}])",
                        kinds.join(", ")
                    ),
                )
            })
    }

    /// Makes the loaded set follow `section`: loads newly enabled plugins (a failure is kept in
    /// `failed`) and unloads disabled ones, unless a play world runs (then they stay until the
    /// next reconcile).
    pub(crate) fn reconcile(&mut self, engine: &mut Engine, project: &PluginProject) {
        let section = project.plugins();
        let playing = engine.world(concordia_api::WorldSel::play).is_ok();
        let stale: Vec<PluginId> = self
            .loaded
            .keys()
            .filter(|id| !section.get(*id).is_some_and(|e| e.enabled))
            .cloned()
            .collect();
        self.failed
            .retain(|id, _| section.get(id).is_some_and(|e| e.enabled));
        self.deferred = playing && !stale.is_empty();
        for id in stale {
            if playing {
                tracing::warn!(target: "concordia::plugin", %id, "disabled during play; unloads after sim.stop");
            } else {
                self.unload(engine, &id);
            }
        }
        for (id, _) in section.iter().filter(|(_, e)| e.enabled) {
            if self.loaded.contains_key(id) || self.failed.contains_key(id) {
                continue;
            }
            if let Err(e) = self.load(engine, project, id) {
                tracing::error!(target: "concordia::plugin", %id, error = %e.message, "plugin failed to load");
                self.failed.insert(id.clone(), e.message);
            }
        }
        self.mark_inactive(engine);
    }

    /// Tells the engine which known plugins are not loaded (their components read as opaque).
    pub(crate) fn mark_inactive(&self, engine: &mut Engine) {
        let inactive: Vec<PluginId> = engine
            .known_plugins()
            .iter()
            .filter(|id| !self.loaded.contains_key(*id))
            .cloned()
            .collect();
        engine.set_inactive_plugins(inactive);
    }
}

/// Registers `plugin`'s importers and gen providers (if it has any) at `version`: forwarded
/// ones, then in-process ones (returned, for their removal). Refused, with nothing registered,
/// when one would take over what `owners` (the other plugins) or the engine serve.
pub(crate) fn forward(
    engine: &mut Engine,
    plugin: &dyn LoadedPlugin,
    version: &semver::Version,
    owners: &Owners,
) -> Result<InProcess, ApiError> {
    super::extend::check_clashes(engine, plugin, owners)?;
    if let Some(calls) = plugin.extensions() {
        super::extend::add(engine, plugin.desc(), version, &calls)?;
    }
    Ok(super::extend::add_in_process(
        engine,
        plugin.importers(),
        plugin.providers(),
    ))
}

/// `id`'s `[plugins]` entry, or `InvalidParams` suggesting `concordia plugin add`.
pub(crate) fn entry<'a>(
    section: &'a PluginsSection,
    id: &PluginId,
) -> Result<&'a PluginEntry, ApiError> {
    section.get(id).ok_or_else(|| {
        let listed: Vec<&str> = section.keys().map(PluginId::as_str).collect();
        ApiError::new(
            ApiErrorKind::InvalidParams,
            format!(
                "plugin {id} is not in concordia.toml [plugins] (listed: [{}])",
                listed.join(", ")
            ),
        )
        .at("/id")
        .suggest([format!("concordia plugin add <path to {id}>")])
    })
}

/// `[plugins]` of `text` (the current `concordia.toml`).
pub(crate) fn section_of(text: &str) -> Result<PluginsSection, ApiError> {
    plugins_section(text).map_err(project_error)
}

/// A project error as the Engine API reports it.
pub(crate) fn project_error(error: ProjectError) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, error.to_string())
}

/// What a plugin offers Agent Studio: its role and skill files and its tools (D5).
fn studio_offer(desc: &concordia_evolve_api::PluginDesc) -> concordia_studio::PluginOffer {
    let files = |list: &[concordia_evolve_api::StudioFile]| {
        list.iter()
            .map(|f| (f.name.clone(), f.contents.clone()))
            .collect()
    };
    concordia_studio::PluginOffer {
        id: desc.id.to_string(),
        roles: files(&desc.studio_roles),
        skills: files(&desc.studio_skills),
        tools: desc
            .methods
            .iter()
            .map(|m| m.name.replace('.', "_"))
            .collect(),
    }
}
