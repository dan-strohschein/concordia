//! UV generation at import (M15 15.2b): defaults change nothing, generated sets survive skinning,
//! and the output doesn't depend on the job count.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{
    AssetError, DerivedCache, ImportInput, ImportOutput, Importer, MeshData, NoDerivedCache,
    SubIds, decode, import_key,
};
use concordia_core::id::{AssetId, TypedId};
use concordia_core::jobs::JobSystem;
use concordia_import_gltf::GltfImporter;

/// The importer version these pins were captured at (before 15.2b's bump to 7).
const PINNED_VERSION: u32 = 6;

/// Imports `file` (under `dir`) directly with `settings` on `jobs` through `cache`.
fn import(
    dir: &Path,
    file: &str,
    settings: &serde_json::Value,
    jobs: &JobSystem,
    cache: &dyn DerivedCache,
) -> Result<ImportOutput, AssetError> {
    let bytes = std::fs::read(dir.join(file)).unwrap();
    let parent = AssetId::try_from_uuid(concordia_core::id::Uuid::new_v5(
        &concordia_core::id::Uuid::NAMESPACE_OID,
        b"gltf-uvs",
    ))
    .unwrap();
    let mut sub_ids = SubIds::new(parent, BTreeMap::new());
    let read = |n: &str| -> Result<Vec<u8>, AssetError> {
        std::fs::read(dir.join(n)).map_err(|e| AssetError::Io(e.to_string()))
    };
    GltfImporter.import(ImportInput {
        path: Path::new(file),
        bytes: &bytes,
        settings,
        read_relative: &read,
        sub_ids: &mut sub_ids,
        derived: cache,
        jobs,
        dependencies: &Default::default(),
    })
}

