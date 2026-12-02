//! The gate's mannequin skeleton (12.0a, `examples/m12-rig`), imported from its committed `.glb`.
//!
//! Bones have identity rest rotations; the character faces +Z with +Y up. The left leg is
//! `thigh_l` (0.1, 0.92, 0) → `shin_l` (0.1, 0.5, 0) → `foot_l` (0.1, 0.08, 0); the neck chain is
//! `spine_2` (0, 1.27, 0) → `neck` (0, 1.5, 0) → `head` (0, 1.6, 0).

use std::path::Path;
use std::sync::{Arc, LazyLock};

use concordia_anim::Skeleton;
use concordia_assets::{AssetDb, AssetKind, AssetRef, SkinData};
use concordia_core::id::DeterministicIdGen;
use concordia_import_gltf::GltfImporter;

static MANNEQUIN: LazyLock<Skeleton> = LazyLock::new(import);

/// The mannequin's skeleton (imported once per test binary).
pub fn skeleton() -> Skeleton {
    MANNEQUIN.clone()
}

/// A bone's index by name (panics on an unknown name).
pub fn bone(name: &str) -> usize {
    MANNEQUIN
        .index_of(name)
        .unwrap_or_else(|| panic!("the mannequin has no bone {name:?}"))
}

fn import() -> Skeleton {
    let glb = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/m12-rig/assets/characters/mannequin.glb");
    let dir = tempfile::tempdir().expect("a temp dir");
    std::fs::copy(&glb, dir.path().join("mannequin.glb")).expect("the mannequin fixture");
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(9))).expect("a db");
    db.register(Arc::new(GltfImporter));
    let report = db
        .import(Path::new("mannequin.glb"))
        .expect("the mannequin imports");
    let skin: AssetRef = format!("asset:{}#skin/0", report.id)
        .parse()
        .expect("a skin ref");
    let data: SkinData = db.load(&skin, AssetKind::Skin).expect("the skin");
    let prefab = concordia_import_model::load_prefab_doc(&mut db, &report).expect("the prefab");
    Skeleton::from_skin(&data, &prefab).expect("a valid skeleton")
}
