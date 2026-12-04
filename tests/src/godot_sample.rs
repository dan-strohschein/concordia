//! The Godot sample (M5 5.3, ADR-0126): `examples/godot-sample`, an MIT Godot 4.7 mini-level that
//! `tools/fixtures/godot/make_sample.py` writes. Its binary assets come from `concordia-gen` here
//! ([`write_assets`], run by the `godot_sample_build` tool); the text files are the script's. The
//! oracle captures (`tests/fixtures/godot/oracle`) come from `tools/godot-oracle` run against it.

use std::path::{Path, PathBuf};

use concordia_gen::glb::{GlbModel, write_glb_model};
use concordia_gen::{GenContext, ProviderRegistry};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::fixtures_lock::SetSpec;
use crate::rig_fixtures;

/// The sample, relative to the repository root.
pub const SAMPLE: &str = "examples/godot-sample";
/// Its manifest of generated files, relative to the sample.
pub const MANIFEST: &str = "GENERATED.ron";
/// The committed oracle captures, relative to the repository root.
pub const ORACLE: &str = "tests/fixtures/godot/oracle";
/// The command that regenerates the sample and its captures.
pub const REGENERATE: &str = "just godot-sample";

/// The lock's sets: the sample (from the generator) and its captures (from the sample and harness).
pub const LOCK_SETS: [SetSpec; 2] = [
    SetSpec {
        name: "godot-sample",
        regenerate: REGENERATE,
        inputs: &[
            "tools/fixtures/godot/make_sample.py",
            "tests/tools/godot_sample_build.rs",
            "tests/src/godot_sample.rs",
            "tests/src/rig_fixtures.rs",
        ],
        outputs: &[SAMPLE],
    },
    SetSpec {
        name: "godot-oracle-sample",
        regenerate: REGENERATE,
        inputs: &[
            SAMPLE,
            "tools/godot-oracle/oracle.gd",
            "tools/godot-oracle/sample_capture.gd",
            "tools/godot-oracle/run.sh",
            "tools/godot-oracle/anim_tree.spec.json",
        ],
        outputs: &[ORACLE],
    },
];

/// The sample's root.
pub fn root() -> PathBuf {
    crate::repo_root().join(SAMPLE)
}

/// One generated file: where it is and what made it (its licence provenance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GeneratedFile {
    /// Path relative to the sample.
    pub path: String,
    /// What made it (`make_sample.py`, or `concordia-gen <provider>`).
    pub source: String,
}

/// `GENERATED.ron`: every file the generator wrote (Godot's sidecars aside).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The generator script.
    pub generator: String,
    /// The licence of everything listed.
    pub license: String,
    /// The files, sorted by path.
    pub files: Vec<GeneratedFile>,
}

impl Manifest {
    /// Reads `<sample>/GENERATED.ron`.
    pub fn read(sample: &Path) -> Result<Self, String> {
        let path = sample.join(MANIFEST);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{MANIFEST}: {e}"))?;
        concordia_scene::read_document(&text).map_err(|e| format!("{MANIFEST}: {e}"))
    }
}

/// One binary asset: its path in the sample, the provider, the request and the seed.
struct Asset {
    path: String,
    provider: &'static str,
    request: Value,
    seed: u64,
}

/// The sample's `concordia-gen` assets: meshes, textures and sounds (the mannequin aside).
fn assets() -> Vec<Asset> {
    let mesh = |path: &str, request: Value| Asset {
        path: format!("assets/{path}.glb"),
        provider: "mesh",
        request,
        seed: 0,
    };
    let texture = |path: &str, request: Value, seed| Asset {
        path: format!("textures/{path}.png"),
        provider: "texture",
        request,
        seed,
    };
    vec![
        mesh("ground", json!({"Box": {"size": [24.0, 0.5, 24.0]}})),
        mesh("crate", json!({"Box": {"size": [1.0, 1.0, 1.0]}})),
        mesh("wall", json!({"Box": {"size": [6.0, 3.0, 0.5]}})),
        mesh("door", json!({"Box": {"size": [2.0, 2.6, 0.2]}})),
        mesh(
            "pillar",
            json!({"Cylinder": {"radius": 0.4, "height": 3.0, "segments": 16}}),
        ),
        mesh(
            "boulder",
            json!({"Sphere": {"radius": 0.8, "segments": 16, "rings": 8}}),
        ),
        mesh(
            "gem",
            json!({"Lathe": {"profile": [[0.0, 0.0], [0.25, 0.3], [0.0, 0.6]], "segments": 6}}),
        ),
        texture(
            "ground_albedo",
            json!({"size": 128, "pattern": {"Noise": {"kind": "Value", "cells": 8, "octaves": 3}},
                   "colors": [[52, 78, 40, 255], [104, 132, 70, 255]]}),
            11,
        ),
        texture(
            "crate_albedo",
            json!({"size": 64, "pattern": {"Checker": {"cells": 4}},
                   "colors": [[120, 84, 48, 255], [160, 116, 70, 255]]}),
            0,
        ),
        texture(
            "rock_albedo",
            json!({"size": 128, "pattern": {"Noise": {"kind": "Worley", "cells": 8, "octaves": 2}},
                   "colors": [[90, 88, 84, 255], [150, 146, 138, 255]]}),
            7,
        ),
        texture(
            "spark",
            json!({"size": 32, "pattern": "Flat", "colors": [[255, 220, 120, 0], [255, 220, 120, 255]],
                   "mask": "Radial"}),
            0,
        ),
        Asset {
            path: "sounds/pickup.wav".to_owned(),
            provider: "sfx",
            request: json!({"preset": "pickup"}),
            seed: 5,
        },
    ]
}

/// The skinned character's path in the sample (M12's mannequin: idle and walk clips).
pub const CHARACTER: &str = "assets/mannequin.glb";

/// Writes every binary asset under `sample`; the manifest entries for them, sorted by path.
pub fn write_assets(sample: &Path) -> Result<Vec<GeneratedFile>, String> {
    let registry = ProviderRegistry::procedural();
    let mut out = Vec::new();
    for asset in assets() {
        let provider = registry
            .get(asset.provider)
            .ok_or_else(|| format!("no concordia-gen provider {}", asset.provider))?;
        let made = provider
            .generate(&asset.request, asset.seed, &GenContext::new(sample))
            .map_err(|e| format!("{}: {e}", asset.path))?;
        write(sample, &asset.path, &made.bytes)?;
        out.push(GeneratedFile {
            source: format!("concordia-gen {} {}", asset.provider, asset.request),
            path: asset.path,
        });
    }
    write(sample, CHARACTER, &character_glb()?)?;
    out.push(GeneratedFile {
        path: CHARACTER.to_owned(),
        source: "concordia-gen glb::write_glb_model (concordia-tests rig_fixtures::mannequin, \
                 untextured)"
            .to_owned(),
    });
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// M12's mannequin without its embedded palette, which Godot's import would extract into an
/// extra PNG beside it; the sample gives it a material instead.
fn character_glb() -> Result<Vec<u8>, String> {
    let character = rig_fixtures::mannequin();
    let error = |e: concordia_gen::GenError| format!("{CHARACTER}: {e}");
    let (skin, mesh) = (
        character.skin().map_err(error)?,
        character.mesh().map_err(error)?,
    );
    write_glb_model(&GlbModel {
        mesh: &mesh,
        skin: Some(&skin),
        clips: &character.clips,
        base_color: None,
    })
    .map_err(error)
}

fn write(sample: &Path, relative: &str, bytes: &[u8]) -> Result<(), String> {
    let path = sample.join(relative);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("{relative}: {e}"))
}
