//! Prefabs for gameplay scripts (M21 21.41, ADR-0456): the play world's `PrefabSource`, so a
//! script spawns any imported prefab, scene or model by the path it was imported from (Unreal's
//! `SpawnActor` of a soft class path; Godot's `load("res://x.tscn").instantiate()`) or by its
//! project path. A `res://` path resolves through the asset registry (ADR-0451); documents are
//! read with a copy of the engine's component types taken at play start and kept for the session
//! (content is fixed during play, so a replay spawns the same).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use concordia_scene::{ComponentCatalog, PrefabDoc, PrefabSource, ReadOptions};

use crate::AssetRef;
use crate::db::prefab_doc_with;
use crate::lazy_db::LazyDb;
use crate::script_data::ScriptData;

const PREFAB_SUFFIX: &str = ".prefab.ron";
const SCENE_SUFFIX: &str = ".scene.ron";

/// Reads a project's prefabs, scenes and imported models for script spawns.
#[derive(Debug)]
pub struct ScriptPrefabs {
    root: PathBuf,
    data: Arc<ScriptData>,
    db: Arc<LazyDb>,
    types: ComponentCatalog,
    options: ReadOptions,
    read: Mutex<BTreeMap<String, Arc<PrefabDoc>>>,
}

impl ScriptPrefabs {
    /// A service over the project at `root`, resolving sources through `data`'s registry and
    /// models through `db`, reading components as `types` (with `options`' plugins).
    pub(crate) fn new(
        root: &Path,
        data: Arc<ScriptData>,
        db: Arc<LazyDb>,
        types: ComponentCatalog,
        options: ReadOptions,
    ) -> Self {
        Self {
            root: root.to_owned(),
            data,
            db,
            types,
            options,
            read: Mutex::new(BTreeMap::new()),
        }
    }

    /// Reads what `reference` names.
    fn load(&self, reference: &str) -> Result<PrefabDoc, String> {
        if let Ok(asset @ AssetRef::Asset { .. }) = reference.parse::<AssetRef>() {
            return self.model(&asset);
        }
        if reference.ends_with(PREFAB_SUFFIX) || reference.ends_with(SCENE_SUFFIX) {
            return self.document(reference);
        }
        let entry = self.data.spawnable(reference)?;
        match entry.class.as_str() {
            "Model" => {
                let path = PathBuf::from(&entry.path);
                let id = self
                    .db
                    .with(|db| Ok(db.id_at(&path)))?
                    .ok_or_else(|| format!("model {} has not been imported", entry.path))?;
                self.model(&AssetRef::Asset { id, sub: None })
            }
            _ => self.document(&entry.path),
        }
    }

    /// A `.prefab.ron` or `.scene.ron` file at project path `path`.
    fn document(&self, path: &str) -> Result<PrefabDoc, String> {
        concordia_command::check_document_path(path)?;
        let text = std::fs::read_to_string(self.root.join(path))
            .map_err(|e| format!("prefab {path}: {e}"))?;
        let fail = |e: concordia_scene::SceneError| format!("{path}: {e}");
        match path.ends_with(SCENE_SUFFIX) {
            true => PrefabDoc::from_scene(
                concordia_scene::read_scene_with(&text, &self.types, &self.options)
                    .map_err(fail)?,
            )
            .map_err(|e| format!("{path}: {e}")),
            false => {
                concordia_scene::read_prefab_with(&text, &self.types, &self.options).map_err(fail)
            }
        }
    }

    /// An imported model's prefab artifact.
    fn model(&self, asset: &AssetRef) -> Result<PrefabDoc, String> {
        let (kind, bytes) = self.db.with(|db| db.load_artifact(asset))?;
        prefab_doc_with(asset, kind, bytes, &self.types, &self.options).map_err(|e| e.to_string())
    }
}

impl PrefabSource for ScriptPrefabs {
    fn prefab(&self, reference: &str) -> Result<Arc<PrefabDoc>, String> {
        let reference = reference.trim();
        if reference.is_empty() {
            return Err("a prefab spawn needs a path".into());
        }
        if let Some(doc) = self.lock().get(reference) {
            return Ok(Arc::clone(doc));
        }
        let doc = Arc::new(self.load(reference)?);
        self.lock().insert(reference.to_owned(), Arc::clone(&doc));
        Ok(doc)
    }
}

impl ScriptPrefabs {
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Arc<PrefabDoc>>> {
        self.read.lock().unwrap_or_else(|p| p.into_inner())
    }
}
