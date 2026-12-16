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
const PINS: [(&str, &str, &str); 14] = [
    (
        "fixtures/light.gltf",
        "ef0af47c1223cb1078d0bf5705397d3e7d9eeeb404c3b86cd9f1ffc32af708a8",
        "f09382f020240767d87230f5efa8fc8c52c4e6b52ddaf2216cb1d54c89e07e96",
    ),
    (
        "fixtures/two_nodes.gltf",
        "eb055d2ba4850715c6eb902686840f7d60b4816173caa33fd82cceae6ba0713e",
        "9449bf97c1511e439bc08b283f32dce46cbfcca81d31c2f6cc31799d4f94612f",
    ),
    (
        "fixtures/two_nodes_reordered.gltf",
        "1e2b1edaada681fc9f3d8f426800d35159c2d3c3a1443efefca29bd658c651e4",
        "3ebe5d69ef7764d295ce5d78af8f029ced722d30752168026fd6260b624e2ea2",
    ),
    (
        "AlphaBlendModeTest/glTF-Binary/AlphaBlendModeTest.glb",
        "3ecddd5bd863f406d88ec751dcf995b0c66311e66417e727b83bac152679144c",
        "d464cc5935602ef6e0c98fdb5aaf613c318a22e6810551bf2cd3417e8d3918b6",
    ),
    (
        "BoomBox/glTF-Binary/BoomBox.glb",
        "659cd1589ec752a9012c4d7f5e2bbe89a08fb6305331af45ffe85da93c30aa7d",
        "3b71c52b7b593ca7afb8c3b4b393b9d64735d213ddea8ecc24bc06e2b1263699",
    ),
    (
        "Box/glTF-Binary/Box.glb",
        "b39cda48ab9743c347aea0c39e91a4970f98a4ca19230bfb96f480f8b46dd674",
        "8075c0f27b9afb8df801d80c525c5813cb7c039142b69d9d3c9b35d10f787d88",
    ),
    (
        "FlightHelmet/glTF/FlightHelmet.gltf",
        "3097ca42583a6ba8515586b25150dce59f0700298b148603885bc9a82c5f6e8e",
        "af5744f0086525953473eb80210d830fac6784367ceffadafd289e6a8221b0fc",
    ),
    (
        "Fox/glTF-Binary/Fox.glb",
        "fd94595495f3fd79353020f36c74f02e99130c1c084426c88168185f8eddaeb1",
        "07174632581ac3dd7b64be2b8b8dbb8d2b7243ea80e11e19783b2477b79cf013",
    ),
    (
        "MetalRoughSpheres/glTF-Binary/MetalRoughSpheres.glb",
        "1ee06803ab3b1cb284ef001bd8e2bbfc0f3cb1161d61f508d2ff685ea6643b36",
        "b709ab451b1d91b4fdb94a2ca43b8581387bab1695fde8f13cc7f0da4d3f513f",
    ),
    (
        "MetalRoughSpheresNoTextures/glTF-Binary/MetalRoughSpheresNoTextures.glb",
        "0834dbdf93f01a26b7df4aea75ed07c8863d1da423830b78f55c847d51c2fd3d",
        "bbbcecf3da2ec8023ad5bb57aff44acaa8e9a9779eeeed7228532c1ea258810f",
    ),
    (
        "NormalTangentMirrorTest/glTF-Binary/NormalTangentMirrorTest.glb",
        "9508fdbf7ed9ac1b7b59585c017a8d9f66c2ceef47e2217dc19823ccf612e549",
        "aa2475e92a6089ed223f0e9c1f2700db6438d02a17f8bd7bab453b2a952b80eb",
    ),
    (
        "NormalTangentTest/glTF-Binary/NormalTangentTest.glb",
        "42df115898a8494dc4c8f94a0e92f5adab87482dda9848fde4c65575e2167d1d",
        "f1222b3c22ac76f133a63a0238d1a4d09e0102f8215d308539d74db84bd6ac28",
    ),
    (
        "OrientationTest/glTF-Binary/OrientationTest.glb",
        "5f49bf3b0759cdbab00823b8aac3ea1c2a37a51999fee132fdde2be5602f0667",
        "a818f30d21a29faa9d903cc74bdac6a66121b8447ebe05a753753c2b74a76e0c",
    ),
    (
        "SimpleSkin/glTF/SimpleSkin.gltf",
        "1d412a032853779430ba2370ee100fe1009377385ed58a6d2c0fdde75665dda0",
        "d8b1e7fedae55c2bc8049371453ef7fdd809bd197b1f4b62c58b86396fc60d43",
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
        let key = import_key("gltf", PINNED_VERSION, "linux", &settings, &bytes);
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
fn gltf_importer_version_is_9() {
    assert_eq!(GltfImporter.version(), 9);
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
