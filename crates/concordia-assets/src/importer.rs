//! The importer contract: source bytes + settings → derived-data artifacts.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_core::ddc::{Ddc, DdcKey};
use concordia_core::id::AssetId;
use concordia_core::jobs::JobSystem;
use concordia_reflect::TypeInfo;
use serde::{Deserialize, Serialize};

use crate::AssetRef;
use crate::error::AssetError;

/// What an artifact contains (decides how it is decoded).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AssetKind {
    /// `TextureData`.
    Texture,
    /// `MeshData`.
    Mesh,
    /// `Material` (layered, ADR-0068).
    Material,
    /// Prefab RON text (`concordia-scene`).
    Prefab,
    /// Skin data (joints, inverse bind matrices).
    Skin,
    /// A punctual light.
    Light,
    /// A camera.
    Camera,
    /// Animation clip.
    Clip,
    /// `AnimGraph` (M2 phase 2.4.3).
    AnimGraph,
    /// `concordia_audio::Sound` (M2 phase 2.7a).
    Sound,
    /// `concordia_audio::Cue` (M2 phase 2.7a).
    Cue,
    /// `concordia_ui::Font` (M2 phase 2.7b).
    Font,
    /// `concordia_ui::Theme` (M2 phase 2.7b).
    Theme,
    /// `concordia_sparx::Effect`, validated against its modules (M11 11.1b).
    VfxEffect,
    /// `concordia_sparx::module_import::ProjectModule` (M11 11.3b).
    VfxModule,
    /// `concordia_rig::format::Rig`, validated (M12 12.1).
    Rig,
    /// `concordia_anim::Skeleton`: a rig's skeleton, bound for baking (M12 12.11).
    Skeleton,
    /// `LutData`: a 3D colour LUT from a `.cube` file (M16 16.3a).
    Lut,
}

/// One derived artifact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    /// Content kind.
    pub kind: AssetKind,
    /// Postcard-encoded data (prefabs: UTF-8 RON).
    pub bytes: Vec<u8>,
}

/// An importer's result: artifacts by sub-path (`""` is the main asset).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ImportOutput {
    /// Artifacts.
    pub artifacts: BTreeMap<String, Artifact>,
    /// What the import generated or decided, one line each (`ImportReport::notes`).
    #[serde(default)]
    pub notes: Vec<String>,
    /// The UV sets the import generated, by mesh sub-path (M15 15.2b).
    #[serde(default)]
    pub uv_provenance: BTreeMap<String, crate::UvProvenance>,
}

/// Sub-asset ids: existing ones from the sidecar, new ones as UUIDv5(parent, sub-path).
#[derive(Debug, Clone, PartialEq)]
pub struct SubIds {
    parent: AssetId,
    ids: BTreeMap<String, AssetId>,
}

impl SubIds {
    /// Ids for `parent`, seeded from its sidecar.
    pub fn new(parent: AssetId, existing: BTreeMap<String, AssetId>) -> Self {
        Self {
            parent,
            ids: existing,
        }
    }

    /// The id of `sub_path`, creating a deterministic one if new.
    pub fn id(&mut self, sub_path: &str) -> AssetId {
        let parent = self.parent;
        *self.ids.entry(sub_path.to_owned()).or_insert_with(|| {
            concordia_core::id::name_based(parent.as_uuid(), sub_path.as_bytes())
                .expect("v5 UUIDs are valid asset ids")
        })
    }

    /// The parent asset (sub-asset references are `asset:<parent>#<path>`).
    pub fn parent(&self) -> AssetId {
        self.parent
    }

    /// All ids, for writing back to the sidecar.
    pub fn into_map(self) -> BTreeMap<String, AssetId> {
        self.ids
    }
}

/// What an importer sees.
pub struct ImportInput<'a> {
    /// Project-relative source path.
    pub path: &'a Path,
    /// Source bytes.
    pub bytes: &'a [u8],
    /// Settings from the sidecar.
    pub settings: &'a serde_json::Value,
    /// Reads a file relative to the source's directory (glTF buffers, images).
    pub read_relative: &'a dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
    /// Sub-asset ids.
    pub sub_ids: &'a mut SubIds,
    /// A cache for derived sub-results keyed by what produced them (meshlets), shared across
    /// imports and settings.
    pub derived: &'a dyn DerivedCache,
    /// The import job pool (deterministic chunked parallelism).
    pub jobs: &'a JobSystem,
    /// The main artifacts of the assets [`Importer::dependencies`] named, freshly imported
    /// (one that isn't imported, or whose import failed, is absent).
    pub dependencies: &'a BTreeMap<AssetRef, Artifact>,
}

/// Derived sub-results an importer can reuse across imports, keyed by their own inputs.
pub trait DerivedCache: Sync {
    /// The blob under `key`, if cached.
    fn get(&self, key: &DdcKey) -> Result<Option<Vec<u8>>, AssetError>;
    /// Caches `bytes` under `key`.
    fn put(&self, key: &DdcKey, bytes: &[u8]) -> Result<(), AssetError>;
}

