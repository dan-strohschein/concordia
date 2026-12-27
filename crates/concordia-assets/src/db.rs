//! The asset database: sidecars, imports through the DDC, loads, listing and hot reload.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use concordia_core::ddc::{Ddc, DdcKey};
use concordia_core::id::{AssetId, IdSource, TypedId};
use concordia_reflect::Reflect;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::AssetRef;
use crate::anim_graph_importer::AnimGraphImporter;
use crate::builtin::{Builtin, BuiltinAsset};
use crate::data::{MeshData, TextureData};
use crate::error::{AssetError, io};
use crate::image_importer::ImageImporter;
use crate::importer::{Artifact, AssetKind, ImportInput, Importer, SubIds, decode, encode};
use crate::key::{PLATFORM, artifact_key, import_key};
use crate::lut::LutData;
use crate::lut_importer::LutImporter;
use crate::material::Material;
use crate::material_importer::MaterialImporter;
use crate::pack_source::PackSource;
use crate::sidecar::Sidecar;
use crate::uv_provenance::UvProvenance;

/// What an import produced.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    /// The asset id (from the sidecar).
    pub id: AssetId,
    /// The DDC key of this import.
    pub key: DdcKey,
    /// True if the DDC already had the result.
    pub cached: bool,
    /// Sub-asset ids by path.
    pub sub_assets: BTreeMap<String, AssetId>,
    /// What the importer generated or decided, one line each (e.g. a generated UV set).
    pub notes: Vec<String>,
}

/// One known asset (for `asset.list` and pickers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetInfo {
    /// Asset id.
    pub id: AssetId,
    /// Project-relative source path.
    pub path: String,
    /// Importer name.
    pub importer: String,
    /// Sub-asset paths (refer to them as `asset:<id>#<path>`).
    pub sub_assets: Vec<String>,
}

/// The artifact list stored under an import's own key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ImportIndex {
    artifacts: Vec<(String, AssetKind)>,
    /// Every sub-path the importer gave an id, so a cache hit can name the same sub-assets.
    sub_paths: Vec<String>,
    /// The importer's notes (M15 15.2b).
    notes: Vec<String>,
    /// Generated UV sets by mesh sub-path (M15 15.2b).
    uv_provenance: BTreeMap<String, UvProvenance>,
}

/// Leads every encoded [`ImportIndex`]; bumped when its fields change, so an index written by
/// an older build is a cache miss (postcard isn't self-describing).
const INDEX_MAGIC: &[u8] = b"concordia-index-2";

impl ImportIndex {
    /// Postcard after [`INDEX_MAGIC`].
    fn encode(&self) -> Result<Vec<u8>, AssetError> {
        Ok([INDEX_MAGIC, &encode(self)?].concat())
    }

    /// The index in `bytes`, or `None` for another format (a miss: the import runs again).
    fn decode(bytes: &[u8]) -> Option<Self> {
        decode(bytes.strip_prefix(INDEX_MAGIC)?).ok()
    }
}

/// One import's outcome, before its sidecar and records are updated.
struct Built {
    key: DdcKey,
    cached: bool,
    sub_assets: BTreeMap<String, AssetId>,
    notes: Vec<String>,
    dependencies: Vec<AssetId>,
}

#[derive(Debug, Clone)]
struct Record {
    path: PathBuf,
    sidecar: Sidecar,
}

/// A project's assets.
pub struct AssetDb {
    root: PathBuf,
    ddc: Ddc,
    ids: Box<dyn IdSource + Send>,
    importers: Vec<Arc<dyn Importer>>,
    /// Extensions whose importers a disabled project module would bring, with that module.
    gated: Vec<(&'static str, String)>,
    records: BTreeMap<AssetId, Record>,
    generations: BTreeMap<AssetId, u64>,
    /// Each asset's import key as of its last import (sources are not re-hashed per load).
    keys: BTreeMap<AssetId, DdcKey>,
    /// Small artifacts already read, by asset and sub-asset.
    memory: ArtifactMemory,
    /// The project's values for import settings importers declare as `null`.
    setting_defaults: BTreeMap<String, serde_json::Value>,
    /// Meshes made at runtime from other derived data (`insert_derived_mesh`).
    derived_meshes: BTreeMap<AssetRef, MeshData>,
    /// The imported assets each asset's import read, as of its last import or check.
    dependencies: BTreeMap<AssetId, Vec<AssetId>>,
    /// Sources being imported, innermost last (a dependency cycle is refused, not followed).
    importing: Vec<PathBuf>,
    /// Bumped by every import attempt (see [`AssetDb::revision`]).
    revision: u64,
    /// Where reported file changes come from, when the project is watched.
    changes: Option<Box<dyn FileChanges>>,
    /// A packaged game's assets (M19): every load reads them, and nothing imports.
    pack: Option<Arc<PackSource>>,
}

/// Files that changed on disk since the last drain (absolute, or relative to the project root):
/// a file watcher, as the app provides one (`concordia-platform`'s, debounced).
pub trait FileChanges: Send {
    /// The changes since the last call (empty when none).
    fn drain(&mut self) -> Vec<PathBuf>;
}

/// The importer name a packaged asset's record carries (its sidecar didn't ship).
pub const PACKED_IMPORTER: &str = "packed";

/// How deep dependency keys are followed (a cycle stops here instead of recursing forever).
const MAX_DEPENDENCY_DEPTH: usize = 8;

/// An artifact's kind and bytes.
type KeptArtifact = (AssetKind, Arc<[u8]>);

/// Recently loaded artifacts kept in memory (small ones only, within a total budget).
#[derive(Default)]
struct ArtifactMemory {
    artifacts: BTreeMap<(AssetId, String), KeptArtifact>,
    bytes: usize,
}

impl ArtifactMemory {
    /// Largest artifact kept.
    const MAX_ARTIFACT: usize = 4 << 20;
    /// Total kept before the memory is emptied.
    const BUDGET: usize = 256 << 20;

