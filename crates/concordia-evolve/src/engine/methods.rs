//! `plugin.list`, `plugin.enable`, `plugin.disable`, `plugin.reload` and `plugin.check`
//! (M6 6.5b, ADR-0143). There is deliberately no `plugin.approve` or `plugin.grant`: approval and
//! grants are human-only, through the CLI (ADR-0141).

use std::collections::BTreeMap;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, MethodInfo, WorldSel};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::check;
use super::host::{PluginSpec, ReloadCtx};
use super::state::{PROJECT_FILE, PluginsHandle, TOML, entry, project_error, section_of};
use crate::{PluginEntry, PluginId, PluginRow, read_manifest, with_plugin};

/// Every `plugin.*` method.
pub(crate) fn all() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<PluginList>(),
        MethodInfo::of::<PluginEnable>(),
        MethodInfo::of::<PluginDisable>(),
        MethodInfo::of::<PluginReload>(),
        MethodInfo::of::<PluginCheckMethod>(),
    ]
}

/// List the project's plugins (concordia.toml [plugins]): version, module kinds, whether each is enabled and loaded, its approval state and grants, and the methods, components and systems it provides. Approving and granting are human-only CLI steps (`concordia plugin approve|grant`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginList;

/// One plugin as `plugin.list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginStatus {
    /// The plugin id, e.g. "acme.hello".
    pub id: String,
    /// The locked version, else the manifest's.
    pub version: Option<String>,
    /// Its module kinds ("native", "wasm", "process").
    pub kinds: Vec<String>,
    /// Whether concordia.toml enables it.
    pub enabled: bool,
    /// Whether it is loaded in this engine now.
    pub loaded: bool,
    /// Approval of its native code: "approved", "needs_approval", "not_required" or "unknown".
    pub approval: String,
    /// Why approval is needed, when it is.
    pub reason: Option<String>,
    /// Granted capabilities by dotted name (WASM plugins).
    pub grants: BTreeMap<String, Value>,
    /// Why it failed to load, if it did.
    pub error: Option<String>,
    /// Engine API methods it serves (MCP tools with `.` → `_`).
    pub methods: Vec<String>,
    /// Component types it registers.
    pub components: Vec<String>,
    /// Systems it runs (from the next sim.play).
    pub systems: Vec<String>,
    /// Asset importers it adds.
    pub importers: Vec<String>,
    /// Gen content providers it adds.
    pub gen_providers: Vec<String>,
}

/// `plugin.list` params (none).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PluginListParams {}

/// `plugin.list` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginListResult {
    /// The plugins, sorted by id.
    pub plugins: Vec<PluginStatus>,
}

