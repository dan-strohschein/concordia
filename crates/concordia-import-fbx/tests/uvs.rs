//! UV generation at import (M15 15.2b), FBX side: defaults change nothing.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{
    AssetError, ImportInput, ImportOutput, Importer, NoDerivedCache, SubIds, import_jobs,
    import_key,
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
/// before 15.2b.
const PINS: [(&str, &str, &str); 7] = [
    (
        "anim_stacks.fbx",
        "f291db441ab3ce697b7e3e59c3bff37c81db27e771b1e138fafbfd3532c354a4",
        "193d5302c911b0099d2dfce22ab0ca09a58625fe9cf0f7853fda09fe9e9b9af3",
    ),
    (
        "external_texture.fbx",
        "a81e40bb3670a34410357716000a4cece85091b50396ba4db7875053881d0dda",
        "ec9b1c8d4b1929ebc967598e77128042e80b2848fa5d714da5ced2d5ff4583f8",
    ),
    (
        "late_start.fbx",
        "8824bf546a242261dd39e9f28b93eed6b14563a9dc6b84a19bc0aed979a470e4",
        "fd1f8af2574b782a22efc8a55e43b1d60b96ebbb8083717f66d68410691b2cf4",
    ),
    (
        "mixamo_run.fbx",
        "fba4da764d71853a10e0e9237706d27c6ef2abb6bce55f05d25dc763118105f2",
        "63613beeb39b759b13a404bdfef9de416e5e82d77f6a7258e83717ee0f20e80d",
    ),
    (
        "skinned.fbx",
        "e92039595fa1c64b1b3390a2de7b5b846a46f14f91437f3f231add6b6d1bb08b",
        "54782d51f16f6d296025cc3d0b2a48add4035584cc148b14d9a9dec10c731616",
    ),
    (
        "static_quad.fbx",
        "6c7fc895de0a2397b2868abe0797f2b8ffcdc38a19a664826e0fb832b4cfa268",
        "173a5b064a640a9234a61fc9986739136c1b170779813c037d3852c8dd8ceb21",
    ),
    (
        "units_cm_zup.fbx",
        "989dc1f177b5b61fee918716815cfcb709d784b68ca51c6f2284bd799eff089e",
        "ec0b0b8058320d1cace3b92597da8ae00e3b4cf911db1ad3c418412d0daa3c79",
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
        let key = import_key("fbx", PINNED_VERSION, "linux", &settings, &bytes);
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