fn jobs(threads: usize) -> JobSystem {
    JobSystem::new(std::num::NonZeroUsize::new(threads).unwrap()).unwrap()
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

/// Hand-made fixtures and Khronos samples, with their artifact hash and their import key at the
/// pinned version, captured on main before 15.2b; models with materials re-pinned in M21 21.12
/// (their cull and depth state) and M21 21.13 (their World Position Offset bound), and re-pinned
/// in M21 21.20 (clips gain property tracks; material artifacts had changed in 21.14a unpinned); models with materials re-pinned in
/// M21 21.16 and 21.17 (a slab's light model; the Sky and Fog domains).
// Re-pinned at the M21 close-out (2026-12-18): 21.61 added `Material::parent`, which changes every
// material artifact's bytes; models without materials and every import key are unchanged.
const PINS: [(&str, &str, &str); 14] = [
    (
        "fixtures/light.gltf",
        "3a82f4a5c95734e67a365c1531694e89bd02e44a42874675850fca088c2345be",
        "a05097d03bb73648f8ee11ac42923bb9046d535f71ec888332504a8c3e53f4fd",
    ),
    (
        "fixtures/two_nodes.gltf",
        "3315976ead89c2bcac54c00d814cf217ec557d98f74e40f69ffd2a547b3a70ed",
        "834e7ea671e11368ab96c596d8aed86704af5f54cb26e67bc91d2d9d7421ce39",
    ),
    (
        "fixtures/two_nodes_reordered.gltf",
        "fb9a76bb2f6cc85ff8fbad2253b9213331a619d3bd6e8b79a2624a68be561c36",
        "01cf704e6fc278d8fef8caa54beea5be8584a9d90ecb6fca6e21ab17b1ac2493",
    ),
    (
        "AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb",
        "881df943f9867546a3d93da84e156d82bb589ffbe96fce455008c85e81ec179e",
        "67704838cf17e8a40c927c27a8e7017aecbbb200a8c7c139a25ec2c62650f5b3",
    ),
    (
        "BoomBox/glTF-Binary/BoomBox.glb",
        "d652f93357b25f99786444ccb1a1a5eb0446415c71eb64ef387f7dbf11a4d0e2",
        "a1c776c8d4d6eb93b9a065c08397370e7c2cae90122c549a2a93390740cd68ed",
    ),
    (
        "Box/glTF-Binary/Box.glb",
        "e64941d6e46c4486bcf3853762882f40d2be0fadc53395fc19a5be73d95bfaef",
        "5917fa2b2bc9327008493c1006535f7068eaa3212bcff6076a54ca41287e5620",
    ),
    (
        "FlightHelmet/glTF/FlightHelmet.gltf",
        "037cc244fc9aad948644cc505aa61aab8541b51c66f9e32cab99f41efe5f277c",
        "c387aa9c288222dfbb9415ae1e2bdedf6c5e13d84b93b9900d4f1286f839bc4e",
    ),
    (
        "Fox/glTF-Binary/Fox.glb",
        "f902e3f947a8415ea3e7c209d65d595f1d59400d647ef55cd631bb387a9dd6e8",
        "2ee9bbc0d01dec19a6ab26e894af016c7ed59e793989fbd797ed309d139d3a48",
    ),
    (
        "MetalRoughSpheres/glTF-Binary/MetalRoughSpheres.glb",
        "6b6746fae131f4280a3bca9ee6881d54ae55f73384c9e2212579e369a8f95e8e",
        "82e69c5b8cb44acb80667944fc2c19235c035a1cf19df09419dda1138400283d",
    ),
    (
        "MetalRoughSpheresNoTextures/glTF-Binary/MetalRoughSpheresNoTextures.glb",
        "b0345938c86a04c5aa3d30af97f25496043b47cac9f2630e83a452374ae0dde6",
        "f9a2a9151724719279b14d4b8cbc7a98c40f1a8eaa51f47b7815a08d0c27693e",
    ),
    (
        "NormalTangentMirrorTest/glTF-Binary/NormalTangentMirrorTest.glb",
        "8d2938581e58a4cec68a1615f0cee214dacdd94159152b5a56700a553020df5e",
        "70ad79a458639c5b97f0d5deb004d942e8ead9a9edc27f4ac9f2a9bb1db2ff48",
    ),
    (
        "NormalTangentTest/glTF-Binary/NormalTangentTest.glb",
        "fa9357645ceba5d564c8f866f5cc24c398b77bfe68beb592b9c17da2692a5665",
        "6c7ba2ef628f0c29d797f98a02470064f8764788795370a87ea3fd983b88efa9",
    ),
    (
        "OrientationTest/glTF-Binary/OrientationTest.glb",
        "a4e10e9566d41e27b0ddf8c7158717d7ca2088d41ac452e7c6a97a7b0454d799",
        "7432901c0cc463203410b22f73c2625fe7dcda1cacd612f04d47aab95a658da2",
    ),
    (
        "SimpleSkin/glTF/SimpleSkin.gltf",
        "ad0927b2452025a94cc4cb101abb396f80c2e8e4740ae9053fb9c3579e21a814",
        "669c8e1e790ea31ec6edd887e4158c2bb76d1058a49f8e4413d39a53d3ccbfbf",
    ),
];

fn sample_dir(dir: &str) -> std::path::PathBuf {
    match dir {
        "fixtures" => common::fixture(""),
        model => common::samples().join(model),
    }
}

#[test]
fn default_settings_keep_artifacts_byte_identical() {
    let settings = GltfImporter.default_settings();
    let jobs = jobs(2);
    let mut got = Vec::new();
    for dir in [
        "fixtures/light.gltf",
        "fixtures/two_nodes.gltf",
        "fixtures/two_nodes_reordered.gltf",
        "AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb",
        "BoomBox/glTF-Binary/BoomBox.glb",
        "Box/glTF-Binary/Box.glb",
        "FlightHelmet/glTF/FlightHelmet.gltf",
        "Fox/glTF-Binary/Fox.glb",
        "MetalRoughSpheres/glTF-Binary/MetalRoughSpheres.glb",
        "MetalRoughSpheresNoTextures/glTF-Binary/MetalRoughSpheresNoTextures.glb",
        "NormalTangentMirrorTest/glTF-Binary/NormalTangentMirrorTest.glb",
        "NormalTangentTest/glTF-Binary/NormalTangentTest.glb",
        "OrientationTest/glTF-Binary/OrientationTest.glb",
        "SimpleSkin/glTF/SimpleSkin.gltf",
    ] {
        let (folder, file) = dir.rsplit_once('/').unwrap();
        let base = match folder.split_once('/') {
            Some((model, variant)) => sample_dir(model).join(variant),
            None => sample_dir(folder),
        };
        let out = import(&base, file, &settings, &jobs, &NoDerivedCache).unwrap();
        let bytes = std::fs::read(base.join(file)).unwrap();
        // A fixed platform string, so the pin holds on every OS.
        let key = import_key("gltf", PINNED_VERSION, &[0; 32], "linux", &settings, &bytes);
        got.push((dir.to_owned(), artifacts_hash(&out), key.to_string()));
    }
    println!("{got:#?}");
    assert_eq!(got.len(), PINS.len());
    for ((dir, hash, key), (pin_dir, pin_hash, pin_key)) in got.iter().zip(PINS) {
        assert_eq!(dir, pin_dir);
        assert_eq!(
            hash, pin_hash,
            "{dir}: artifacts changed under default settings"
        );
        assert_eq!(key, pin_key, "{dir}: the import key's settings changed");
    }
}

fn meshes(out: &ImportOutput) -> Vec<(String, MeshData)> {
    out.artifacts
        .iter()
        .filter(|(k, _)| k.starts_with("mesh/"))
        .map(|(k, a)| (k.clone(), decode(&a.bytes).unwrap()))
        .collect()
}

/// The default settings with `extra` on top.
fn with(extra: serde_json::Value) -> serde_json::Value {
    let mut s = GltfImporter.default_settings();
    for (k, v) in extra.as_object().unwrap() {
        s[k] = v.clone();
    }
    s
}

fn fox() -> std::path::PathBuf {
    common::samples().join("Fox/glTF-Binary")
}

#[test]
fn skinned_mesh_keeps_weights_after_split() {
    let jobs = jobs(4);
    let source = import(
        &fox(),
        "Fox.glb",
        &GltfImporter.default_settings(),
        &jobs,
        &NoDerivedCache,
    )
    .unwrap();
    let settings = with(serde_json::json!({ "uv1": "generate" }));
    let out = import(&fox(), "Fox.glb", &settings, &jobs, &NoDerivedCache).unwrap();
    let (before, after) = (meshes(&source), meshes(&out));
    assert_eq!(before.len(), after.len());
    for ((name, a), (_, b)) in before.iter().zip(&after) {
        assert!(!a.joints.is_empty(), "{name} is skinned");
        // The Fox is a triangle soup (no shared vertices), so a split never needs a new vertex.
        assert!(b.positions.len() >= a.positions.len(), "{name}");
        assert_eq!(b.uv1.len(), b.positions.len());
        let corners = |m: &MeshData| -> Vec<([u16; 4], [u32; 4], [u32; 3])> {
            m.indices
                .iter()
                .map(|&i| {
                    let i = i as usize;
                    (
                        m.joints[i],
                        m.weights[i].map(f32::to_bits),
                        m.positions[i].map(f32::to_bits),
                    )
                })
                .collect()
        };
        assert_eq!(
            corners(a),
            corners(b),
            "{name}: every corner keeps its joints and weights"
        );
    }
    assert!(
        out.notes.iter().any(|n| n.contains(": uv1 generated (")),
        "{:?}",
        out.notes
    );
    assert!(!out.uv_provenance.is_empty());
}

#[test]
fn generated_uvs_are_identical_across_thread_counts() {
    let settings = with(serde_json::json!({ "uvs": "regenerate", "uv1": "generate" }));
    let one = import(&fox(), "Fox.glb", &settings, &jobs(1), &NoDerivedCache).unwrap();
    let eight = import(&fox(), "Fox.glb", &settings, &jobs(8), &NoDerivedCache).unwrap();
    assert_eq!(artifacts_hash(&one), artifacts_hash(&eight));
    assert_eq!(one.notes, eight.notes);
    assert_eq!(one.uv_provenance, eight.uv_provenance);
}

#[test]
fn import_report_names_the_generated_sets() {
    let mut p = common::Project::new();
    p.sample("Box", "glTF-Binary", "Box.glb");
    let rel = Path::new("Box/glTF-Binary/Box.glb");
    let sidecar = p.dir.path().join("Box/glTF-Binary/Box.glb.import.ron");
    let text = std::fs::read_to_string(&sidecar).unwrap();
    let text = text.replace(
        "\"meshlets\": \"auto\"",
        "\"meshlets\": \"auto\", \"uv1\": \"generate\"",
    );
    assert!(text.contains("uv1"), "{text}");
    std::fs::write(&sidecar, text).unwrap();
    let first = p.db.import(rel).unwrap();
    assert!(!first.cached);
    assert_eq!(first.notes.len(), 1, "{:?}", first.notes);
    assert!(
        first.notes[0].starts_with("mesh/Mesh/0: uv1 generated ("),
        "{:?}",
        first.notes
    );
    let again = p.db.import(rel).unwrap();
    assert!(again.cached);
    assert_eq!(
        again.notes, first.notes,
        "a cache hit reports the same notes"
    );
    let reference = common::Project::sub(&again, "mesh/Mesh/0");
    let provenance =
        p.db.uv_provenance(&reference)
            .unwrap()
            .expect("uv1 was generated");
    assert_eq!(provenance.uv1, Some(concordia_assets::UvGeneration::Filled));
    assert_eq!(provenance.uv0, None);
}

#[test]
fn gltf_importer_version_is_12() {
    assert_eq!(GltfImporter.version(), 12);
}

/// What `asset.unwrap` does to a real model (M15 15.4c): the edited settings import into the DDC
/// first, so the re-import after the sidecar is written is a cache hit that leaves the written
/// text exactly as it was (an undo then restores the old text without a conflict).
#[test]
fn unwrap_settings_import_before_the_sidecar_is_written() {
    use concordia_assets::{Sidecar, Uv1Mode, UvEdit};
    let mut p = common::Project::new();
    let report = p.sample("Box", "glTF-Binary", "Box.glb");
    let rel = Path::new("Box/glTF-Binary/Box.glb");
    let path = p.dir.path().join("Box/glTF-Binary/Box.glb.import.ron");
    let mut sidecar = Sidecar::read(&path).unwrap();
    let edit = UvEdit {
        uv1: Some(Uv1Mode::Generate),
        ..UvEdit::default()
    };
    edit.apply(&mut sidecar.settings).unwrap();
    p.db.import_with_settings(report.id, &sidecar.settings)
        .unwrap();
    let part = common::Project::sub(&report, "mesh/Mesh/0");
    assert!(
        p.db.load_mesh(&part).unwrap().uv1.is_empty(),
        "the loaded mesh is unchanged until the sidecar is written"
    );
    let text = concordia_scene::write_document(&sidecar).unwrap();
    std::fs::write(&path, &text).unwrap();
    let after = p.db.import(rel).unwrap();
    assert!(after.cached, "the re-import is a cache hit");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        text,
        "the text stays"
    );
    assert!(
        !p.db.load_mesh(&part).unwrap().uv1.is_empty(),
        "uv1 generated"
    );
}
