//! Import notes and UV provenance (M15 15.2b): carried from the importer into the report and
//! the import index, on a fresh import and on a cache hit.

mod common;

use std::sync::Arc;

use common::Project;
use concordia_assets::{
    Artifact, AssetError, AssetKind, AssetRef, ImportInput, ImportOutput, Importer, UvGeneration,
    UvProvenance, encode,
};
use concordia_core::ddc::Ddc;
use serde::Serialize;

/// Writes one mesh-kind artifact and a note plus provenance for it.
struct Noting;

fn provenance() -> UvProvenance {
    UvProvenance {
        uv0: Some(UvGeneration::Filled),
        uv1: None,
        charts: 3,
        source_vertices: 4,
        vertices: 6,
        resolution: 1024,
    }
}

impl Importer for Noting {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "noting"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["note"]
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let mut out = ImportOutput::default();
        out.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::Mesh,
                bytes: vec![0],
            },
        );
        for sub in ["mesh/a/0", "mesh/a/1"] {
            out.artifacts.insert(
                sub.into(),
                Artifact {
                    kind: AssetKind::Mesh,
                    bytes: vec![1],
                },
            );
            input.sub_ids.id(sub);
        }
        out.notes = provenance().notes("mesh/a/0");
        out.uv_provenance.insert("mesh/a/0".into(), provenance());
        Ok(out)
    }
}

fn project() -> Project {
    let mut p = Project::new();
    p.db.register(Arc::new(Noting));
    std::fs::write(p.path("x.note"), b"source").unwrap();
    p
}

fn reference(p: &concordia_assets::ImportReport, sub: &str) -> AssetRef {
    format!("asset:{}#{sub}", p.id).parse().unwrap()
}

#[test]
fn notes_reach_the_report_fresh_and_cached() {
    let mut p = project();
    let first = p.db.import("x.note".as_ref()).unwrap();
    assert!(!first.cached);
    assert_eq!(
        first.notes,
        ["mesh/a/0: uv0 generated (3 charts, 1.50× vertices)"]
    );
    let again = p.db.import("x.note".as_ref()).unwrap();
    assert!(again.cached);
    assert_eq!(again.notes, first.notes);
}

#[test]
fn uv_provenance_is_read_per_part() {
    let mut p = project();
    let report = p.db.import("x.note".as_ref()).unwrap();
    assert_eq!(
        p.db.uv_provenance(&reference(&report, "mesh/a/0")).unwrap(),
        Some(provenance())
    );
    assert_eq!(
        p.db.uv_provenance(&reference(&report, "mesh/a/1")).unwrap(),
        None,
        "this part's UVs came from the source"
    );
    assert!(p.db.uv_provenance(&reference(&report, "mesh/b/0")).is_err());
    let main: AssetRef = format!("asset:{}", report.id).parse().unwrap();
    assert_eq!(
        p.db.uv_provenance(&main).unwrap(),
        None,
        "no sub-path names the main asset, which has none"
    );
}

/// The import index as it was before 15.2b (postcard: artifacts, then sub-paths).
#[derive(Serialize)]
struct OldIndex {
    artifacts: Vec<(String, AssetKind)>,
    sub_paths: Vec<String>,
}

#[test]
fn old_import_index_is_reimported_not_an_error() {
    let mut p = project();
    let report = p.db.import("x.note".as_ref()).unwrap();
    let old = OldIndex {
        artifacts: vec![
            (String::new(), AssetKind::Mesh),
            ("mesh/a/0".into(), AssetKind::Mesh),
            ("mesh/a/1".into(), AssetKind::Mesh),
        ],
        sub_paths: vec!["mesh/a/0".into(), "mesh/a/1".into()],
    };
    let ddc = Ddc::new(p.path(".concordia/ddc"));
    ddc.put(&report.key, &encode(&old).unwrap()).unwrap();
    let mut fresh = project_at(p);
    let again = fresh.db.import("x.note".as_ref()).unwrap();
    assert!(!again.cached, "an index in the old format is a miss");
    assert_eq!(again.key, report.key);
    assert_eq!(again.notes, report.notes);
}

/// A new database over the same folder (nothing remembered in memory).
fn project_at(p: Project) -> Project {
    let mut db = concordia_assets::AssetDb::new(
        p.dir.path(),
        Box::new(concordia_core::id::DeterministicIdGen::new(9)),
    )
    .unwrap();
    db.register(Arc::new(Noting));
    Project { db, ..p }
}

#[test]
fn loading_through_an_old_import_index_reimports_not_errors() {
    let mut p = project();
    let report = p.db.import("x.note".as_ref()).unwrap();
    let mesh = reference(&report, "mesh/a/1");
    let before = p.db.revision();
    assert_eq!(
        p.db.load_artifact(&mesh).unwrap(),
        (AssetKind::Mesh, vec![1])
    );
    assert_eq!(
        p.db.revision(),
        before,
        "a current index loads without re-importing"
    );

    let other = reference(&report, "mesh/a/0");
    let old = OldIndex {
        artifacts: vec![
            (String::new(), AssetKind::Mesh),
            ("mesh/a/0".into(), AssetKind::Mesh),
            ("mesh/a/1".into(), AssetKind::Mesh),
        ],
        sub_paths: vec!["mesh/a/0".into(), "mesh/a/1".into()],
    };
    let ddc = Ddc::new(p.path(".concordia/ddc"));
    ddc.put(&report.key, &encode(&old).unwrap()).unwrap();
    assert_eq!(
        p.db.load_artifact(&other).unwrap(),
        (AssetKind::Mesh, vec![1]),
        "the old index is a miss: the asset re-imports"
    );
    assert_eq!(p.db.revision(), before + 1, "re-imported once");
}
