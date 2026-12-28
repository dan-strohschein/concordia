//! The assets engine module: `asset.import` and `asset.list` (ADR-0046).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, Method, MethodInfo};
use concordia_command::{Actor, DocumentChange};
use concordia_core::id::{AssetId, SystemIdGen};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::db::{AssetDb, AssetInfo};
use crate::error::AssetError;
use crate::importer::Importer;

/// Adds the project's asset database, asset components and the `asset.*` methods.
#[derive(Clone)]
pub struct AssetsModule {
    root: PathBuf,
    importers: Vec<Arc<dyn Importer>>,
    setting_defaults: Vec<(String, serde_json::Value)>,
    gated: Vec<(Vec<&'static str>, String)>,
    watch: Option<WatchFactory>,
    /// A packaged game's assets: the database reads only these and never imports (M19).
    pack: Option<Arc<crate::PackSource>>,
}

/// Starts watching a project root for changed files (the app's, over `concordia-platform`).
pub type WatchFactory =
    Arc<dyn Fn(&Path) -> Result<Box<dyn crate::db::FileChanges>, String> + Send + Sync>;

/// How often an idle engine drains the watcher (the watcher debounces on its own).
const WATCH_POLL: std::time::Duration = std::time::Duration::from_millis(100);

impl std::fmt::Debug for AssetsModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.importers.iter().map(|i| i.name()).collect();
        f.debug_struct("AssetsModule")
            .field("root", &self.root)
            .field("importers", &names)
            .field("watched", &self.watch.is_some())
            .field("packaged", &self.pack.is_some())
            .finish()
    }
}

impl AssetsModule {
    /// A module for the project at `root` (the image importer is built in).
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            importers: Vec::new(),
            setting_defaults: Vec::new(),
            gated: Vec::new(),
            watch: None,
            pack: None,
        }
    }

    /// Reads every asset from `pack` (a packaged game, M19): the database and the play
    /// session's script services never import.
    pub fn with_pack(mut self, pack: Arc<crate::PackSource>) -> Self {
        self.pack = Some(pack);
        self
    }

    /// Adds an importer (e.g. glTF) to the module's database.
    pub fn with_importer(mut self, importer: Arc<dyn Importer>) -> Self {
        self.importers.push(importer);
        self
    }

    /// Watches the project with `watch` and re-imports what changes, without `asset.import`
    /// (`concordia run`, headless and MCP engines; tests leave it off).
    pub fn with_watch(mut self, watch: WatchFactory) -> Self {
        self.watch = Some(watch);
        self
    }

    /// Files `importers` would import name `module` (e.g. `[vfx]`) while it is off (see
    /// [`AssetDb::gate_extensions`]).
    pub fn with_gated_importers(mut self, module: &str, importers: &[Arc<dyn Importer>]) -> Self {
        let extensions = importers
            .iter()
            .flat_map(|i| i.extensions().iter().copied());
        self.gated.push((extensions.collect(), module.to_owned()));
        self
    }

    /// The project's value for import setting `key` (see [`AssetDb::set_setting_default`]).
    pub fn with_setting_default(mut self, key: &str, value: serde_json::Value) -> Self {
        self.setting_defaults.push((key.to_owned(), value));
        self
    }

    /// A database of the project with the module's importers, gates and setting defaults (not
    /// watched).
    pub fn open_db(&self) -> Result<AssetDb, AssetError> {
        let mut db = match &self.pack {
            Some(pack) => AssetDb::packed(&self.root, Arc::clone(pack))?,
            None => AssetDb::new(&self.root, Box::new(SystemIdGen))?,
        };
        self.importers
            .iter()
            .for_each(|i| db.register(Arc::clone(i)));
        for (extensions, module) in &self.gated {
            db.gate_extensions(extensions, module);
        }
        for (key, value) in &self.setting_defaults {
            db.set_setting_default(key, value.clone());
        }
        Ok(db)
    }
}

