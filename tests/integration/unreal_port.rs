//! M5 5.12: BP_Door, translated from the Unreal sample's Blueprint through the `translate.*`
//! tools (`examples/unreal-sample-port`), checked against its oracle replay: a trace of the
//! documented Timeline and SetRelativeRotation semantics until the PIE trace replaces it.

use concordia_api::{Engine, EngineConfig};
use concordia_app::Project;
use concordia_tests::{read_repo_file, repo_root};
use serde_json::{Value, json};

const ACTOR: &str = "agent:porter#1";
const EXAMPLE: &str = "examples/unreal-sample-port";
const UNIT: &str = "blueprints/BP_Door.json";
const UNIT_FILE: &str = "port/units/blueprints/BP_Door.json.unit.ron";
const GRAPH: &str = "graphs/BP_Door.graph.ron";
const PLAYTEST: &str = "port/oracle/bp_door.playtest.ron";

/// An engine on a fresh copy of the port, the door scene open.
struct Port {
    dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Port {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        concordia_tests::copy_example("unreal-sample-port", dir.path()).unwrap();
        let project = Project::load(dir.path()).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.deterministic_ids = Some(5);
        config.modules = project.modules().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut port = Self {
            dir,
            engine,
            session,
        };
        port.ok("scene.open", json!({"path": "scenes/door.scene.ron"}));
        port
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    }

    fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.dir.path().join(rel), text).unwrap();
    }
}

/// The synthetic bundle (5.10), whose `blueprints/BP_Door.json` the port translates.
fn bundle() -> String {
    repo_root()
        .join("tests/fixtures/unreal/sample.ixbundle")
        .to_string_lossy()
        .into_owned()
}

fn example(rel: &str) -> String {
    read_repo_file(&format!("{EXAMPLE}/{rel}"))
}

/// The door's yaw bar: ±0.5°, as 0.004 per quaternion component.
pub(crate) const YAW_COMPONENT_BAR: f64 = 0.004;

#[test]
fn committed_bp_door_graph_passes_replay() {
    let worst = committed_bp_door_worst_difference();
    assert!(
        worst <= YAW_COMPONENT_BAR,
        "worst component difference {worst}"
    );
}

