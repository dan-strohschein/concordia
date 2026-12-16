//! A text `.gltf`'s external buffers and images (M21 21.1): named by `companions` from its
//! bytes, read beside it (`..` within the project), part of its import key and watched.

mod common;

use std::path::{Path, PathBuf};

use common::Project;
use concordia_assets::{AssetError, Importer};
use concordia_import_gltf::GltfImporter;

/// The hand-made model with an external buffer and texture (a fixture Godot project's files).
fn external() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/godot/external_gltf")
}

/// A project holding the fixture's `models/` and `textures/`.
fn project() -> Project {
    let p = Project::new();
    for rel in ["models/tri.gltf", "models/tri+data.bin", "textures/tri.png"] {
        let to = p.dir.path().join(rel);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(external().join(rel), to).unwrap();
    }
    p
}

/// A minimal glTF naming `buffers` and `images` by URI.
fn gltf_naming(buffers: &[&str], images: &[&str]) -> Vec<u8> {
    let buffers: Vec<_> = buffers
        .iter()
        .map(|u| serde_json::json!({"byteLength": 4, "uri": u}))
        .collect();
    let images: Vec<_> = images
        .iter()
        .map(|u| serde_json::json!({"uri": u}))
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "asset": {"version": "2.0"},
        "buffers": buffers,
        "images": images,
    }))
    .unwrap()
}

#[test]
fn external_buffer_and_texture_import_with_the_model() {
    let mut p = project();
    let report = p.db.import(Path::new("models/tri.gltf")).unwrap();
    for sub in ["mesh/tri/0", "material/red", "texture/tri"] {
        Project::sub(&report, sub);
    }
}

#[test]
fn companions_are_the_relative_uris_decoded_once_each() {
    let bytes = gltf_naming(
        &[
            "a%20b.bin",
            "data:application/octet-stream;base64,AAAAAA==",
            "a%20b.bin",
        ],
        &[
            "../textures/t.png",
            "./t2.png",
            "https://example.com/t.png",
            "/abs/t.png",
            "C:/t.png",
            "",
        ],
    );
    assert_eq!(
        GltfImporter.companions(Path::new("m/x.gltf"), &bytes),
        ["a b.bin", "../textures/t.png", "./t2.png"]
    );
}

#[test]
fn a_glb_or_unreadable_bytes_name_no_companions() {
    let glb = minimal_glb();
    assert!(GltfImporter.companions(Path::new("x.glb"), &glb).is_empty());
    assert!(
        GltfImporter
            .companions(Path::new("x.gltf"), b"not json")
            .is_empty()
    );
}

/// The smallest GLB: a header and a JSON chunk with no buffers or images.
fn minimal_glb() -> Vec<u8> {
    let mut json = br#"{"asset":{"version":"2.0"}}"#.to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() as u32;
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out
}

#[test]
fn editing_an_external_buffer_changes_the_key_and_reimports() {
    let mut p = project();
    let id = p.db.import(Path::new("models/tri.gltf")).unwrap().id;
    let key = p.db.source_key(id).unwrap();
    let bin = p.dir.path().join("models/tri+data.bin");
    let mut bytes = std::fs::read(&bin).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&bin, bytes).unwrap();
    assert_ne!(p.db.source_key(id).unwrap(), key, "the buffer is keyed");
    assert_eq!(p.db.on_files_changed(&[bin]), vec![id], "and watched");
}

#[test]
fn a_uri_climbing_out_of_the_project_is_refused_by_name() {
    let mut p = project();
    let text = std::fs::read_to_string(p.dir.path().join("models/tri.gltf")).unwrap();
    let text = text.replace("../textures/tri.png", "../../outside.png");
    std::fs::write(p.dir.path().join("models/tri.gltf"), text).unwrap();
    let err = p.db.import(Path::new("models/tri.gltf")).unwrap_err();
    assert!(
        matches!(&err, AssetError::Escapes { name, .. } if name == "../../outside.png"),
        "{err}"
    );
    assert!(err.to_string().contains("outside.png"), "{err}");
}

#[test]
fn a_missing_external_buffer_is_named_in_the_error() {
    let mut p = project();
    std::fs::remove_file(p.dir.path().join("models/tri+data.bin")).unwrap();
    let err = p.db.import(Path::new("models/tri.gltf")).unwrap_err();
    assert!(err.to_string().contains("tri+data.bin"), "{err}");
}