impl EngineModule for AssetsModule {
    fn name(&self) -> &'static str {
        "assets"
    }

    fn register_types(
        &self,
        registry: &mut concordia_reflect::TypeRegistry,
    ) -> Result<(), concordia_reflect::RegistryError> {
        crate::register_types(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        let mut methods = vec![
            MethodInfo::of::<AssetImport>(),
            MethodInfo::of::<AssetList>(),
            MethodInfo::of::<crate::meshlet_stats::AssetMeshletStats>(),
            MethodInfo::of::<crate::uv_stats::AssetUvStats>(),
            MethodInfo::of::<crate::unwrap_method::AssetUnwrap>(),
            MethodInfo::of::<crate::uv_layout::AssetUvLayout>(),
            MethodInfo::of::<crate::prefab_method::PrefabInstantiate>(),
            MethodInfo::of::<crate::files::ProjectFiles>(),
            MethodInfo::of::<crate::material_method::MaterialGet>(),
            MethodInfo::of::<crate::material_method::MaterialSet>(),
            MethodInfo::of::<crate::material_method::MaterialEdit>(),
            MethodInfo::of::<crate::material_method::MaterialListNodes>(),
        ];
        methods.extend(crate::transient::methods::methods());
        methods
    }

    /// Gives each play world an empty transient asset session (M21 21.8) and its scripts the
    /// imported textures' texels (M21 21.29) and the project's data documents (M21 21.34).
    fn start_play(
        &self,
        world: &mut concordia_terra::World,
    ) -> Result<concordia_api::PlaySetup, ApiError> {
        self.serve_play(world);
        Ok(concordia_api::PlaySetup::default())
    }

    /// As `start_play`, plus the project's prefabs, scenes and models for scripts to spawn
    /// (M21 21.41), read with the engine's component types.
    fn start_play_in(
        &self,
        engine: &mut Engine,
        world: &mut concordia_terra::World,
    ) -> Result<concordia_api::PlaySetup, ApiError> {
        let (db, data) = self.serve_play(world);
        let prefabs = crate::ScriptPrefabs::new(
            &self.root,
            data,
            db,
            concordia_scene::ComponentCatalog::of(engine.registry()),
            engine.scene_read_options(),
        );
        world.insert_resource(concordia_scene::PrefabLibrary(Some(Arc::new(prefabs))));
        Ok(concordia_api::PlaySetup::default())
    }

    /// Applies what script runs asked of the play world's transient assets (M21 21.9).
    fn after_sim(&self, engine: &mut Engine) {
        crate::transient::apply_queued_script_assets(engine);
    }

    /// Applies what scripts asked last (their end-play releases, M21 21.111), then drops the play
    /// world's transient assets, reporting those never released.
    fn stop_play(&self, engine: &mut Engine, world: &mut concordia_terra::World) {
        crate::transient::apply_script_assets_in(engine, world);
        if let Some(session) = world.remove_resource::<crate::transient::TransientSession>() {
            let leaks = crate::transient::report_leaks(&session.assets);
            engine.insert_state(crate::transient::LastLeaks(leaks));
        }
    }

    /// Re-imports watched changes and tells `file` subscribers which files changed (ADR-0384).
    fn poll(&self, engine: &mut Engine) {
        let Some(db) = engine.state_mut::<AssetDb>() else {
            return;
        };
        let (files, _) = db.poll_changed_files();
        if files.is_empty() {
            return;
        }
        let paths: Vec<String> = files
            .iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect();
        engine.publish_event(
            concordia_api::Topic::file,
            serde_json::json!({ "paths": paths }),
        );
    }

    /// Re-imports documents an edit, undo, redo or abort changed (and what depends on them),
    /// as the file watcher would, and tells `asset` subscribers.
    fn documents_changed(&self, engine: &mut Engine, changes: &[DocumentChange]) {
        let Some(db) = engine.state_mut::<AssetDb>() else {
            return;
        };
        let files: Vec<PathBuf> = changes.iter().map(|c| self.root.join(&c.path)).collect();
        let reimported: Vec<(String, AssetId)> = db
            .on_files_changed(&files)
            .into_iter()
            .filter_map(|id| Some((db.path_of(id)?.to_string_lossy().into_owned(), id)))
            .collect();
        for (path, id) in reimported {
            let actor = changes
                .iter()
                .find(|c| c.path == path)
                .or(changes.first())
                .map(|c| c.actor.to_string())
                .unwrap_or_default();
            publish_asset(engine, &path, id, &actor);
        }
    }

    fn poll_interval(&self) -> Option<std::time::Duration> {
        self.watch.as_ref().map(|_| WATCH_POLL)
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        match self.open_db() {
            Ok(mut db) => {
                if let Some(watch) = &self.watch {
                    match watch(&self.root) {
                        Ok(changes) => db.watch(changes),
                        Err(e) => {
                            tracing::warn!(target: "concordia::assets", error = %e, "file watching unavailable; re-import with asset.import")
                        }
                    }
                }
                Some(Box::new(db))
            }
            Err(e) => {
                tracing::error!(target: "concordia::assets", error = %e, "asset database unavailable");
                None
            }
        }
    }
}