    fn get(&self, id: AssetId, sub: &str) -> Option<(AssetKind, Vec<u8>)> {
        let (kind, bytes) = self.artifacts.get(&(id, sub.to_owned()))?;
        Some((*kind, bytes.to_vec()))
    }

    fn keep(&mut self, id: AssetId, sub: &str, kind: AssetKind, bytes: &[u8]) {
        if bytes.len() > Self::MAX_ARTIFACT {
            return;
        }
        if self.bytes + bytes.len() > Self::BUDGET {
            self.artifacts.clear();
            self.bytes = 0;
        }
        self.bytes += bytes.len();
        self.artifacts
            .insert((id, sub.to_owned()), (kind, Arc::from(bytes)));
    }

    fn forget(&mut self, id: AssetId) {
        let stale: Vec<_> = self
            .artifacts
            .keys()
            .filter(|(a, _)| *a == id)
            .cloned()
            .collect();
        for key in stale {
            if let Some((_, b)) = self.artifacts.remove(&key) {
                self.bytes -= b.len();
            }
        }
    }
}

impl std::fmt::Debug for AssetDb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssetDb")
            .field("root", &self.root)
            .field("assets", &self.records.len())
            .finish()
    }
}

impl AssetDb {
    /// The database of the project at `root` (DDC at `.concordia/ddc`), with the image, material,
    /// animation graph and `.cube` LUT importers, scanned.
    pub fn new(root: &Path, ids: Box<dyn IdSource + Send>) -> Result<Self, AssetError> {
        let mut db = Self {
            ids,
            importers: vec![
                Arc::new(ImageImporter),
                Arc::new(MaterialImporter::new()),
                Arc::new(AnimGraphImporter),
                Arc::new(LutImporter),
            ],
            ..Self::new_empty(root)
        };
        db.scan()?;
        Ok(db)
    }

    /// A packaged game's database (M19 19.3): its assets are `pack`'s, loads read only the pack,
    /// and every import is refused ([`AssetError::NotPacked`]). `root` holds the game's files.
    pub fn packed(root: &Path, pack: Arc<PackSource>) -> Result<Self, AssetError> {
        let mut db = Self::new_empty(root);
        db.pack = Some(pack);
        db.scan()?;
        Ok(db)
    }

    /// Whether this is a packaged game's database ([`AssetDb::packed`]).
    pub fn is_packaged(&self) -> bool {
        self.pack.is_some()
    }

