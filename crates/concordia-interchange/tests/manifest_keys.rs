//! M21 21.25: an import writes `[input] map` and `[physics] layer_pairs` into the project's
//! `concordia.toml` (the file as it stands, comments kept) instead of leaving them to an agent,
//! inside the import's one transaction, so `txn.undo` restores the file.

mod common;

use std::sync::Arc;

use common::*;
use concordia_api::{Engine, EngineConfig};
use concordia_interchange::lower::{MANIFEST, PlannedContent, TomlKey, set_keys};
use concordia_interchange::*;
use serde_json::json;

const ACTOR: &str = "agent:porter#1";
const DEST: &str = "imported/game";
const BEFORE: &str =
    "# my game\n[project]\nname = \"g\" # kept\n\n[physics]\ngravity = [0.0, -9.81, 0.0]\n";

/// A document with one input action and two colliding layer pairs (one past the engine's 16).
fn settings_doc() -> IxDocument {
    let mut d = doc();
    d.input.push(IxInputAction {
        name: "jump".into(),
        deadzone: None,
        bindings: vec![IxInputBinding::Key {
            code: "Space".into(),
            modifiers: Vec::new(),
        }],
    });
    d.physics.layer_pairs = vec![[0, 0], [0, 2], [3, 20]];
    d.scenes
        .push(scene("godot:level", vec![node("root", None)]));
    d
}

fn keys(plan: &ImportPlan) -> &[TomlKey] {
    let file = plan
        .files
        .iter()
        .find(|f| f.path == MANIFEST)
        .expect("concordia.toml planned");
    match &file.content {
        PlannedContent::TomlKeys(keys) => keys,
        other => panic!("concordia.toml should set keys, not {other:?}"),
    }
}

#[test]
fn lowering_plans_input_and_layer_pair_keys_without_needs_agent() {
    let source = tempfile::tempdir().unwrap();
    let plan = lower(&settings_doc(), &opts(DEST, source.path())).unwrap();
    let keys = keys(&plan);
    let find = |t: &str, k: &str| {
        keys.iter()
            .find(|x| x.table == t && x.key == k)
            .unwrap_or_else(|| panic!("no [{t}] {k}: {keys:?}"))
            .value
            .clone()
    };
    assert_eq!(
        find("input", "map"),
        toml::Value::String(format!("{DEST}/project.input.ron"))
    );
    assert_eq!(
        find("physics", "layer_pairs").to_string(),
        "[[0, 0], [0, 2]]"
    );
    let e = &plan.report.entries;
    assert!(
        !e.iter().any(|x| x.severity == Severity::NeedsAgent
            && (x.feature == "input_map" || x.feature == "layer_pairs")),
        "{e:#?}"
    );
    assert!(
        e.iter()
            .any(|x| x.feature == "manifest:input.map" && x.severity == Severity::Info)
    );
    assert!(
        e.iter()
            .any(|x| x.feature == "layer_pairs" && x.severity == Severity::Dropped),
        "a pair past layer 16 is reported"
    );
}

#[test]
fn set_keys_keeps_comments_and_replaces_in_place() {
    let keys = vec![
        TomlKey {
            table: "physics".into(),
            key: "layer_pairs".into(),
            value: toml::Value::Array(vec![toml::Value::Array(vec![0.into(), 1.into()])]),
        },
        TomlKey {
            table: "input".into(),
            key: "map".into(),
            value: "a/b.input.ron".into(),
        },
    ];
    let once = set_keys(BEFORE, &keys).unwrap();
    assert!(
        once.starts_with("# my game\n[project]\nname = \"g\" # kept\n"),
        "{once}"
    );
    assert!(
        once.contains("gravity = [0.0, -9.81, 0.0]\nlayer_pairs = [[0, 1]]"),
        "{once}"
    );
    assert!(once.contains("[input]\nmap = \"a/b.input.ron\""), "{once}");
    assert_eq!(
        set_keys(&once, &keys).unwrap(),
        once,
        "setting again changes nothing"
    );
    let parsed: toml::Table = toml::from_str(&once).unwrap();
    assert_eq!(parsed["project"]["name"].as_str(), Some("g"));
    assert!(
        set_keys("physics = 3\n", &keys).is_err(),
        "a key that isn't a table is refused"
    );
    assert!(set_keys("[broken", &keys).is_err());
}

#[test]
fn import_run_writes_the_manifest_keys_and_undo_restores_it() {
    let project = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join(MANIFEST), BEFORE).unwrap();
    std::fs::write(
        source.path().join("interchange.json"),
        to_json(&settings_doc()).unwrap(),
    )
    .unwrap();
    let mut config = EngineConfig::new(project.path());
    config.modules = vec![Arc::new(ImportModule::new())];
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let main = json!({"path": "scenes/main.scene.ron", "name": "Main", "actor": ACTOR});
    engine.call(session, "scene.new", main).unwrap();
    engine
        .call(session, "scene.save", json!({"actor": ACTOR}))
        .unwrap();
    let params = json!({
        "format": "interchange",
        "source": source.path().to_string_lossy(),
        "dest": DEST,
        "actor": ACTOR,
    });
    engine.call(session, "import.run", params).unwrap();
    let after = std::fs::read_to_string(project.path().join(MANIFEST)).unwrap();
    let parsed: toml::Table = toml::from_str(&after).unwrap();
    assert_eq!(
        parsed["input"]["map"].as_str(),
        Some(format!("{DEST}/project.input.ron").as_str())
    );
    assert_eq!(
        parsed["physics"]["layer_pairs"].to_string(),
        "[[0, 0], [0, 2]]"
    );
    assert!(
        after.contains("# my game") && after.contains("# kept"),
        "{after}"
    );
    assert!(
        project
            .path()
            .join(DEST)
            .join("project.input.ron")
            .is_file()
    );
    engine
        .call(session, "txn.undo", json!({"actor": ACTOR}))
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(project.path().join(MANIFEST)).unwrap(),
        BEFORE,
        "undo restores the manifest"
    );
}
