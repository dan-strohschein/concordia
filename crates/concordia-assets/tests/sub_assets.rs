//! Sub-asset ids in sidecars survive derived-data cache hits (M5 5.1).

mod common;

use std::path::Path;
use std::sync::Arc;

use common::Project;
use concordia_assets::{
    Artifact, AssetError, AssetKind, ImportInput, ImportOutput, Importer, Sidecar,
};

/// A model format with two mesh sub-assets and a sub-id that has no artifact (a node).
struct TwoMeshes;

impl Importer for TwoMeshes {
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        Vec::new()
    }
    fn name(&self) -> &'static str {
        "two-meshes"
    }
    fn version(&self) -> u32 {
        1
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["twomesh"]
    }
    fn default_settings(&self) -> serde_json::Value {
        serde_json::json!({})
    }
    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let mut out = ImportOutput::default();
        for sub in ["mesh/A", "mesh/B"] {
            input.sub_ids.id(sub);
            out.artifacts.insert(
                sub.to_owned(),
                Artifact {
                    kind: AssetKind::Mesh,
                    bytes: input.bytes.to_vec(),
                },
            );
        }
        input.sub_ids.id("node/Root");
        Ok(out)
    }
}

fn sidecar(p: &Project, rel: &str) -> Sidecar {
    Sidecar::read(&Sidecar::path_for(&p.path(rel))).unwrap()
}

#[test]
fn first_import_of_cached_bytes_still_lists_sub_assets() {
    let mut p = Project::new();
    p.db.register(Arc::new(TwoMeshes));
    for dir in ["a", "b"] {
        std::fs::create_dir_all(p.path(dir)).unwrap();
        std::fs::write(p.path(&format!("{dir}/m.twomesh")), b"same bytes").unwrap();
    }
    let first = p.db.import(Path::new("a/m.twomesh")).unwrap();
    assert!(!first.cached);
    // Same bytes and settings in another folder: a cache hit, and a new asset id.
    let second = p.db.import(Path::new("b/m.twomesh")).unwrap();
    assert!(second.cached, "the second copy hits the derived data cache");
    assert_ne!(first.id, second.id);
    let (a, b) = (sidecar(&p, "a/m.twomesh"), sidecar(&p, "b/m.twomesh"));
    let paths = |s: &Sidecar| s.sub_assets.keys().cloned().collect::<Vec<_>>();
    assert_eq!(paths(&a), ["mesh/A", "mesh/B", "node/Root"]);
    assert_eq!(
        paths(&b),
        paths(&a),
        "the cached copy lists the same sub-assets"
    );
    assert_eq!(
        b.sub_assets, second.sub_assets,
        "the report agrees with the sidecar"
    );
    for (path, id) in &b.sub_assets {
        let expected: concordia_core::id::AssetId =
            concordia_core::id::name_based(second.id.as_uuid(), path.as_bytes()).unwrap();
        assert_eq!(*id, expected, "{path}: derived from the copy's own id");
    }
    // A chosen id (deterministic imports) gets the same treatment.
    std::fs::create_dir_all(p.path("c")).unwrap();
    std::fs::write(p.path("c/m.twomesh"), b"same bytes").unwrap();
    let chosen = concordia_core::id::name_based(first.id.as_uuid(), b"chosen").unwrap();
    let fresh = p.db.sidecar_for(Path::new("c/m.twomesh"), chosen).unwrap();
    fresh
        .write(&Sidecar::path_for(&p.path("c/m.twomesh")))
        .unwrap();
    let third = p.db.import(Path::new("c/m.twomesh")).unwrap();
    assert!(third.cached);
    assert_eq!(paths(&sidecar(&p, "c/m.twomesh")), paths(&a));
}