    fn new_empty(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            ddc: Ddc::new(root.join(".concordia/ddc")),
            ids: Box::new(concordia_core::id::SystemIdGen),
            gated: Vec::new(),
            importers: Vec::new(),
            records: BTreeMap::new(),
            generations: BTreeMap::new(),
            keys: BTreeMap::new(),
            derived_meshes: BTreeMap::new(),
            memory: ArtifactMemory::default(),
            setting_defaults: BTreeMap::new(),
            dependencies: BTreeMap::new(),
            importing: Vec::new(),
            revision: 0,
            changes: None,
            pack: None,
        }
    }

    /// The records a package's asset index gives (its stand-in for the sidecars).
    fn packed_records(pack: &PackSource) -> BTreeMap<AssetId, Record> {
        pack.index()
            .assets
            .iter()
            .map(|(id, asset)| {
                let sidecar = Sidecar {
                    id: *id,
                    importer: PACKED_IMPORTER.to_owned(),
                    importer_version: 0,
                    settings: serde_json::Value::Null,
                    sub_assets: asset.sub_assets.clone(),
                    provenance: None,
                };
                let path = PathBuf::from(&asset.path);
                (*id, Record { path, sidecar })
            })
            .collect()
    }

    /// Sets the project's value for import setting `key`, used wherever an importer declares the
    /// key as `null` and the sidecar leaves it `null` (e.g. `emissive_reference_ev100`).
    pub fn set_setting_default(&mut self, key: &str, value: serde_json::Value) {
        self.setting_defaults.insert(key.to_owned(), value);
    }

    /// `sidecar`'s settings with every key the importer declares as `null` (and the sidecar leaves
    /// `null` or absent) taken from the project's defaults: what the importer sees and what the
    /// cache key covers, so a changed default re-imports.
    fn effective_settings(
        &self,
        importer: &dyn Importer,
        settings: &serde_json::Value,
    ) -> serde_json::Value {
        let mut out = settings.clone();
        let (serde_json::Value::Object(declared), Some(map)) =
            (importer.default_settings(), out.as_object_mut())
        else {
            return out;
        };
        for (key, value) in declared {
            let unset = map.get(&key).is_none_or(serde_json::Value::is_null);
            if value.is_null()
                && unset
                && let Some(default) = self.setting_defaults.get(&key)
            {
                map.insert(key, default.clone());
            }
        }
        out
    }

    /// Names `module` (e.g. `[vfx]`) as what imports `extensions` while it is off, so a file of
    /// one is refused with the module to enable rather than "no importer".
    pub fn gate_extensions(&mut self, extensions: &[&'static str], module: &str) {
        self.gated
            .extend(extensions.iter().map(|e| (*e, module.to_owned())));
    }

    /// Adds an importer (later registrations win for shared extensions).
    pub fn register(&mut self, importer: Arc<dyn Importer>) {
        self.importers.insert(0, importer);
    }

    /// Removes the importer named `name` (a disabled plugin's); false if none was registered.
    pub fn unregister(&mut self, name: &str) -> bool {
        let before = self.importers.len();
        self.importers.retain(|i| i.name() != name);
        self.importers.len() != before
    }

    /// Removes this importer instance (a linked plugin's), leaving any it shadowed; false if it
    /// isn't registered.
    pub fn unregister_instance(&mut self, importer: &Arc<dyn Importer>) -> bool {
        let before = self.importers.len();
        self.importers.retain(|i| !Arc::ptr_eq(i, importer));
        self.importers.len() != before
    }

    /// The registered importers, the one that wins for a shared extension first.
    pub fn importers(&self) -> &[Arc<dyn Importer>] {
        &self.importers
    }

    /// Rebuilds the id → path index from every sidecar in the project.
    pub fn scan(&mut self) -> Result<(), AssetError> {
        if let Some(pack) = &self.pack {
            self.records = Self::packed_records(pack);
            return Ok(());
        }
        self.records.clear();
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            let entries = std::fs::read_dir(&dir).map_err(|e| io(&dir, e))?;
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    if !matches!(
                        name.as_str(),
                        ".concordia" | "target" | ".git" | "node_modules"
                    ) {
                        stack.push(path);
                    }
                } else if let Some(source) = name.strip_suffix(".import.ron") {
                    let sidecar = Sidecar::read(&path)?;
                    let rel = path.parent().unwrap_or(&self.root).join(source);
                    let rel = rel.strip_prefix(&self.root).unwrap_or(&rel).to_path_buf();
                    self.records
                        .insert(sidecar.id, Record { path: rel, sidecar });
                }
            }
        }
        Ok(())
    }

    /// Imports `path` (project-relative): creates or updates its sidecar and fills the DDC.
    /// The assets it depends on ([`Importer::dependencies`]) are re-imported first when their
    /// sources changed.
    pub fn import(&mut self, path: &Path) -> Result<ImportReport, AssetError> {
        self.revision += 1;
        let rel = relative(path)?;
        self.refuse_packaged(&rel)?;
        if self.importing.contains(&rel) {
            return Err(AssetError::Import {
                path: rel,
                reason: "it depends on itself".into(),
            });
        }
        self.importing.push(rel.clone());
        let report = self.import_at(rel, false);
        self.importing.pop();
        report
    }

    /// Imports `rel` again even when the DDC holds its key (a cached artifact that no longer
    /// decodes), overwriting the stored artifacts.
    fn reimport(&mut self, rel: &Path) -> Result<ImportReport, AssetError> {
        self.revision += 1;
        self.refuse_packaged(rel)?;
        self.importing.push(rel.to_path_buf());
        let report = self.import_at(rel.to_path_buf(), true);
        self.importing.pop();
        report
    }

    /// A packaged game never imports: `rel` is named as missing from the package.
    fn refuse_packaged(&self, rel: &Path) -> Result<(), AssetError> {
        match self.pack {
            Some(_) => Err(AssetError::NotPacked(
                rel.to_string_lossy().replace('\\', "/"),
            )),
            None => Ok(()),
        }
    }

    fn import_at(&mut self, rel: PathBuf, force: bool) -> Result<ImportReport, AssetError> {
        let abs = self.root.join(&rel);
        let bytes = std::fs::read(&abs).map_err(|e| io(&abs, e))?;
        let importer = self.importer_for(&rel)?;
        let sidecar_path = Sidecar::path_for(&abs);
        let mut sidecar = match sidecar_path.exists() {
            true => Sidecar::read(&sidecar_path)?,
            false => self.new_sidecar(importer.as_ref())?,
        };
        let built = self.build(importer.as_ref(), &rel, &bytes, &sidecar, force)?;
        sidecar.sub_assets = built.sub_assets;
        self.dependencies.insert(sidecar.id, built.dependencies);
        sidecar.write(&sidecar_path)?;
        let report = ImportReport {
            id: sidecar.id,
            key: built.key,
            cached: built.cached,
            sub_assets: sidecar.sub_assets.clone(),
            notes: built.notes,
        };
        if let Some(previous) = self.keys.insert(sidecar.id, report.key)
            && previous != report.key
        {
            *self.generations.entry(sidecar.id).or_default() += 1;
        }
        self.memory.forget(sidecar.id);
        self.records
            .insert(sidecar.id, Record { path: rel, sidecar });
        Ok(report)
    }

    /// Imports `rel` as `sidecar` describes into the DDC, or finds it there.
    fn build(
        &mut self,
        importer: &dyn Importer,
        rel: &Path,
        bytes: &[u8],
        sidecar: &Sidecar,
        force: bool,
    ) -> Result<Built, AssetError> {
        let dependencies = self.import_dependencies(importer, rel, bytes);
        let key = import_key(
            importer.name(),
            importer.version(),
            &importer.output_format(),
            PLATFORM,
            &self.effective_settings(importer, &sidecar.settings),
            &self.keyed_bytes(importer, (rel, sidecar.id), bytes, 0)?,
        );
        // An index this build can't read (an older format) is a miss: the import runs again.
        let index = match force {
            true => None,
            false => self
                .ddc
                .get(&key)
                .map_err(|e| AssetError::Io(e.to_string()))?
                .and_then(|bytes| ImportIndex::decode(&bytes)),
        };
        let cached = index.is_some();
        let (sub_assets, notes) = match index {
            Some(index) => (cached_sub_ids(sidecar, &index), index.notes),
            None => self.run(importer, rel, bytes, sidecar, &key, &dependencies)?,
        };
        Ok(Built {
            key,
            cached,
            sub_assets,
            notes,
            dependencies: dependencies.keys().filter_map(asset_id).collect(),
        })
    }

    /// Imports asset `id` as it would be with import `settings`, into the DDC only: its sidecar,
    /// records and loaded artifacts stay as they are. A settings edit is checked with it before
    /// it is written, and the re-import after the edit is then a cache hit (`asset.unwrap`).
    pub fn import_with_settings(
        &mut self,
        id: AssetId,
        settings: &serde_json::Value,
    ) -> Result<(), AssetError> {
        let record = self
            .records
            .get(&id)
            .cloned()
            .ok_or_else(|| AssetError::NotFound(format!("asset:{id}")))?;
        let abs = self.root.join(&record.path);
        let bytes = std::fs::read(&abs).map_err(|e| io(&abs, e))?;
        let importer = self.importer_for(&record.path)?;
        let sidecar = Sidecar {
            settings: settings.clone(),
            ..record.sidecar
        };
        self.importing.push(record.path.clone());
        let built = self.build(importer.as_ref(), &record.path, &bytes, &sidecar, false);
        self.importing.pop();
        built.map(drop)
    }

    fn new_sidecar(&mut self, importer: &dyn Importer) -> Result<Sidecar, AssetError> {
        let uuid = self
            .ids
            .next_uuid()
            .map_err(|e| AssetError::Io(e.to_string()))?;
        let id = AssetId::try_from_uuid(uuid).map_err(|e| AssetError::Io(e.to_string()))?;
        Ok(fresh_sidecar(importer, id))
    }

    /// A new sidecar for `rel` with asset id `id` and its importer's default settings (e.g. for
    /// an import that assigns deterministic ids).
    pub fn sidecar_for(&self, rel: &Path, id: AssetId) -> Result<Sidecar, AssetError> {
        Ok(fresh_sidecar(self.importer_for(rel)?.as_ref(), id))
    }

    /// Runs the importer and stores its artifacts plus their index; returns the sub-asset ids
    /// and the importer's notes.
    fn run(
        &self,
        importer: &dyn Importer,
        rel: &Path,
        bytes: &[u8],
        sidecar: &Sidecar,
        key: &DdcKey,
        dependencies: &BTreeMap<AssetRef, Artifact>,
    ) -> Result<(BTreeMap<String, AssetId>, Vec<String>), AssetError> {
        let root = &self.root;
        let read_relative = move |name: &str| -> Result<Vec<u8>, AssetError> {
            let file = root.join(companion_path(rel, name)?);
            std::fs::read(&file).map_err(|e| io(&file, e))
        };
        let mut sub_ids = SubIds::new(sidecar.id, sidecar.sub_assets.clone());
        let output = importer.import(ImportInput {
            path: rel,
            bytes,
            settings: &self.effective_settings(importer, &sidecar.settings),
            read_relative: &read_relative,
            sub_ids: &mut sub_ids,
            derived: &self.ddc,
            jobs: crate::importer::import_jobs()?,
            dependencies,
        })?;
        let ddc_err = |e: concordia_core::ddc::DdcError| AssetError::Io(e.to_string());
        for (sub, artifact) in &output.artifacts {
            self.ddc
                .put(&artifact_key(key, sub), &artifact.bytes)
                .map_err(ddc_err)?;
        }
        let sub_ids = sub_ids.into_map();
        let index = ImportIndex {
            artifacts: output
                .artifacts
                .iter()
                .map(|(s, a)| (s.clone(), a.kind))
                .collect(),
            sub_paths: sub_ids.keys().cloned().collect(),
            notes: output.notes,
            uv_provenance: output.uv_provenance,
        };
        self.ddc.put(key, &index.encode()?).map_err(ddc_err)?;
        tracing::debug!(target: "concordia::assets", path = %rel.display(), artifacts = index.artifacts.len(), "imported");
        Ok((sub_ids, index.notes))
    }

    /// The importer that would import `rel` (by extension), if any.
    pub fn importer_name(&self, rel: &Path) -> Option<&'static str> {
        self.importer_for(rel).ok().map(|i| i.name())
    }

    /// The importer claiming `rel`'s name suffix (`png`, `material.ron`, ...).
    fn importer_for(&self, rel: &Path) -> Result<Arc<dyn Importer>, AssetError> {
        let name = rel
            .file_name()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let extension = rel
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        self.importers
            .iter()
            .find(|i| {
                i.extensions()
                    .iter()
                    .any(|e| name.ends_with(&format!(".{e}")))
            })
            .cloned()
            .ok_or_else(|| {
                let gate = self
                    .gated
                    .iter()
                    .find(|(e, _)| name.ends_with(&format!(".{e}")));
                if let Some((ext, module)) = gate {
                    return AssetError::ModuleOff {
                        path: rel.to_path_buf(),
                        extension: (*ext).to_owned(),
                        module: module.clone(),
                    };
                }
                let known: Vec<&str> = self
                    .importers
                    .iter()
                    .flat_map(|i| i.extensions().iter().copied())
                    .collect();
                AssetError::NoImporter {
                    path: rel.to_path_buf(),
                    extension,
                    known: known.join(", "),
                }
            })
    }

    /// The artifact a reference names, re-importing if the DDC lacks it.
    pub fn load_artifact(
        &mut self,
        reference: &AssetRef,
    ) -> Result<(AssetKind, Vec<u8>), AssetError> {
        let AssetRef::Asset { id, sub } = reference else {
            return Err(AssetError::NotFound(format!(
                "{reference} is built-in; use Builtin::of"
            )));
        };
        let record = self
            .records
            .get(id)
            .ok_or_else(|| AssetError::NotFound(reference.to_string()))?
            .clone();
        let sub = sub.clone().unwrap_or_default();
        if let Some(hit) = self.memory.get(*id, &sub) {
            return Ok(hit);
        }
        if let Some(pack) = &self.pack {
            let (kind, bytes) = pack.load_artifact(reference)?;
            self.memory.keep(*id, &sub, kind, &bytes);
            return Ok((kind, bytes));
        }
        for attempt in 0..2 {
            let report = match (attempt, self.keys.get(id)) {
                (0, Some(key)) => *key,
                (0, None) => {
                    let key = self.key_of(&record, 0)?;
                    self.keys.insert(*id, key);
                    key
                }
                _ => self.import(&record.path)?.key,
            };
            let index: Option<ImportIndex> = self
                .ddc
                .get(&report)
                .ok()
                .flatten()
                .and_then(|b| ImportIndex::decode(&b));
            let kind = index
                .as_ref()
                .and_then(|i| i.artifacts.iter().find(|(s, _)| *s == sub).map(|(_, k)| *k));
            let bytes = self.ddc.get(&artifact_key(&report, &sub)).ok().flatten();
            if let (Some(kind), Some(bytes)) = (kind, bytes) {
                self.memory.keep(*id, &sub, kind, &bytes);
                return Ok((kind, bytes));
            }
            if attempt == 0 && index.is_some() && kind.is_none() {
                return Err(AssetError::NotFound(reference.to_string()));
            }
        }
        Err(AssetError::NotFound(reference.to_string()))
    }

    /// The UV sets an import generated for the mesh sub-asset `reference` names (`None`: its
    /// UVs came from the source), re-importing if the DDC lacks it.
    pub fn uv_provenance(
        &mut self,
        reference: &AssetRef,
    ) -> Result<Option<UvProvenance>, AssetError> {
        self.load_artifact(reference)?;
        let AssetRef::Asset { id, sub } = reference else {
            return Ok(None);
        };
        if self.pack.is_some() {
            return Ok(None);
        }
        let index = self
            .keys
            .get(id)
            .and_then(|key| self.ddc.get(key).ok().flatten())
            .and_then(|bytes| ImportIndex::decode(&bytes))
            .ok_or_else(|| AssetError::NotFound(reference.to_string()))?;
        Ok(index
            .uv_provenance
            .get(sub.as_deref().unwrap_or_default())
            .cloned())
    }

    /// Every artifact asset `id`'s import writes, as (sub-path, kind), sorted by sub-path (the
    /// main artifact's is empty). Imports it first when its source changed (the cook, M19 19.3).
    pub fn artifact_list(&mut self, id: AssetId) -> Result<Vec<(String, AssetKind)>, AssetError> {
        if let Some(pack) = &self.pack {
            let asset = pack
                .index()
                .assets
                .get(&id)
                .ok_or_else(|| AssetError::NotPacked(format!("asset:{id}")))?;
            return Ok(asset
                .artifacts
                .iter()
                .map(|(s, k)| (s.clone(), *k))
                .collect());
        }
        let path = self
            .records
            .get(&id)
            .ok_or_else(|| AssetError::NotFound(format!("asset:{id}")))?
            .path
            .clone();
        let key = self.import(&path)?.key;
        let index = self
            .ddc
            .get(&key)
            .map_err(|e| AssetError::Io(e.to_string()))?
            .and_then(|bytes| ImportIndex::decode(&bytes))
            .ok_or_else(|| AssetError::NotFound(format!("asset:{id}: no import index")))?;
        let mut artifacts = index.artifacts;
        artifacts.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(artifacts)
    }

    fn key_of(&self, record: &Record, depth: usize) -> Result<DdcKey, AssetError> {
        let abs = self.root.join(&record.path);
        let bytes = std::fs::read(&abs).map_err(|e| io(&abs, e))?;
        let importer = self.importer_for(&record.path)?;
        Ok(import_key(
            importer.name(),
            importer.version(),
            &importer.output_format(),
            PLATFORM,
            &self.effective_settings(importer.as_ref(), &record.sidecar.settings),
            &self.keyed_bytes(
                importer.as_ref(),
                (&record.path, record.sidecar.id),
                &bytes,
                depth,
            )?,
        ))
    }

    /// The import key asset `id`'s files give now (its source, companions, settings and the
    /// sources of what it depends on), whether or not it has been re-imported since they changed.
    pub fn source_key(&self, id: AssetId) -> Result<DdcKey, AssetError> {
        let record = self
            .records
            .get(&id)
            .ok_or_else(|| AssetError::NotFound(format!("asset:{id}")))?;
        self.key_of(record, 0)
    }

    /// Bumped by every import attempt, successful or not (an import, a re-import a load needed,
    /// a reported file change): when it hasn't moved, no source was looked at again.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Re-imports the dependencies of `rel` whose sources changed and returns their main
    /// artifacts (one that fails to import or load is left out, and the importer reports it).
    fn import_dependencies(
        &mut self,
        importer: &dyn Importer,
        rel: &Path,
        bytes: &[u8],
    ) -> BTreeMap<AssetRef, Artifact> {
        let mut out = BTreeMap::new();
        for reference in importer.dependencies(rel, bytes) {
            let Some(record) = asset_id(&reference)
                .and_then(|id| self.records.get(&id))
                .cloned()
            else {
                continue;
            };
            let id = record.sidecar.id;
            let stale = self.key_of(&record, 0).ok() != self.keys.get(&id).copied();
            if stale && let Err(e) = self.import(&record.path) {
                tracing::debug!(target: "concordia::assets", path = %record.path.display(), error = %e, "dependency failed to import");
                continue;
            }
            match self.load_artifact(&reference) {
                Ok((kind, bytes)) => {
                    out.insert(reference, Artifact { kind, bytes });
                }
                Err(e) => {
                    tracing::debug!(target: "concordia::assets", reference = %reference, error = %e, "dependency failed to load");
                }
            }
        }
        out
    }

    /// The imported assets `id`'s import reads: as of its last import, or read from its source.
    fn dependency_ids(&mut self, id: AssetId) -> Vec<AssetId> {
        if let Some(known) = self.dependencies.get(&id) {
            return known.clone();
        }
        let Some(record) = self.records.get(&id) else {
            return Vec::new();
        };
        let found = match (
            self.importer_for(&record.path),
            std::fs::read(self.root.join(&record.path)),
        ) {
            (Ok(importer), Ok(bytes)) => importer
                .dependencies(&record.path, &bytes)
                .iter()
                .filter_map(asset_id)
                .collect(),
            _ => Vec::new(),
        };
        self.dependencies.insert(id, found.clone());
        found
    }

    /// What the import key hashes: the source alone, or with companions or dependencies the
    /// source's length, its bytes, each companion's name and length and bytes (a marker when it
    /// is missing), then each dependency's reference and current source key (a marker when it
    /// isn't imported).
    fn keyed_bytes(
        &self,
        importer: &dyn Importer,
        (rel, id): (&Path, AssetId),
        bytes: &[u8],
        depth: usize,
    ) -> Result<Vec<u8>, AssetError> {
        let companions =
            importer.all_companions(rel, bytes, &|name| self.read_companion(rel, name));
        let dependencies = importer.dependencies(rel, bytes);
        let identity = importer
            .keys_on_identity()
            .then(|| format!("{}#{id}", rel.to_string_lossy()));
        if companions.is_empty() && dependencies.is_empty() && identity.is_none() {
            return Ok(bytes.to_vec());
        }
        let mut keyed = (bytes.len() as u64).to_le_bytes().to_vec();
        keyed.extend_from_slice(bytes);
        if let Some(identity) = identity {
            keyed.extend_from_slice(&(identity.len() as u64).to_le_bytes());
            keyed.extend_from_slice(identity.as_bytes());
        }
        for name in companions {
            let file = self.root.join(companion_path(rel, &name)?);
            keyed.extend_from_slice(&(name.len() as u64).to_le_bytes());
            keyed.extend_from_slice(name.as_bytes());
            match std::fs::read(&file) {
                Ok(companion) => {
                    keyed.extend_from_slice(&(companion.len() as u64).to_le_bytes());
                    keyed.extend_from_slice(&companion);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    keyed.extend_from_slice(&u64::MAX.to_le_bytes());
                }
                Err(e) => return Err(io(&file, e)),
            }
        }
        for reference in dependencies {
            let name = reference.to_string();
            keyed.extend_from_slice(&(name.len() as u64).to_le_bytes());
            keyed.extend_from_slice(name.as_bytes());
            match self.dependency_key(&reference, depth + 1) {
                Some(key) => keyed.extend_from_slice(key.to_string().as_bytes()),
                None => keyed.extend_from_slice(&u64::MAX.to_le_bytes()),
            }
        }
        Ok(keyed)
    }

    /// A dependency's current source key, or `None` when it isn't imported (or too deep).
    fn dependency_key(&self, reference: &AssetRef, depth: usize) -> Option<DdcKey> {
        let record = asset_id(reference).and_then(|id| self.records.get(&id))?;
        (depth <= MAX_DEPENDENCY_DEPTH)
            .then(|| self.key_of(record, depth).ok())
            .flatten()
    }

    fn load_as<T: DeserializeOwned>(
        &mut self,
        reference: &AssetRef,
        want: AssetKind,
    ) -> Result<T, AssetError> {
        self.load_decoded(reference, want, |bytes| {
            postcard::from_bytes(&bytes)
                .map_err(|e| AssetError::Decode(format!("{reference}: {e}")))
        })
    }

    /// `reference`'s artifact of kind `want`, decoded. One that fails to decode (written by a
    /// build whose output format the key didn't cover) is a miss: its asset is imported again
    /// once, with a warning, and the fresh artifact decoded (ADR-0545).
    fn load_decoded<T>(
        &mut self,
        reference: &AssetRef,
        want: AssetKind,
        decode: impl Fn(Vec<u8>) -> Result<T, AssetError>,
    ) -> Result<T, AssetError> {
        let (kind, bytes) = self.load_artifact(reference)?;
        if kind != want {
            return Err(AssetError::Decode(format!(
                "{reference} is a {kind:?}, not a {want:?}"
            )));
        }
        let stale = match decode(bytes) {
            Err(AssetError::Decode(why)) => why,
            done => return done,
        };
        let Some(path) = asset_id(reference)
            .and_then(|id| self.records.get(&id))
            .map(|r| r.path.clone())
        else {
            return Err(AssetError::Decode(stale));
        };
        tracing::warn!(target: "concordia::assets", path = %path.display(), %stale, "a cached artifact no longer decodes; importing it again");
        self.reimport(&path)?;
        let (_, bytes) = self.load_artifact(reference)?;
        decode(bytes)
    }

    /// A texture (imported or built-in).
    pub fn load_texture(&mut self, reference: &AssetRef) -> Result<TextureData, AssetError> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Texture(t)) => Ok(t),
            Some(_) => Err(AssetError::Decode(format!("{reference} is not a texture"))),
            None => self.load_as(reference, AssetKind::Texture),
        }
    }

    /// A mesh (imported or built-in).
    pub fn load_mesh(&mut self, reference: &AssetRef) -> Result<MeshData, AssetError> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Mesh(m)) => Ok(m),
            Some(_) => Err(AssetError::Decode(format!("{reference} is not a mesh"))),
            None => match self.derived_meshes.get(reference) {
                Some(mesh) => Ok(mesh.clone()),
                None => self.load_as(reference, AssetKind::Mesh),
            },
        }
    }

    /// Holds `mesh` under `reference`, a mesh made at runtime from other derived data.
    /// It must be valid and may not shadow a built-in; content-keyed references stay valid, since
    /// the renderer never re-sends a reference it holds.
    pub fn insert_derived_mesh(
        &mut self,
        reference: AssetRef,
        mesh: MeshData,
    ) -> Result<(), AssetError> {
        if matches!(reference, AssetRef::Builtin { .. }) {
            return Err(AssetError::Decode(format!(
                "{reference} is a built-in reference; a derived mesh needs its own"
            )));
        }
        mesh.validate()?;
        self.derived_meshes.insert(reference, mesh);
        Ok(())
    }

    /// A 3D colour LUT (imported or built-in), validated.
    pub fn load_lut(&mut self, reference: &AssetRef) -> Result<LutData, AssetError> {
        let lut: LutData = match Builtin::of(reference) {
            Some(BuiltinAsset::Lut(lut)) => return Ok(lut),
            Some(_) => return Err(AssetError::Decode(format!("{reference} is not a LUT"))),
            None => self.load_as(reference, AssetKind::Lut)?,
        };
        lut.validate()
            .map_err(|e| AssetError::Decode(format!("{reference}: {e}")))?;
        Ok(lut)
    }

    /// A material (imported or built-in).
    pub fn load_material(&mut self, reference: &AssetRef) -> Result<Material, AssetError> {
        match Builtin::of(reference) {
            Some(BuiltinAsset::Material(m)) => Ok(m),
            Some(_) => Err(AssetError::Decode(format!("{reference} is not a material"))),
            None => self.load_as(reference, AssetKind::Material),
        }
    }

    /// The prefab document an imported model's main artifact holds, read with `registry`'s types.
    pub fn load_prefab_doc(
        &mut self,
        reference: &AssetRef,
        registry: &concordia_reflect::TypeRegistry,
    ) -> Result<concordia_scene::PrefabDoc, AssetError> {
        self.load_decoded(reference, AssetKind::Prefab, |bytes| {
            prefab_doc(reference, AssetKind::Prefab, bytes, registry)
        })
    }

    /// Any postcard-encoded artifact of the expected kind (skins, clips, lights, cameras).
    pub fn load<T: DeserializeOwned>(
        &mut self,
        reference: &AssetRef,
        kind: AssetKind,
    ) -> Result<T, AssetError> {
        self.load_as(reference, kind)
    }

    /// The id of the asset whose source is `rel` (project-relative), if it has been imported.
    pub fn id_at(&self, rel: &Path) -> Option<AssetId> {
        self.records
            .iter()
            .find(|(_, r)| r.path == rel)
            .map(|(id, _)| *id)
    }

    /// Where an asset's source lives (project-relative).
    pub fn path_of(&self, id: AssetId) -> Option<&Path> {
        self.records.get(&id).map(|r| r.path.as_path())
    }

    /// Bumped each time an import finds the asset's content (source or settings) changed.
    pub fn generation(&self, id: AssetId) -> u64 {
        self.generations.get(&id).copied().unwrap_or(0)
    }

    /// Re-imports assets whose source, sidecar or a companion changed, then the assets depending
    /// on them, round by round; returns the ids re-imported, in that order (failures are logged
    /// and skipped, and the last good artifacts stay).
    pub fn on_files_changed(&mut self, changed: &[PathBuf]) -> Vec<AssetId> {
        let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let changed: Vec<PathBuf> = changed.iter().map(|p| canonical(p)).collect();
        let mut round: Vec<AssetId> = self
            .records
            .iter()
            .filter(|(_, r)| {
                self.source_files(r)
                    .iter()
                    .any(|f| changed.contains(&canonical(f)))
            })
            .map(|(id, _)| *id)
            .collect();
        let mut attempted = BTreeSet::new();
        let mut reloaded = Vec::new();
        while !round.is_empty() {
            for &id in &round {
                attempted.insert(id);
                let Some(path) = self.records.get(&id).map(|r| r.path.clone()) else {
                    continue;
                };
                match self.import(&path) {
                    Ok(_) => reloaded.push(id),
                    Err(e) => {
                        tracing::warn!(target: "concordia::assets", path = %path.display(), error = %e, "re-import failed")
                    }
                }
            }
            let ids: Vec<AssetId> = self.records.keys().copied().collect();
            round = ids
                .into_iter()
                .filter(|id| !attempted.contains(id))
                .filter(|&id| self.dependency_ids(id).iter().any(|d| round.contains(d)))
                .collect();
        }
        reloaded
    }

    /// Reports changed files from `changes` from now on ([`AssetDb::poll_changes`]).
    pub fn watch(&mut self, changes: Box<dyn FileChanges>) {
        self.changes = Some(changes);
    }

    /// Whether changes are being watched.
    pub fn is_watched(&self) -> bool {
        self.changes.is_some()
    }

    /// Re-imports what the watched files' changes touch ([`AssetDb::on_files_changed`]);
    /// nothing without a watch or a change.
    pub fn poll_changes(&mut self) -> Vec<AssetId> {
        self.poll_changed_files().1
    }

    /// Like [`AssetDb::poll_changes`], and also the changed files, relative to the project root.
    pub fn poll_changed_files(&mut self) -> (Vec<PathBuf>, Vec<AssetId>) {
        let Some(changes) = self.changes.as_mut() else {
            return (Vec::new(), Vec::new());
        };
        let changed: Vec<PathBuf> = changes
            .drain()
            .into_iter()
            .map(|p| match p.is_absolute() {
                true => p,
                false => self.root.join(p),
            })
            .collect();
        if changed.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let reloaded = self.on_files_changed(&changed);
        if !reloaded.is_empty() {
            tracing::info!(target: "concordia::assets", files = changed.len(), reimported = reloaded.len(), "watched files changed");
        }
        let relative = changed
            .iter()
            .filter_map(|p| p.strip_prefix(&self.root).ok().map(Path::to_path_buf))
            .collect();
        (relative, reloaded)
    }

    /// A record's files: its source, its sidecar and its companions (those that stay inside
    /// the project).
    fn source_files(&self, record: &Record) -> Vec<PathBuf> {
        let abs = self.root.join(&record.path);
        let bytes = std::fs::read(&abs).unwrap_or_default();
        let companions = self.companions(&record.path, &bytes);
        let mut files = vec![Sidecar::path_for(&abs), abs];
        files.extend(
            companions
                .iter()
                .filter_map(|c| companion_path(&record.path, c).ok())
                .map(|c| self.root.join(c)),
        );
        files
    }

    /// The files `rel`'s importer reads beside it, as named in its `bytes` (and in its
    /// companions, read from the project) and relative to its folder
    /// ([`Importer::all_companions`]); none when no importer claims `rel`.
    pub fn companions(&self, rel: &Path, bytes: &[u8]) -> Vec<String> {
        self.companions_with(rel, bytes, &|name| self.read_companion(rel, name))
    }

    /// [`AssetDb::companions`] of a file outside the project: `read` loads a companion by name.
    pub fn companions_with(
        &self,
        rel: &Path,
        bytes: &[u8],
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Vec<String> {
        self.importer_for(rel)
            .map(|i| i.all_companions(rel, bytes, read))
            .unwrap_or_default()
    }

    /// The bytes of companion `name` of `rel`, if it is in the project and readable.
    fn read_companion(&self, rel: &Path, name: &str) -> Option<Vec<u8>> {
        let file = self.root.join(companion_path(rel, name).ok()?);
        std::fs::read(file).ok()
    }

    /// An imported asset's sub-asset paths and effective import settings (crate-internal).
    pub(crate) fn subs_and_settings(
        &self,
        id: AssetId,
    ) -> Option<(Vec<String>, serde_json::Value)> {
        let record = self.records.get(&id)?;
        let importer = self.importer_for(&record.path).ok()?;
        let settings = self.effective_settings(importer.as_ref(), &record.sidecar.settings);
        Some((
            record.sidecar.sub_assets.keys().cloned().collect(),
            settings,
        ))
    }

    /// Every known asset, by id.
    pub fn list(&self) -> Vec<AssetInfo> {
        self.records
            .iter()
            .map(|(id, r)| AssetInfo {
                id: *id,
                path: r.path.to_string_lossy().replace('\\', "/"),
                importer: r.sidecar.importer.clone(),
                sub_assets: r.sidecar.sub_assets.keys().cloned().collect(),
            })
            .collect()
    }
}

