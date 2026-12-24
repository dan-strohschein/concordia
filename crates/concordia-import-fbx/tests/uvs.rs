//! UV generation at import (M15 15.2b), FBX side: defaults change nothing.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{
    AssetError, ImportInput, ImportOutput, Importer, MeshData, NoDerivedCache, SubIds,
    UvGeneration, decode, import_jobs, import_key,
};
use concordia_core::id::{AssetId, TypedId};
use concordia_import_fbx::FbxImporter;

/// The importer version these pins were captured at (before 15.2b's bump to 6).
const PINNED_VERSION: u32 = 5;

fn import(file: &str, settings: &serde_json::Value) -> Result<ImportOutput, AssetError> {
    let path = common::fixture(file);
    let bytes = std::fs::read(&path).unwrap();
    let dir = path.parent().unwrap().to_path_buf();
    let parent = AssetId::try_from_uuid(concordia_core::id::Uuid::new_v5(
        &concordia_core::id::Uuid::NAMESPACE_OID,
        b"fbx-uvs",
    ))
    .unwrap();
    let mut sub_ids = SubIds::new(parent, BTreeMap::new());
    let read = |n: &str| -> Result<Vec<u8>, AssetError> {
        std::fs::read(dir.join(n)).map_err(|e| AssetError::Io(e.to_string()))
    };
    FbxImporter.import(ImportInput {
        path: Path::new(file),
        bytes: &bytes,
        settings,
        read_relative: &read,
        sub_ids: &mut sub_ids,
        derived: &NoDerivedCache,
        jobs: import_jobs().unwrap(),
        dependencies: &Default::default(),
    })
}

/// BLAKE3 over every artifact's sub-path, kind and bytes, in sub-path order.
fn artifacts_hash(out: &ImportOutput) -> String {
    let mut h = blake3::Hasher::new();
    for (sub, a) in &out.artifacts {
        h.update(&(sub.len() as u64).to_le_bytes());
        h.update(sub.as_bytes());
        h.update(format!("{:?}", a.kind).as_bytes());
        h.update(&(a.bytes.len() as u64).to_le_bytes());
        h.update(&a.bytes);
    }
    h.finalize().to_hex().to_string()
}

/// Every FBX fixture's artifact hash and import key at the pinned version, captured on main
/// before 15.2b; models with materials re-pinned in M21 21.12 (their cull and depth state) and M21 21.13
/// (their World Position Offset bound), and re-pinned in M21 21.20 (clips gain property tracks;
/// material artifacts had changed in 21.14a unpinned); models with materials re-pinned in
/// M21 21.16 and 21.17 (a slab's light model; the Sky and Fog domains).
// Re-pinned at the M21 close-out (2026-12-18): 21.61 added `Material::parent`, which changes every
// material artifact's bytes; models without materials and every import key are unchanged.
const PINS: [(&str, &str, &str); 7] = [
    (
        "anim_stacks.fbx",
        "2f39dbb73815ed1c79ec8df462992f114ed49fdb2d39831b7047603676178570",
        "4d3f9a5cdfbc6f285c52c23a2eb38218707cd94a048d26870122cdb795591f5e",
    ),
    (
        "external_texture.fbx",
        "8eb1795a211b3f2dd0eb9d53c4550df9df119d59d8ac605967f6e3952e6383c7",
        "91a1c2f52e9c7eaef20417f01cfe72f1f978417e08baea2d5e38227f4090b8a0",
    ),
    (
        "late_start.fbx",
        "896852fd9687be3c5098a70d3b136587b7c3ac7a9c766ef2b3565641e8780c6a",
        "482fc84daa6b694c7c07f341b25eab92107d2f99a40a1256f13af7cbc26a2fa4",
    ),
    (
        "mixamo_run.fbx",
        "76a7667fe3cbca3d6bf2b4362bcbd1502b9fed94fb80d47cae71df6a637f2251",
        "7b7e458d8c5ed10d49cfab3c051b501266dfa8a3f2be6834e7b4a4dc73d6d67c",
    ),
    (
        "skinned.fbx",
        "554e12b5372fa0a72a65e4496f02d4f3cedf25d5f2322ab591dffd56ba1a5c8e",
        "c1e20c82f5859c1ef63dfe3179ff3dbe920e9cf28dd72facf1205efed6caae24",
    ),
    (
        "static_quad.fbx",
        "619b6f23501f93dddf254dff95b9e479ca1cd45cc997e4eeb138f9c2607bef41",
        "c983059a70946055fd44ef04ad8cf278fb33391c4345ff8143c3321a5b9a2b7a",
    ),
    (
        "units_cm_zup.fbx",
        "c6a1638f92abe970872227989a5bd93973f77707634a6c85065f228cd036c117",
        "7913a204f031de1cb8bf7f16eccad23a53ef425ec4c133fda2a8a72844c80d17",
    ),
];