pub(crate) fn db(engine: &mut Engine) -> Result<&mut AssetDb, ApiError> {
    engine.state_mut::<AssetDb>().ok_or_else(no_db)
}

/// The error when the asset database failed to load.
pub(crate) fn no_db() -> ApiError {
    ApiError::new(
        ApiErrorKind::Internal,
        "the asset database failed to load; see log.tail",
    )
}

/// Tells `asset` subscribers that a file was written or imported.
pub(crate) fn publish_asset(engine: &mut Engine, path: &str, id: AssetId, actor: &str) {
    engine.publish_event(
        concordia_api::Topic::asset,
        serde_json::json!({"path": path, "id": id, "actor": actor}),
    );
}

pub(crate) fn api_error(e: AssetError) -> ApiError {
    let kind = match e {
        AssetError::Path(_)
        | AssetError::NoImporter { .. }
        | AssetError::ModuleOff { .. }
        | AssetError::Io(_)
        | AssetError::Reference { .. }
        | AssetError::NotFound(_)
        | AssetError::NotPacked(_) => ApiErrorKind::InvalidParams,
        _ => ApiErrorKind::Internal,
    };
    ApiError::new(kind, e.to_string())
}

/// Import (or re-import) a source file under the project: writes its `.import.ron` sidecar and fills the derived-data cache. Idempotent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetImport;

/// `asset.import` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetImportParams {
    /// Project-relative source path, e.g. "textures/crate.png".
    pub path: String,
    /// Who is importing (attribution in the log).
    pub actor: Option<Actor>,
}

/// `asset.import` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetImportResult {
    /// Asset id (refer to it as "asset:<id>").
    pub id: AssetId,
    /// True if nothing changed since the last import.
    pub cached: bool,
    /// Sub-asset paths ("asset:<id>#<path>").
    pub sub_assets: Vec<String>,
    /// What the import generated (e.g. UV sets), one line each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Method for AssetImport {
    const NAME: &'static str = "asset.import";
    const MUTATES: bool = false;
    type Params = AssetImportParams;
    type Result = AssetImportResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AssetImportParams,
    ) -> Result<AssetImportResult, ApiError> {
        let report = db(engine)?.import(Path::new(&p.path)).map_err(api_error)?;
        let actor = ctx
            .actor
            .as_ref()
            .map_or_else(|| "none".into(), Actor::to_string);
        tracing::info!(target: "concordia::assets", actor, path = %p.path, id = %report.id, cached = report.cached, "asset imported");
        publish_asset(engine, &p.path, report.id, &actor);
        Ok(AssetImportResult {
            id: report.id,
            cached: report.cached,
            sub_assets: report.sub_assets.into_keys().collect(),
            notes: report.notes,
        })
    }
}

/// List every imported asset with its id, path, importer and sub-assets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetList;

/// `asset.list` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetListParams {}

/// `asset.list` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetListResult {
    /// Assets by id.
    pub assets: Vec<AssetInfo>,
}

impl Method for AssetList {
    const NAME: &'static str = "asset.list";
    const MUTATES: bool = false;
    type Params = AssetListParams;
    type Result = AssetListResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: AssetListParams,
    ) -> Result<AssetListResult, ApiError> {
        Ok(AssetListResult {
            assets: db(engine)?.list(),
        })
    }
}

impl AssetsModule {
    /// Starts a play world's transient session and serves scripts textures and data; returns
    /// the shared lazy database and data registry for the prefab library.
    fn serve_play(
        &self,
        world: &mut concordia_terra::World,
    ) -> (Arc<crate::lazy_db::LazyDb>, Arc<crate::ScriptData>) {
        world.insert_resource(crate::transient::TransientSession::default());
        let mut reader = self.clone();
        reader.watch = None;
        let db = Arc::new(crate::lazy_db::LazyDb::new(reader));
        world.insert_resource(crate::PlayAssetDb::new(Arc::clone(&db)));
        let data = crate::ScriptData::new(&self.root);
        let data = Arc::new(match &self.pack {
            Some(pack) => data.with_pack(Arc::clone(pack)),
            None => data,
        });
        crate::script_textures::serve(
            world,
            crate::script_textures::ScriptTextures::sharing(Arc::clone(&db)),
            Arc::clone(&data),
        );
        let (materials, mirror) = crate::ScriptMaterials::sharing(Arc::clone(&db));
        world.insert_resource(mirror);
        if let Some(services) = world.resource_mut::<concordia_script_protocol::QueryServices>() {
            services.materials = Some(Arc::new(materials));
        }
        crate::script_materials::publish_materials(world);
        (db, data)
    }
}