/// The asset a reference names (`None` for built-ins and transient assets).
fn asset_id(reference: &AssetRef) -> Option<AssetId> {
    reference.id()
}

/// The project-relative path of `name`, a file `source` reads beside it (`..` may climb within
/// the project); absolute names and names that climb out of the project are refused.
pub fn companion_path(source: &Path, name: &str) -> Result<PathBuf, AssetError> {
    let escapes = || AssetError::Escapes {
        source_path: source.to_path_buf(),
        name: name.to_owned(),
    };
    let source = relative(source)?;
    let mut out: PathBuf = source.parent().map(Path::to_path_buf).unwrap_or_default();
    for component in Path::new(name).components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir if out.pop() => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(escapes());
            }
        }
    }
    match out.as_os_str().is_empty() || out == source.parent().unwrap_or(Path::new("")) {
        true => Err(escapes()),
        false => relative(&out),
    }
}

/// A project-relative path without `..`, roots or prefixes, `/`-separated on every platform (it is
/// shown in errors and events).
pub(crate) fn relative(path: &Path) -> Result<PathBuf, AssetError> {
    let ok = !path.as_os_str().is_empty()
        && path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    match ok {
        true => Ok(path
            .components()
            .filter(|c| matches!(c, Component::Normal(_)))
            .fold(std::ffi::OsString::new(), |mut out, part| {
                if !out.is_empty() {
                    out.push("/");
                }
                out.push(part);
                out
            })
            .into()),
        false => Err(AssetError::Path(path.display().to_string())),
    }
}

