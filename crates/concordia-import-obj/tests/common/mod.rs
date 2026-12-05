//! OBJ fixtures imported into temporary projects, or straight through the importer.
#![allow(dead_code, missing_docs)]

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_assets::{
    AssetDb, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, ImportReport, Importer,
    MeshData, NoDerivedCache, SubIds,
};
use concordia_core::id::{AssetId, DeterministicIdGen, TypedId, Uuid};
use concordia_core::jobs::JobSystem;
use concordia_import_model::load_prefab_doc;
use concordia_import_obj::ObjImporter;

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub struct Project {
    pub dir: tempfile::TempDir,
    pub db: AssetDb,
}

impl Project {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(9))).unwrap();
        db.register(Arc::new(ObjImporter));
        Self { dir, db }
    }

    /// Copies fixtures (the OBJ first, then its companions) into the project and imports the OBJ.
    pub fn fixtures(&mut self, names: &[&str]) -> Result<ImportReport, AssetError> {
        for name in names {
            std::fs::copy(fixture(name), self.dir.path().join(name)).unwrap();
        }
        self.db.import(Path::new(names[0]))
    }

    /// Sets one import setting in `name`'s sidecar and re-imports it.
    pub fn set(
        &mut self,
        name: &str,
        key: &str,
        value: serde_json::Value,
    ) -> Result<ImportReport, AssetError> {
        let path = concordia_assets::Sidecar::path_for(&self.dir.path().join(name));
        let mut sidecar = concordia_assets::Sidecar::read(&path).unwrap();
        sidecar.settings[key] = value;
        sidecar.write(&path).unwrap();
        self.db.import(Path::new(name))
    }

    /// Writes `bytes` as `name` and imports it.
    pub fn bytes(&mut self, name: &str, bytes: &[u8]) -> Result<ImportReport, AssetError> {
        std::fs::write(self.dir.path().join(name), bytes).unwrap();
        self.db.import(Path::new(name))
    }

    pub fn sub(report: &ImportReport, path: &str) -> AssetRef {
        assert!(
            report.sub_assets.contains_key(path),
            "no {path} in {:?}",
            report.sub_assets.keys()
        );
        format!("asset:{}#{path}", report.id).parse().unwrap()
    }

    pub fn load<T: serde::de::DeserializeOwned>(
        &mut self,
        report: &ImportReport,
        path: &str,
        kind: AssetKind,
    ) -> T {
        self.db.load(&Self::sub(report, path), kind).unwrap()
    }

    pub fn mesh(&mut self, report: &ImportReport, path: &str) -> MeshData {
        self.load(report, path, AssetKind::Mesh)
    }

    /// Each prefab entity's name → (its mesh reference, its material reference).
    pub fn renderers(&mut self, report: &ImportReport) -> BTreeMap<String, (String, String)> {
        let doc = load_prefab_doc(&mut self.db, report).unwrap();
        doc.entities
            .iter()
            .filter_map(|e| {
                let json = |c: &str| e.components.get(c).map(|v| v.to_json().unwrap());
                let name = json("Name")?.as_str()?.to_owned();
                let r = json("MeshRenderer")?;
                let s = |k: &str| r[k].as_str().unwrap().to_owned();
                Some((name, (s("mesh"), s("material"))))
            })
            .collect()
    }
}

/// A job pool of `threads` threads.
pub fn jobs(threads: usize) -> JobSystem {
    JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap()
}

/// Imports `bytes` straight through the importer on `jobs` (no project, no cache); companions
/// are read from the fixtures folder.
pub fn import_direct(
    name: &str,
    bytes: &[u8],
    settings: serde_json::Value,
    jobs: &JobSystem,
) -> Result<ImportOutput, AssetError> {
    let parent = AssetId::try_from_uuid(Uuid::new_v5(&Uuid::NAMESPACE_OID, b"obj-direct")).unwrap();
    let mut sub_ids = SubIds::new(parent, BTreeMap::new());
    let read = |n: &str| -> Result<Vec<u8>, AssetError> {
        std::fs::read(fixture(n)).map_err(|e| AssetError::Io(format!("{n}: {e}")))
    };
    ObjImporter.import(ImportInput {
        path: Path::new(name),
        bytes,
        settings: &settings,
        read_relative: &read,
        sub_ids: &mut sub_ids,
        derived: &NoDerivedCache,
        jobs,
        dependencies: &Default::default(),
    })
}