#[test]
fn default_settings_keep_artifacts_byte_identical() {
    let settings = FbxImporter.default_settings();
    let mut got = Vec::new();
    for file in [
        "anim_stacks.fbx",
        "external_texture.fbx",
        "late_start.fbx",
        "mixamo_run.fbx",
        "skinned.fbx",
        "static_quad.fbx",
        "units_cm_zup.fbx",
    ] {
        let out = import(file, &settings).unwrap();
        let bytes = std::fs::read(common::fixture(file)).unwrap();
        // A fixed platform string, so the pin holds on every OS.
        let key = import_key("fbx", PINNED_VERSION, &[0; 32], "linux", &settings, &bytes);
        got.push((file.to_owned(), artifacts_hash(&out), key.to_string()));
    }
    println!("{got:#?}");
    assert_eq!(got.len(), PINS.len());
    for ((file, hash, key), (pin_file, pin_hash, pin_key)) in got.iter().zip(PINS) {
        assert_eq!(file, pin_file);
        assert_eq!(
            hash, pin_hash,
            "{file}: artifacts changed under default settings"
        );
        assert_eq!(key, pin_key, "{file}: the import key's settings changed");
    }
}

#[test]
fn fbx_importer_version_is_11() {
    assert_eq!(FbxImporter.version(), 11);
}

#[test]
fn fbx_parts_generate_uvs_as_the_settings_ask() {
    let defaults = FbxImporter.default_settings();
    let mut settings = defaults.clone();
    settings["uvs"] = "regenerate".into();
    settings["uv1"] = "generate".into();
    let source = import("static_quad.fbx", &defaults).unwrap();
    let out = import("static_quad.fbx", &settings).unwrap();
    let sub = "mesh/Quad/0".to_owned();
    let mesh = |o: &ImportOutput| -> MeshData { decode(&o.artifacts[&sub].bytes).unwrap() };
    let (before, after) = (mesh(&source), mesh(&out));
    assert!(source.notes.is_empty() && source.uv_provenance.is_empty());
    let p = &out.uv_provenance[&sub];
    assert_eq!(p.uv0, Some(UvGeneration::Replaced), "the quad has UVs");
    assert!(p.uv1.is_some());
    let parts = out
        .artifacts
        .keys()
        .filter(|k| k.starts_with("mesh/"))
        .count();
    assert_eq!(
        out.notes.len(),
        2 * parts,
        "a note per set per part: {:?}",
        out.notes
    );
    assert!(
        out.notes.contains(&format!(
            "{sub}: uv0 regenerated (1 charts, 1.00× vertices)"
        )),
        "{:?}",
        out.notes
    );
    assert_eq!(after.uv1.len(), after.positions.len());
    assert_eq!(after.uv0, after.uv1, "one unwrap for both sets");
    let corners =
        |m: &MeshData| -> Vec<[f32; 2]> { m.indices.iter().map(|&i| m.uv0[i as usize]).collect() };
    assert_ne!(corners(&before), corners(&after), "uv0 was replaced");
}