/// BP_Door's committed graph is canonical, checks, verifies against its playtest (every sample
/// asserted) and is a Verified unit; the worst quaternion component difference from the trace
/// (shared with the M5 gate, `m5_unreal_import`, which judges it).
pub(crate) fn committed_bp_door_worst_difference() -> f64 {
    let mut port = Port::new();
    let graph = example(GRAPH);
    let parsed = concordia_graph::read_graph(&graph).unwrap();
    assert_eq!(
        concordia_graph::write_graph(&parsed).unwrap(),
        graph,
        "{GRAPH} is canonical"
    );
    let checked = port.ok("graph.check", json!({"text": graph}));
    assert_eq!(checked["ok"], true, "{checked:#}");
    let verified = port.ok("translate.verify", json!({"playtest": PLAYTEST}));
    assert_eq!(verified["ok"], true, "{verified:#}");
    let assertions = verified["assertions"].as_array().unwrap();
    assert!(
        assertions.len() > 100,
        "every sample is asserted: {}",
        assertions.len()
    );
    // The gate: the door's yaw within ±0.5° of the trace (0.004 per quaternion component).
    let worst = worst_rotation_difference(assertions);
    let unit = port.ok("translate.list", json!({}));
    let door = unit["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == UNIT)
        .expect("the BP_Door unit");
    assert_eq!(door["status"], "Verified", "{door:#}");
    assert_eq!(door["playtests"], json!([PLAYTEST]));
    worst
}

/// The port's trace is the bundle's oracle (the PIE trace once recorded on the Mac).
#[test]
fn unreal_port_trace_is_the_bundles_oracle() {
    assert_eq!(
        example("port/oracle/bp_door.trace.json"),
        read_repo_file("tests/fixtures/unreal/sample.ixbundle/oracle/BP_Door.trace.json")
    );
}

/// The committed port is what the tools give: list → inspect → map → scaffold (the skeleton
/// fails checking, listing its placeholders) → the translated graph → oracle → mark → verify.
#[test]
fn unreal_port_bp_door_through_the_translate_tools() {
    let mut port = Port::new();
    port.write(
        UNIT_FILE,
        "(id: \"blueprints/BP_Door.json\", language: Blueprint, source: \"blueprints/BP_Door.json\", status: Untranslated)",
    );
    let listed = port.ok("translate.list", json!({}));
    assert_eq!(listed["units"][0]["status"], "Untranslated", "{listed:#}");

    let source = bundle();
    let model = port.ok(
        "translate.inspect",
        json!({"source": source, "script": UNIT}),
    )["blueprint"]
        .clone();
    assert_eq!(model["timelines"][0]["name"], "OpenTimeline", "{model:#}");
    let keys: Vec<String> = model["nodes"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let mut unmapped = Vec::new();
    for key in keys.iter().filter(|k| !k.starts_with("self::")) {
        let entry = port.ok("translate.map", json!({"k2": key}))["k2"][0].clone();
        if entry["graph_node"].is_null() {
            unmapped.push(key.clone());
        }
    }
    assert_eq!(
        unmapped,
        ["K2Node_Timeline"],
        "the timeline needs the agent"
    );

    let scaffold = port.ok(
        "translate.scaffold",
        json!({"source": source, "script": UNIT}),
    );
    assert_eq!(scaffold["files"][0]["path"], GRAPH);
    let skeleton = scaffold["files"][0]["text"].as_str().unwrap();
    let checked = port.ok("graph.check", json!({"text": skeleton}));
    assert_eq!(checked["ok"], false);
    let mut flagged: Vec<&str> = checked["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "placeholder")
        .filter_map(|d| d["node_id"].as_str())
        .collect();
    let mut listed: Vec<&str> = scaffold["placeholders"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["node"].as_str())
        .collect();
    flagged.sort_unstable();
    listed.sort_unstable();
    assert_eq!(flagged.len(), 2, "{checked:#}");
    assert_eq!(flagged, listed, "{checked:#}");
    port.ok(
        "translate.mark",
        json!({"unit": UNIT, "status": "Scaffolded", "actor": ACTOR}),
    );

    // The agent replaces the placeholders: the committed graph.
    let graph = port.read(GRAPH);
    assert_eq!(port.ok("graph.check", json!({"text": graph}))["ok"], true);
    port.ok(
        "translate.mark",
        json!({"unit": UNIT, "status": "Translated", "actor": ACTOR}),
    );

    let converted = port.ok(
        "translate.oracle",
        json!({"trace": {"trace": "port/oracle/bp_door.trace.json", "bindings": "port/oracle/bp_door.bindings.ron", "name": "bp_door"}, "actor": ACTOR}),
    );
    assert_eq!(converted["playtest"], PLAYTEST, "{converted:#}");
    for file in [
        "bp_door.replay.ron",
        "bp_door.playtest.ron",
        "bp_door.expected.ron",
    ] {
        let rel = format!("port/oracle/{file}");
        assert_eq!(
            port.read(&rel),
            example(&rel),
            "{rel} is what translate.oracle writes"
        );
    }
    port.ok(
        "translate.mark",
        json!({"unit": UNIT, "playtests": [PLAYTEST], "actor": ACTOR}),
    );
    assert_eq!(
        port.ok("translate.verify", json!({"playtest": PLAYTEST}))["ok"],
        true
    );
    port.ok(
        "translate.mark",
        json!({"unit": UNIT, "status": "Verified", "actor": ACTOR}),
    );
    assert_eq!(
        port.read(UNIT_FILE),
        example(UNIT_FILE),
        "the committed unit's history"
    );
}

/// The door's rotation component, read by each rotation assertion.
const ROTATION: &str = "name(\"DoorMesh\").Transform.rotation.";
/// The overlap's delivery tick and the tick before it (5.12: the 0.293° tick is the delivery's).
const DELIVERY: [u64; 2] = [65, 66];

/// The largest |engine − trace| over every rotation component the playtest asserts, comparing
/// with the trace's quaternion or its negation as the engine's `w` sign says (the assertions
/// accept either). Every rotation assertion must have read its value, the delivery ticks must be
/// among them and the door must turn, so the measure can't be vacuous.
fn worst_rotation_difference(assertions: &[Value]) -> f64 {
    let rotations: Vec<&Value> = assertions
        .iter()
        .filter(|a| {
            a["subject"]
                .as_str()
                .is_some_and(|s| s.starts_with(ROTATION))
        })
        .collect();
    let read = |a: &Value| {
        a["actual"]
            .as_f64()
            .unwrap_or_else(|| panic!("no value read for {}", a["assertion"]))
    };
    let w_sign = |tick: &Value| {
        let w = rotations
            .iter()
            .find(|a| &a["tick"] == tick && a["subject"] == format!("{ROTATION}w"))
            .unwrap_or_else(|| panic!("no w at tick {tick}"));
        read(w).signum()
    };
    for tick in DELIVERY {
        assert!(
            rotations.iter().any(|a| a["tick"] == tick),
            "tick {tick} is compared"
        );
    }
    let turned = rotations
        .iter()
        .filter_map(|a| a["expected"].as_f64())
        .filter(|e| *e < 0.9)
        .fold(0.0f64, |m, e| m.max(e.abs()));
    assert!(turned > 0.4, "the trace opens the door: {turned}");
    rotations
        .iter()
        .map(|a| (read(a) - w_sign(&a["tick"]) * a["expected"].as_f64().unwrap()).abs())
        .fold(0.0f64, f64::max)
}
