//! The Godot sample's port for the M5 gate (5.8): a fresh copy of `examples/godot-sample-port`
//! with the translated module (`grove-port`, built by `just native-fixtures`) in `build/`, the
//! sample imported through `import.run` as `agent:gate` with the scripts attached through their
//! units, and the sample's scripted walk as key presses.

#![allow(dead_code, reason = "each gate test uses only some helpers")]

use std::path::Path;

use concordia_input::{Binding, InputMap};
use serde_json::{Value, json};

use super::lamplight::{ACTOR, Town as Session};

/// Where the import writes, and the sample's level there.
pub const DEST: &str = "imported/sample";
pub const SCENE: &str = "imported/sample/scenes/grove.scene.ron";
/// The trace's playtest and replay (`translate.oracle`), committed in the port.
pub const PLAYTEST: &str = "port/oracle/walk.playtest.ron";
/// The sample's scripted input (`mover.gd`'s `input_path`).
const WALK: &str = "examples/godot-sample/input/walk.inputs";
/// The scene the importing agent works in.
const START: &str = "scenes/start.scene.ron";
/// The port's example folder.
const EXAMPLE: &str = "godot-sample-port";
/// The input map the import sets in the manifest, and the bus layout the report asks for.
const INPUT_MAP: &str = "imported/sample/project.input.ron";
const BUSES: &str = "imported/sample/audio/default_bus_layout.buses.ron";
/// The import report, under [`DEST`], and the collision layer pairs it says it set.
const REPORT: &str = "import-report.ron";
const LAYER_PAIRS: &str = "[physics] layer_pairs = ";

/// A copy of the port with the sample imported and the manifest wired: ready to play.
pub async fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    concordia_tests::copy_example(EXAMPLE, root).unwrap();
    for local in ["imported", "build", "port/oracle/results"] {
        let _ = std::fs::remove_dir_all(root.join(local));
    }
    std::fs::create_dir_all(root.join("build")).unwrap();
    let module =
        concordia_tests::native_fixture_path("grove_port").unwrap_or_else(|e| panic!("{e}"));
    let file = format!("build/grove_port.{}", std::env::consts::DLL_EXTENSION);
    std::fs::copy(module, root.join(file)).unwrap();
    // The first import writes the input map and bus layout (and sets the map in the manifest);
    // the engine loads them (and with them `InputActions`, which the mover's binding needs) only
    // on restart, so it imports again.
    import(root).await;
    wire(root);
    let report = import(root).await;
    assert_eq!(report["entries"]["blocked"], 0, "{report}");
    dir
}

/// `import.run` of the sample on a fresh server as the gate's agent (an import is a command:
/// it needs an open scene, the agent's own start scene); its result.
pub async fn import(root: &Path) -> Value {
    let session = Session::connect(root, 1).await;
    if root.join(START).is_file() {
        session.ok("scene_open", json!({"path": START})).await;
    } else {
        session
            .ok(
                "scene_new",
                json!({"path": START, "name": "Start", "actor": ACTOR}),
            )
            .await;
        session.ok("scene_save", json!({"actor": ACTOR})).await;
    }
    let source = concordia_tests::repo_root().join("examples/godot-sample");
    let result = session
        .ok(
            "import_run",
            json!({"format": "godot", "source": source.to_str().unwrap(), "dest": DEST, "actor": ACTOR}),
        )
        .await;
    assert_eq!(session.errors().await, json!([]));
    session.client.shutdown().await;
    result
}

/// Checks the import wired `[input] map` and the reported `[physics] layer_pairs` into the
/// manifest itself (M21 21.25), then sets what the report still asks for: `[audio] buses`.
fn wire(root: &Path) {
    let path = root.join("concordia.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    let manifest: toml::Table = text.parse().unwrap();
    assert_eq!(
        manifest["input"]["map"].as_str(),
        Some(INPUT_MAP),
        "the import sets the input map: {text}"
    );
    let pairs: toml::Value = format!("v = {}", reported_layer_pairs(root))
        .parse::<toml::Table>()
        .unwrap()["v"]
        .clone();
    assert_eq!(
        manifest["physics"].get("layer_pairs"),
        Some(&pairs),
        "the import sets the reported layer pairs: {text}"
    );
    assert!(
        manifest["audio"].get("buses").is_none(),
        "the audio buses start unwired: {text}"
    );
    let text = text.replace("[audio]\n", &format!("[audio]\nbuses = \"{BUSES}\"\n"));
    std::fs::write(path, text).unwrap();
}

/// The `[physics] layer_pairs = …` value the import report says it set.
fn reported_layer_pairs(root: &Path) -> String {
    let report = std::fs::read_to_string(root.join(DEST).join(REPORT)).unwrap();
    let start = report
        .find(LAYER_PAIRS)
        .unwrap_or_else(|| panic!("the report names {LAYER_PAIRS}"))
        + LAYER_PAIRS.len();
    let rest = &report[start..];
    rest[..rest.find('`').expect("the value ends at its backtick")].to_owned()
}

/// A server on the imported port at `threads`, the level open.
pub async fn open(root: &Path, threads: usize) -> Session {
    let session = Session::connect(root, threads).await;
    session.ok("scene_open", json!({"path": SCENE})).await;
    session
}

/// The scripted walk as key events: `mover.gd`'s `<tick> <action> press|release` lines, each
/// action's key from the imported input map, Godot's physics tick n on the engine's tick n − 1
/// (as `translate.oracle` converts it).
pub fn walk_keys(root: &Path) -> Vec<Value> {
    let map = InputMap::parse(&std::fs::read_to_string(root.join(INPUT_MAP)).unwrap()).unwrap();
    let key = |action: &str| -> Value {
        let def = &map.actions[action];
        match def.bindings.iter().find(|b| matches!(b, Binding::Key(_))) {
            Some(Binding::Key(k)) => serde_json::to_value(k).unwrap(),
            _ => panic!("{action} has no key"),
        }
    };
    let text = std::fs::read_to_string(concordia_tests::repo_root().join(WALK)).unwrap();
    text.lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split('#').next()?.split_whitespace().collect();
            let [tick, action, verb] = words.as_slice() else {
                return None;
            };
            let tick: u64 = tick.parse().ok()?;
            let pressed = *verb == "press";
            Some(json!({"tick": tick - 1, "event": {"Key": {"key": key(action), "pressed": pressed}}}))
        })
        .collect()
}

/// Plays the scripted walk for `ticks` ticks from tick 0; the world hash.
pub async fn play(session: &mut Session, ticks: u64) -> String {
    let events = walk_keys(&session.root);
    session.ok("input_inject", json!({"events": events})).await;
    session.step(ticks).await
}
