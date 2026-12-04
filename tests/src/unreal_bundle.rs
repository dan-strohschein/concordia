//! The synthetic Unreal bundle (M5 5.10, D11, ADR-0124): `tests/fixtures/unreal/sample.ixbundle`,
//! written by `tools/fixtures/unreal/make_bundle.py` with the exporter plugin's own Python writer,
//! so CI tests the Unreal importer without an editor. Its binary assets come from `concordia-gen`
//! here ([`write_assets`], run by the `unreal_bundle_build` tool).

use std::path::{Path, PathBuf};

use concordia_gen::glb::{GlbModel, GlbTexture, write_glb_model};
use concordia_gen::mesh::{MeshRequest, build};
use serde_json::{Value, json};

use crate::fixtures_lock::SetSpec;
use crate::gen_assets::{GenAsset, GeneratedFile, write_file, write_provider_assets};

/// The bundle, relative to the repository root.
pub const BUNDLE: &str = "tests/fixtures/unreal/sample.ixbundle";
/// The exporter plugin, relative to the repository root.
pub const PLUGIN: &str = "tools/unreal-exporter/ConcordiaExporter";
/// The bundle's JSON Schema (everything but the level documents), relative to the repository root.
pub const BUNDLE_SCHEMA: &str = "tools/unreal-exporter/schema/ixbundle-v1.schema.json";
/// Interchange v1's JSON Schema (the level documents), relative to the repository root.
pub const INTERCHANGE_SCHEMA: &str =
    "crates/concordia-interchange/schema/interchange-v1.schema.json";
/// The command that regenerates the bundle and its lock entry.
pub const REGENERATE: &str = "just unreal-bundle";
/// What made the bundle, as the lock records it.
pub const EDITOR: &str = "none (synthetic: tools/fixtures/unreal/make_bundle.py)";

/// The lock's set: the bundle, from the exporter's sources and the generator.
pub const LOCK_SETS: [SetSpec; 1] = [SetSpec {
    name: "unreal-bundle",
    regenerate: REGENERATE,
    inputs: &[
        PLUGIN,
        BUNDLE_SCHEMA,
        "tools/fixtures/unreal/make_bundle.py",
        "tests/tools/unreal_bundle_build.rs",
        "tests/src/unreal_bundle.rs",
        "tests/src/gen_assets.rs",
    ],
    outputs: &[BUNDLE],
}];

/// The bundle's root.
pub fn root() -> PathBuf {
    crate::repo_root().join(BUNDLE)
}

/// Every file under `dir`, relative and `/`-separated, sorted.
pub fn files(dir: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    collect(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
        if path.is_dir() {
            collect(root, &path, out)?;
        } else {
            let relative = path.strip_prefix(root).map_err(|e| e.to_string())?;
            let parts: Vec<String> = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.push(parts.join("/"));
        }
    }
    Ok(())
}

/// The provider-made assets, named by their Unreal asset name (the generator places them).
fn assets() -> Vec<GenAsset> {
    // Sizes are glTF's (+Y up, metres): an Unreal-space box X×Y×Z cm is [Y, Z, X] / 100 here.
    let mesh = |name: &str, request: Value| GenAsset {
        path: format!("{name}.glb"),
        provider: "mesh",
        request,
        seed: 0,
    };
    let texture = |name: &str, request: Value, seed| GenAsset {
        path: format!("{name}.png"),
        provider: "texture",
        request,
        seed,
    };
    vec![
        mesh("SM_Ground", json!({"Box": {"size": [40.0, 0.5, 40.0]}})),
        mesh("SM_Crate", json!({"Box": {"size": [1.0, 1.0, 1.0]}})),
        mesh("SM_Door", json!({"Box": {"size": [2.0, 2.6, 0.2]}})),
        mesh(
            "SM_Pillar",
            json!({"Cylinder": {"radius": 0.3, "height": 3.0, "segments": 16}}),
        ),
        texture(
            "T_Crate_D",
            json!({"size": 64, "pattern": {"Checker": {"cells": 4}},
                   "colors": [[120, 84, 48, 255], [160, 116, 70, 255]]}),
            0,
        ),
        texture(
            "T_Crate_N",
            json!({"size": 16, "pattern": "Flat",
                   "colors": [[128, 128, 255, 255], [128, 128, 255, 255]]}),
            0,
        ),
        texture(
            "T_Ground_D",
            json!({"size": 128, "pattern": {"Noise": {"kind": "Value", "cells": 8, "octaves": 3}},
                   "colors": [[52, 78, 40, 255], [104, 132, 70, 255]]}),
            11,
        ),
        texture(
            "T_Dirt_D",
            json!({"size": 64, "pattern": {"Noise": {"kind": "Worley", "cells": 8, "octaves": 2}},
                   "colors": [[84, 62, 40, 255], [120, 96, 70, 255]]}),
            3,
        ),
        GenAsset {
            path: "S_Chime.wav".to_owned(),
            provider: "sfx",
            request: json!({"preset": "pickup"}),
            seed: 5,
        },
    ]
}

/// The orb's mesh with the texture the glTF exporter bakes for its noise material.
const ORB: &str = "SM_Orb.glb";
/// What the orb's baked base colour is made from.
fn orb_texture_request() -> Value {
    json!({"size": 32, "pattern": {"Noise": {"kind": "Value", "cells": 4, "octaves": 2}},
           "colors": [[30, 60, 160, 255], [220, 120, 40, 255]]})
}

/// Writes every binary asset under `dir`; their manifest entries, sorted by path.
pub fn write_assets(dir: &Path) -> Result<Vec<GeneratedFile>, String> {
    let mut out = write_provider_assets(dir, &assets())?;
    write_file(dir, ORB, &orb_glb()?)?;
    out.push(GeneratedFile {
        path: ORB.to_owned(),
        source: format!(
            "concordia-gen glb::write_glb_model (mesh {{\"Sphere\": radius 0.5}}, base colour from \
             texture {})",
            orb_texture_request()
        ),
    });
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// A sphere with an embedded base-colour texture, as the glTF exporter writes a baked material.
fn orb_glb() -> Result<Vec<u8>, String> {
    let sphere = MeshRequest::Sphere {
        radius: 0.5,
        segments: 16,
        rings: 8,
    };
    let mesh = build(&sphere, 0).map_err(|e| format!("{ORB}: {e}"))?;
    let texture = baked_texture()?;
    write_glb_model(&GlbModel {
        base_color: Some(&texture),
        ..GlbModel::mesh(&mesh)
    })
    .map_err(|e| format!("{ORB}: {e}"))
}

fn baked_texture() -> Result<GlbTexture, String> {
    let registry = concordia_gen::ProviderRegistry::procedural();
    let provider = registry
        .get("texture")
        .ok_or("no concordia-gen texture provider")?;
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let made = provider
        .generate(
            &orb_texture_request(),
            9,
            &concordia_gen::GenContext::new(scratch.path()),
        )
        .map_err(|e| format!("baked texture: {e}"))?;
    let png = made.bytes;
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("baked texture: {e}"))?;
    let mut rgba = vec![
        0;
        reader
            .output_buffer_size()
            .ok_or("baked texture: too large")?
    ];
    let info = reader
        .next_frame(&mut rgba)
        .map_err(|e| format!("baked texture: {e}"))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "baked texture: {:?} {:?}, not RGBA8",
            info.color_type, info.bit_depth
        ));
    }
    rgba.truncate(info.buffer_size());
    Ok(GlbTexture {
        name: "M_Noise".to_owned(),
        width: info.width,
        height: info.height,
        rgba,
    })
}