impl Method for PluginList {
    const NAME: &'static str = "plugin.list";
    const MUTATES: bool = false;
    type Params = PluginListParams;
    type Result = PluginListResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: PluginListParams,
    ) -> Result<PluginListResult, ApiError> {
        let handle = PluginsHandle::of(engine)?;
        let plugins = handle.lock();
        let project = plugins.project()?;
        let rows = project.list();
        let statuses = rows
            .into_iter()
            .map(|row| {
                let dir = project.plugin_dir(&row.source);
                let kinds = read_manifest(&dir)
                    .map(|m| {
                        m.modules
                            .iter()
                            .map(|d| d.kind.as_str().to_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                let desc = plugins.loaded.get(&row.id).map(|l| l.plugin.desc());
                let error = plugins.failed.get(&row.id).cloned();
                status(row, kinds, desc, error)
            })
            .collect();
        Ok(PluginListResult { plugins: statuses })
    }
}

/// One row of `plugin.list`.
fn status(
    row: PluginRow,
    kinds: Vec<String>,
    desc: Option<&concordia_evolve_api::PluginDesc>,
    error: Option<String>,
) -> PluginStatus {
    let names = |f: &dyn Fn(&concordia_evolve_api::PluginDesc) -> Vec<String>| {
        desc.map(f).unwrap_or_default()
    };
    let approval = serde_json::to_value(row.approval)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    PluginStatus {
        id: row.id.to_string(),
        version: row.version,
        kinds,
        enabled: row.enabled,
        loaded: desc.is_some(),
        approval,
        reason: row.reason.map(str::to_owned),
        grants: row
            .grants
            .into_iter()
            .map(|(k, v)| (k.to_owned(), serde_json::to_value(v).unwrap_or_default()))
            .collect(),
        error,
        methods: names(&|d| d.methods.iter().map(|m| m.name.clone()).collect()),
        components: names(&|d| d.module.components.iter().map(|t| t.name.clone()).collect()),
        systems: names(&|d| d.module.processors.iter().map(|p| p.name.clone()).collect()),
        importers: names(&|d| d.importers.iter().map(|i| i.name.clone()).collect()),
        gen_providers: names(&|d| d.gen_providers.iter().map(|g| g.id.clone()).collect()),
    }
}

/// Enable a plugin listed in concordia.toml [plugins], live: it loads now, its methods become tools at once (tools/list_changed), its components register, and its systems run from the next sim.play. Writes concordia.toml as one undoable edit (txn.undo disables it again). A native plugin must be approved first by a human (`concordia plugin approve <id>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginEnable;

/// `plugin.enable` / `plugin.disable` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PluginToggleParams {
    /// The plugin id, e.g. "acme.hello".
    pub id: String,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// `plugin.enable` / `plugin.disable` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginToggleResult {
    /// The plugin id.
    pub id: String,
    /// Whether concordia.toml now enables it.
    pub enabled: bool,
    /// Whether it is loaded now.
    pub loaded: bool,
    /// False when it already was in that state (nothing written).
    pub changed: bool,
    /// The methods it added (enable) or that were removed (disable).
    pub methods: Vec<String>,
}

impl Method for PluginEnable {
    const NAME: &'static str = "plugin.enable";
    const MUTATES: bool = true;
    type Params = PluginToggleParams;
    type Result = PluginToggleResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: PluginToggleParams,
    ) -> Result<PluginToggleResult, ApiError> {
        let id = plugin_id(&p.id)?;
        let handle = PluginsHandle::of(engine)?;
        let text = project_text(engine)?;
        let listed = entry(&section_of(&text)?, &id)?.clone();
        let loaded_now = {
            let mut plugins = handle.lock();
            let fresh = !plugins.loaded.contains_key(&id);
            if fresh {
                let project = plugins.project()?;
                plugins.load(engine, &project, &id)?;
            }
            fresh
        };
        let wrote = match listed.enabled {
            true => false,
            false => {
                let label = format!("plugin.enable {id}");
                let enabled = PluginEntry {
                    enabled: true,
                    ..listed
                };
                let written = with_plugin(&text, &id, &enabled)
                    .map_err(project_error)
                    .and_then(|new| engine.write_text(ctx, &label, PROJECT_FILE, TOML, &new));
                if let Err(e) = written {
                    if loaded_now {
                        handle.lock().unload(engine, &id);
                    }
                    return Err(e);
                }
                true
            }
        };
        let plugins = handle.lock();
        plugins.mark_inactive(engine);
        let methods = plugins
            .loaded
            .get(&id)
            .map(|l| {
                l.plugin
                    .desc()
                    .methods
                    .iter()
                    .map(|m| m.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        Ok(PluginToggleResult {
            id: id.to_string(),
            enabled: true,
            loaded: true,
            changed: wrote || loaded_now,
            methods,
        })
    }
}

/// Disable a plugin: its methods and tools go at once (tools/list_changed); components already in the open scene stay typed until the next scene.open, then load as read-only opaque components. Refused while a play world exists (sim.stop first). Writes concordia.toml as one undoable edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginDisable;

impl Method for PluginDisable {
    const NAME: &'static str = "plugin.disable";
    const MUTATES: bool = true;
    type Params = PluginToggleParams;
    type Result = PluginToggleResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: PluginToggleParams,
    ) -> Result<PluginToggleResult, ApiError> {
        let id = plugin_id(&p.id)?;
        let handle = PluginsHandle::of(engine)?;
        let text = project_text(engine)?;
        let listed = entry(&section_of(&text)?, &id)?.clone();
        refuse_during_play(engine, &id)?;
        let methods = handle
            .lock()
            .loaded
            .get(&id)
            .map(|l| {
                l.plugin
                    .desc()
                    .methods
                    .iter()
                    .map(|m| m.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let was_loaded = handle.lock().loaded.contains_key(&id);
        let mut changed = was_loaded;
        if listed.enabled {
            let label = format!("plugin.disable {id}");
            let disabled = PluginEntry {
                enabled: false,
                ..listed
            };
            let new = with_plugin(&text, &id, &disabled).map_err(project_error)?;
            engine.write_text(ctx, &label, PROJECT_FILE, TOML, &new)?;
            changed = true;
        }
        // The write's `documents_changed` reconciled: the plugin is unloaded and inactive (the
        // play guard above means nothing defers it).
        let loaded = handle.lock().loaded.contains_key(&id);
        debug_assert!(!loaded, "plugin.disable left {id} loaded");
        Ok(PluginToggleResult {
            id: id.to_string(),
            enabled: false,
            loaded,
            changed,
            methods,
        })
    }
}

/// Refuses while a play world exists, naming the entities in it that hold `id`'s components.
fn refuse_during_play(engine: &Engine, id: &PluginId) -> Result<(), ApiError> {
    let Ok(world) = engine.world(WorldSel::play) else {
        return Ok(());
    };
    let prefix = format!("{id}.");
    let entities: Vec<String> = world
        .entity_ids_sorted()
        .into_iter()
        .filter(|e| {
            let typed = world
                .component_names(*e)
                .is_some_and(|names| names.iter().any(|n| n.starts_with(&prefix)));
            let opaque = world
                .resource::<concordia_terra::OpaqueTable>()
                .and_then(|t| t.of(*e))
                .is_some_and(|m| m.keys().any(|n| n.starts_with(&prefix)));
            typed || opaque
        })
        .map(|e| e.to_string())
        .collect();
    Err(ApiError::new(
        ApiErrorKind::NotPermitted,
        format!(
            "plugin {id} can't be disabled while a play world exists ({} of its entities are in it: [{}])",
            entities.len(),
            entities.join(", ")
        ),
    )
    .with("plugin", json!(id.as_str()))
    .with("entities", json!(entities))
    .suggest(["sim.stop, then plugin.disable".to_owned()]))
}

/// Hot-reload a loaded plugin's current build: its systems take the new code from the next tick, its component values migrate (all or nothing), and changed methods re-register (tools/list_changed). A native plugin's new build must be approved first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginReload;

/// `plugin.reload` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PluginReloadParams {
    /// The plugin id.
    pub id: String,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// `plugin.reload` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginReloadResult {
    /// The plugin id.
    pub id: String,
    /// Its methods after the reload.
    pub methods: Vec<String>,
}

impl Method for PluginReload {
    const NAME: &'static str = "plugin.reload";
    const MUTATES: bool = true;
    type Params = PluginReloadParams;
    type Result = PluginReloadResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: PluginReloadParams,
    ) -> Result<PluginReloadResult, ApiError> {
        let id = plugin_id(&p.id)?;
        let handle = PluginsHandle::of(engine)?;
        let mut plugins = handle.lock();
        let project = plugins.project()?;
        let listed = entry(project.plugins(), &id)?;
        let dir = project.plugin_dir(&listed.source);
        let manifest = read_manifest(&dir).map_err(project_error)?;
        let root = plugins.root.clone();
        let owners = plugins.owners(&id);
        let loaded = plugins.loaded.get_mut(&id).ok_or_else(|| not_loaded(&id))?;
        let spec = PluginSpec {
            id: &id,
            dir: &dir,
            manifest: &manifest,
            lock: project.lock(),
            root: &root,
        };
        let methods = std::sync::Arc::clone(engine.methods());
        let (registry, play) = engine.registry_and_play_mut();
        let ctx = ReloadCtx {
            registry,
            play,
            methods: &methods,
        };
        let host = std::sync::Arc::clone(&loaded.host);
        let before = loaded.plugin.desc().clone();
        host.reload(loaded.plugin.as_mut(), &spec, ctx)?;
        super::extend::remove(engine, &before);
        super::extend::remove_in_process(engine, std::mem::take(&mut loaded.in_process));
        loaded.version = manifest.plugin.version.clone();
        loaded.in_process =
            super::state::forward(engine, loaded.plugin.as_ref(), &loaded.version, &owners)?;
        Ok(PluginReloadResult {
            id: id.to_string(),
            methods: loaded
                .plugin
                .desc()
                .methods
                .iter()
                .map(|m| m.name.clone())
                .collect(),
        })
    }
}

/// Check the project's plugins: manifests, licences, evolve.lock and approval, grants, resolution, tool definitions over the 2k-token budget, and missing plugins (opaque components in the open scene whose plugin isn't loaded, by plugin with entity counts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PluginCheckMethod;

/// `plugin.check` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PluginCheckParams {
    /// Check only this plugin (all when absent).
    pub id: Option<String>,
}

pub use check::{MissingPlugin, PluginCheckResult, PluginProblem};

impl Method for PluginCheckMethod {
    const NAME: &'static str = "plugin.check";
    const MUTATES: bool = false;
    type Params = PluginCheckParams;
    type Result = PluginCheckResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: PluginCheckParams,
    ) -> Result<PluginCheckResult, ApiError> {
        let only = p.id.as_deref().map(plugin_id).transpose()?;
        check::run(engine, only.as_ref())
    }
}

/// Parses a plugin id param (`InvalidParams` at `/id`).
fn plugin_id(text: &str) -> Result<PluginId, ApiError> {
    PluginId::new(text)
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()).at("/id"))
}

/// The current `concordia.toml` text.
fn project_text(engine: &Engine) -> Result<String, ApiError> {
    engine.read_text(PROJECT_FILE, TOML)?.ok_or_else(|| {
        ApiError::new(
            ApiErrorKind::SceneIo,
            "the project has no concordia.toml to enable plugins in",
        )
    })
}

fn not_loaded(id: &PluginId) -> ApiError {
    ApiError::new(
        ApiErrorKind::InvalidParams,
        format!("plugin {id} is not loaded"),
    )
    .at("/id")
    .suggest([format!("plugin.enable {{\"id\": \"{id}\"}}")])
}
