//! M5 5.10: the synthetic Unreal bundle (`tests/fixtures/unreal/sample.ixbundle`, D11), written
//! by `tools/fixtures/unreal/make_bundle.py` with the exporter plugin's own writer.

use std::collections::BTreeSet;

use concordia_interchange::{IxCoordSys, IxSource};
use concordia_tests::fixtures_lock::FixturesLock;
use concordia_tests::repo_root;
use concordia_tests::unreal_bundle::{self, BUNDLE_SCHEMA, EDITOR, INTERCHANGE_SCHEMA, LOCK_SETS};
use serde_json::Value;
use sha2::{Digest, Sha256};

fn read(relative: &str) -> String {
    let path = unreal_bundle::root().join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn json(relative: &str) -> Value {
    serde_json::from_str(&read(relative)).unwrap_or_else(|e| panic!("{relative}: {e}"))
}

fn validator(path: &str) -> jsonschema::Validator {
    let text = std::fs::read_to_string(repo_root().join(path)).expect(path);
    let schema: Value = serde_json::from_str(&text).expect(path);
    jsonschema::draft202012::meta::validate(&schema).expect("a valid draft 2020-12 schema");
    jsonschema::draft202012::new(&schema).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn bundle_files() -> Vec<String> {
    unreal_bundle::files(&unreal_bundle::root()).expect("the bundle (run `just unreal-bundle`)")
}

#[test]
fn ixbundle_fixture_validates_against_schema() {
    let (interchange, bundle) = (validator(INTERCHANGE_SCHEMA), validator(BUNDLE_SCHEMA));
    let mut kinds = BTreeSet::new();
    for file in bundle_files().iter().filter(|f| f.ends_with(".json")) {
        let value = json(file);
        let is_level = file.starts_with("levels/");
        let schema = if is_level { &interchange } else { &bundle };
        let errors: Vec<String> = schema
            .iter_errors(&value)
            .map(|e| format!("{e} at {}", e.instance_path()))
            .collect();
        assert!(errors.is_empty(), "{file}:\n{}", errors.join("\n"));
        if is_level {
            let loaded = concordia_interchange::from_json(&read(file))
                .unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(loaded.entries.is_empty(), "{file}: {:?}", loaded.entries);
            assert!(
                matches!(loaded.document.source, IxSource::Unreal { .. }),
                "{file}"
            );
            assert_eq!(
                loaded.document.coordinate_system,
                IxCoordSys::UNREAL,
                "{file}"
            );
            kinds.insert("level".to_owned());
        } else {
            let kind = value
                .get("kind")
                .or(value.get("format"))
                .and_then(Value::as_str);
            kinds.insert(
                kind.unwrap_or_else(|| panic!("{file} has no kind"))
                    .to_owned(),
            );
        }
    }
    let want = [
        "blueprint",
        "bounds",
        "concordia-ixbundle",
        "level",
        "material",
        "material_instance",
        "mesh_info",
        "physical_material",
        "texture_info",
        "trace",
    ];
    assert_eq!(
        kinds,
        want.iter()
            .map(|k| (*k).to_owned())
            .collect::<BTreeSet<_>>()
    );
}

#[test]
fn ixbundle_manifest_lists_every_file_with_its_hash() {
    let manifest = json("bundle.json");
    let listed: Vec<&Value> = manifest["files"]
        .as_array()
        .expect("files")
        .iter()
        .collect();
    let on_disk: Vec<String> = bundle_files()
        .into_iter()
        .filter(|f| f != "bundle.json")
        .collect();
    let names: Vec<String> = listed
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        names, on_disk,
        "bundle.json lists exactly the bundle's files, sorted"
    );
    for file in &listed {
        let path = file["path"].as_str().unwrap();
        let bytes = std::fs::read(unreal_bundle::root().join(path)).unwrap();
        let hash: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(file["sha256"], hash.as_str(), "{path}");
        assert_eq!(file["size"], bytes.len(), "{path}");
        assert!(
            !file["source"].as_str().unwrap().starts_with("/Engine/"),
            "{path}"
        );
    }
    assert_eq!(manifest["exporter"]["mode"], "synthetic");
    for r in manifest["engine_refs"].as_array().unwrap() {
        assert!(r.as_str().unwrap().starts_with("/Engine/"), "{r}");
    }
    for level in manifest["levels"].as_array().unwrap() {
        let doc = json(level["file"].as_str().unwrap());
        for asset in doc["assets"].as_array().unwrap() {
            let path = asset["path"].as_str().unwrap();
            assert!(
                names.iter().any(|n| n == path),
                "{path} is used but not in the bundle"
            );
        }
    }
}

/// Every component of the level's actors, as (actor name, source type, raw).
fn components() -> Vec<(String, String, Value)> {
    let doc = json("levels/Courtyard.level.json");
    let mut out = Vec::new();
    for node in doc["scenes"][0]["nodes"].as_array().unwrap() {
        for c in node["components"].as_array().unwrap() {
            let c = &c["Unknown"];
            out.push((
                node["name"].as_str().unwrap().to_owned(),
                c["source_type"].as_str().unwrap().to_owned(),
                c["raw"].clone(),
            ));
        }
    }
    out
}

#[test]
fn ixbundle_holds_the_synthetic_courtyard() {
    let comps = components();
    let types: BTreeSet<&str> = comps.iter().map(|c| c.1.as_str()).collect();
    for want in [
        "Actor",
        "StaticMeshComponent",
        "DirectionalLightComponent",
        "PointLightComponent",
        "SpotLightComponent",
        "RectLightComponent",
        "SkyLightComponent",
        "CineCameraComponent",
        "BoxComponent",
        "AudioComponent",
        "ExponentialHeightFogComponent",
        "InstancedStaticMeshComponent",
    ] {
        assert!(types.contains(want), "no {want} in {types:?}");
    }
    let row = comps
        .iter()
        .find(|c| c.1 == "InstancedStaticMeshComponent")
        .unwrap();
    assert_eq!(
        row.2["properties"]["instances"].as_array().map(Vec::len),
        Some(4),
        "the exporter writes instance transforms (5.12)"
    );
    let simulated = comps
        .iter()
        .filter(|c| c.2["properties"]["simulate_physics"] == true)
        .count();
    assert!(simulated >= 3, "a simulated stack: {simulated}");
    let door = comps
        .iter()
        .find(|c| c.1 == "Actor" && c.2["blueprint"] == "/Game/BP_Door.BP_Door")
        .expect("a BP_Door actor");
    assert_eq!(door.0, "Door");
    let doc = json("levels/Courtyard.level.json");
    let attached = doc["scenes"][0]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "Crate_3")
        .expect("an attached actor");
    assert_eq!(
        attached["parent"],
        "unreal:/Game/Courtyard.Courtyard:PersistentLevel.Crate_2"
    );
    let blueprint = json("blueprints/BP_Door.json");
    assert!(
        blueprint["timelines"]
            .as_array()
            .is_some_and(|t| !t.is_empty())
    );
    let noise = json("materials/Materials/M_Noise.json");
    let classes: Vec<&str> = noise["graph"]["expressions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["class"].as_str().unwrap())
        .collect();
    assert!(classes.contains(&"MaterialExpressionNoise"), "{classes:?}");
    assert_eq!(
        json("materials/Materials/MI_Crate.json")["parent"],
        "/Game/Materials/M_Master.M_Master"
    );
    let land = comps
        .iter()
        .find(|c| c.1 == "Actor" && c.2.get("landscape").is_some())
        .expect("a landscape");
    let landscape = &land.2["landscape"];
    assert_eq!(landscape["resolution"], serde_json::json!([65, 65]));
    assert_eq!(landscape["layers"].as_array().unwrap().len(), 2);
    let height = unreal_bundle::root().join(landscape["heightmap"].as_str().unwrap());
    assert_eq!(std::fs::metadata(height).unwrap().len(), 65 * 65 * 2);
    let bounds = json("oracle/bounds.json");
    let measured: BTreeSet<&str> = bounds["levels"][0]["actors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    for (actor, kind, _) in &comps {
        if kind == "StaticMeshComponent" || kind == "InstancedStaticMeshComponent" {
            assert!(
                measured.contains(actor.as_str()),
                "{actor} has no oracle bounds"
            );
        }
    }
}

/// BP_Door's trace (5.12): the Godot trace's shape marked `unreal`, the overlap on one frame.
#[test]
fn ixbundle_holds_bp_door_trace() {
    let trace = json("oracle/BP_Door.trace.json");
    assert_eq!(trace["kind"], "trace");
    assert_eq!(trace["hz"], 60);
    assert_eq!(trace["frames"], 150);
    assert!(trace["unreal"].is_string() && trace.get("godot").is_none());
    let samples = trace["samples"].as_array().unwrap();
    let overlaps: Vec<u64> = samples
        .iter()
        .filter(|s| s["events"] == serde_json::json!(["overlap"]))
        .map(|s| s["frame"].as_u64().unwrap())
        .collect();
    assert_eq!(overlaps, [65]);
    let last = samples.last().unwrap();
    assert_eq!(last["frame"], 150);
    let half = std::f64::consts::FRAC_PI_4;
    let door: Vec<f64> = last["door"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let want = [0.0, 0.0, half.sin(), half.cos()];
    assert!(
        door.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6),
        "the door ends open by 90 degrees: {door:?}"
    );
}

#[test]
fn fixtures_lock_matches_exporter_sources() {
    let root = repo_root();
    let lock = FixturesLock::read(&root).expect("the fixtures lock");
    let drift: Vec<String> = LOCK_SETS
        .iter()
        .flat_map(|s| lock.drift(&root, s))
        .collect();
    assert!(drift.is_empty(), "{}", drift.join("\n"));
    for spec in &LOCK_SETS {
        assert_eq!(lock.sets[spec.name].editor, EDITOR);
    }
}

#[test]
fn unreal_fixtures_lock_hash_skips_python_caches() {
    use concordia_tests::fixtures_lock::tree_sha256;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let put = |relative: &str, bytes: &[u8]| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    put("tool/make_bundle.py", b"print()\n");
    let before = tree_sha256(root, &["tool"]).unwrap();
    put("tool/__pycache__/x.pyc", b"bytecode");
    put("tool/.pytest_cache/y", b"cache");
    assert_eq!(
        tree_sha256(root, &["tool"]).unwrap(),
        before,
        "a Python cache folder is hashed"
    );
}