impl DerivedCache for Ddc {
    fn get(&self, key: &DdcKey) -> Result<Option<Vec<u8>>, AssetError> {
        Ddc::get(self, key).map_err(|e| AssetError::Io(e.to_string()))
    }

    fn put(&self, key: &DdcKey, bytes: &[u8]) -> Result<(), AssetError> {
        Ddc::put(self, key, bytes).map_err(|e| AssetError::Io(e.to_string()))
    }
}

/// A cache that never hits (direct importer calls in tests and tools).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoDerivedCache;

impl DerivedCache for NoDerivedCache {
    fn get(&self, _key: &DdcKey) -> Result<Option<Vec<u8>>, AssetError> {
        Ok(None)
    }

    fn put(&self, _key: &DdcKey, _bytes: &[u8]) -> Result<(), AssetError> {
        Ok(())
    }
}

/// The process's import job pool, created on first use with one thread per core.
pub fn import_jobs() -> Result<&'static JobSystem, AssetError> {
    static JOBS: std::sync::OnceLock<JobSystem> = std::sync::OnceLock::new();
    if let Some(jobs) = JOBS.get() {
        return Ok(jobs);
    }
    let threads = std::thread::available_parallelism().unwrap_or(std::num::NonZeroUsize::MIN);
    let jobs = JobSystem::new(threads).map_err(|e| AssetError::Io(e.to_string()))?;
    Ok(JOBS.get_or_init(|| jobs))
}

/// Turns source files into derived data. Implement it for new formats and register it with `AssetDb`.
pub trait Importer: Send + Sync {
    /// Unique name (written to sidecars).
    fn name(&self) -> &'static str;
    /// Bumped when output changes (part of the DDC key).
    fn version(&self) -> u32;
    /// The reflected types of the artifacts it writes: their layouts are part of the DDC key, so
    /// a changed output type re-imports with no version bump (ADR-0545). Opaque payloads inside
    /// them (a mesh's meshlet bytes, prefab text) still need [`Importer::version`].
    fn output_types(&self) -> Vec<&'static TypeInfo>;
    /// The fingerprint of [`Importer::output_types`]' layouts (part of the DDC key).
    fn output_format(&self) -> [u8; 32] {
        concordia_reflect::layout_fingerprint(&self.output_types())
    }
    /// Lowercase extensions handled, without the dot.
    fn extensions(&self) -> &'static [&'static str];
    /// Settings for a new sidecar.
    fn default_settings(&self) -> serde_json::Value;
    /// Files the source reads beside it, from its bytes (names relative to its directory, `..`
    /// allowed within the project): part of the import key and watched, so editing one
    /// re-imports it, and copied with the source by project imports (a VFX module's `.slang`, a
    /// `.gltf`'s external buffers and images). See [`crate::companion_path`].
    fn companions(&self, _path: &Path, _bytes: &[u8]) -> Vec<String> {
        Vec::new()
    }
    /// Files companion `companion` of `path` names in turn (an `.obj`'s `.mtl` names its
    /// textures), relative to the source's directory like companions; `load` reads the companion
    /// (call it only for one that can name files).
    fn nested_companions(
        &self,
        _path: &Path,
        _companion: &str,
        _load: &dyn Fn() -> Option<Vec<u8>>,
    ) -> Vec<String> {
        Vec::new()
    }
    /// Every file the source reads beside it, each once: its companions, then the files those
    /// name ([`Importer::nested_companions`]); `read` loads a companion by name.
    fn all_companions(
        &self,
        path: &Path,
        bytes: &[u8],
        read: &dyn Fn(&str) -> Option<Vec<u8>>,
    ) -> Vec<String> {
        let mut all = self.companions(path, bytes);
        let nested: Vec<String> = all
            .iter()
            .flat_map(|name| self.nested_companions(path, name, &|| read(name)))
            .collect();
        for name in nested {
            if !all.contains(&name) {
                all.push(name);
            }
        }
        all
    }
    /// Imported assets the source reads (a VFX effect's project modules), from its bytes: their
    /// sources are part of the import key, the importer sees their artifacts in
    /// [`ImportInput::dependencies`], and editing one re-imports this asset.
    fn dependencies(&self, _path: &Path, _bytes: &[u8]) -> Vec<AssetRef> {
        Vec::new()
    }
    /// Whether the output depends on the source's own path or asset id (names or targets derived
    /// from them): then both are part of the import key, so identical files never share output.
    fn keys_on_identity(&self) -> bool {
        false
    }
    /// Imports one file; must be deterministic.
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError>;
}

/// Postcard-encodes derived data (what importers put in `Artifact::bytes`).
pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, AssetError> {
    postcard::to_allocvec(value).map_err(|e| AssetError::Decode(e.to_string()))
}

/// Decodes postcard-encoded derived data.
pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, AssetError> {
    postcard::from_bytes(bytes).map_err(|e| AssetError::Decode(e.to_string()))
}