/// Reads a loaded artifact as a prefab document (an error if it is another kind).
pub fn prefab_doc(
    reference: &AssetRef,
    kind: AssetKind,
    bytes: Vec<u8>,
    registry: &concordia_reflect::TypeRegistry,
) -> Result<concordia_scene::PrefabDoc, AssetError> {
    prefab_doc_with(reference, kind, bytes, registry, &Default::default())
}

/// [`prefab_doc`], keeping the components of `options`' known plugins opaque (ADR-0142).
pub fn prefab_doc_with(
    reference: &AssetRef,
    kind: AssetKind,
    bytes: Vec<u8>,
    registry: &(impl concordia_scene::ComponentTypes + ?Sized),
    options: &concordia_scene::ReadOptions,
) -> Result<concordia_scene::PrefabDoc, AssetError> {
    if kind != AssetKind::Prefab {
        return Err(AssetError::Decode(format!(
            "{reference} is a {kind:?}, not a prefab (import a .gltf, .glb or .fbx model)"
        )));
    }
    let text = String::from_utf8(bytes).map_err(|e| AssetError::Decode(e.to_string()))?;
    concordia_scene::read_prefab_with(&text, registry, options)
        .map_err(|e| AssetError::Decode(format!("{reference}: {e}")))
}

/// A sidecar with `id` and `importer`'s defaults, before its first import.
fn fresh_sidecar(importer: &dyn Importer, id: AssetId) -> Sidecar {
    Sidecar {
        id,
        importer: importer.name().to_owned(),
        importer_version: importer.version(),
        settings: importer.default_settings(),
        sub_assets: BTreeMap::new(),
        provenance: None,
    }
}

/// The sub-asset ids of a cache hit: the sidecar's, plus the importer's for any sub-path it
/// named that the sidecar lacks (a copy of cached bytes, or a sidecar with a chosen id).
fn cached_sub_ids(sidecar: &Sidecar, index: &ImportIndex) -> BTreeMap<String, AssetId> {
    let mut ids = SubIds::new(sidecar.id, sidecar.sub_assets.clone());
    for path in &index.sub_paths {
        ids.id(path);
    }
    ids.into_map()
}
