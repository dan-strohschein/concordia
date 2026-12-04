//! Blueprints (M5 5.12): the Blueprint model from 5.11's parse of the bundle's dump, and the
//! mechanical `.graph.ron` skeleton (mapped K2 nodes transliterated through
//! `maps/unreal-k2.map.ron`, unmapped ones as `translate.placeholder` nodes), served through the `translate.*` methods.

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule};
use concordia_graph::{Code, Input, Literal, compile_event, read_graph, write_graph};
use concordia_interchange::{IxScriptLanguage, IxScriptRef, UnitWriter};
use concordia_translate::blueprint::{BlueprintDump, BlueprintModel};
use concordia_translate::maps::K2Map;
use concordia_translate::scaffold::{Skeleton, blueprint_skeletons};
use concordia_translate::unit::TranslateUnits;
use serde_json::json;

use common::{ACTOR, Rig};

/// The synthetic bundle's folder.
fn bundle() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/unreal/sample.ixbundle")
        .to_string_lossy()
        .into_owned()
}

/// BP_Door's dump in the synthetic bundle (5.10).
fn door_text() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/unreal/sample.ixbundle/blueprints/BP_Door.json"),
    )
    .unwrap()
}

fn door() -> BlueprintDump {
    BlueprintDump::from_json("BP_Door", &door_text()).unwrap()
}

/// BP_Door's event graph skeleton.
fn skeleton() -> Skeleton {
    let mut all = blueprint_skeletons(&door(), &K2Map::builtin().unwrap()).unwrap();
    assert_eq!(all.len(), 1, "BP_Door has one graph");
    all.remove(0)
}

/// An engine with the physics module (its contact signals are what overlaps map to).
fn engine() -> (tempfile::TempDir, Engine) {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    let modules: Vec<Arc<dyn EngineModule>> = vec![Arc::new(
        concordia_physics::PhysicsModule::new(Default::default()),
    )];
    config.modules = modules;
    let engine = Engine::new(config).unwrap();
    (dir, engine)
}

/// The id of the one node whose op is `op`.
fn node_of(s: &Skeleton, op: &str) -> String {
    let found: Vec<&String> = s
        .graph
        .nodes
        .iter()
        .filter(|(_, n)| n.op == op)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(found.len(), 1, "{op}: {found:?}");
    found[0].clone()
}

#[test]
fn blueprint_model_summarises_events_variables_components_and_timelines() {
    let model = BlueprintModel::of(&door());
    assert_eq!(model.name, "BP_Door");
    assert_eq!(model.parent_class, "/Script/Engine.Actor");
    let events: Vec<(&str, Option<&str>)> = model
        .events
        .iter()
        .map(|e| (e.member.as_str(), e.component.as_deref()))
        .collect();
    assert_eq!(
        events,
        [(
            "PrimitiveComponent::OnComponentBeginOverlap",
            Some("Trigger")
        )]
    );
    assert_eq!(model.variables.len(), 1);
    assert_eq!(model.variables[0].name, "OpenAngle");
    assert_eq!(model.variables[0].default.as_deref(), Some("90.0"));
    assert_eq!(
        model.variables[0].ty, "real/double",
        "category, then sub-category"
    );
    let tree: Vec<(&str, Option<&str>)> = model
        .components
        .iter()
        .map(|c| (c.name.as_str(), c.parent.as_deref()))
        .collect();
    assert_eq!(
        tree,
        [
            ("DefaultSceneRoot", None),
            ("DoorMesh", Some("DefaultSceneRoot")),
            ("Trigger", Some("DefaultSceneRoot")),
        ]
    );
    assert_eq!(model.timelines.len(), 1);
    assert_eq!(model.timelines[0].name, "OpenTimeline");
    assert_eq!(model.timelines[0].length, 1.0);
    assert_eq!(model.timelines[0].tracks, ["Alpha: float"]);
    assert!(model.functions.is_empty() && model.macros.is_empty());
    for name in ["", "  "] {
        let err = BlueprintDump::from_json(name, &door_text()).unwrap_err();
        assert!(err.to_string().contains("needs a name"), "{err}");
    }
    let lerp = &model.nodes["KismetMathLibrary::Lerp"];
    assert_eq!(lerp.len(), 1);
    assert_eq!(
        (lerp[0].graph.as_str(), lerp[0].node.as_str()),
        ("EventGraph", "K2Node_CallFunction_0")
    );
    assert!(
        model.nodes.contains_key("K2Node_Timeline"),
        "{:?}",
        model.nodes.keys()
    );
    assert!(
        model.nodes.contains_key("self::OpenAngle"),
        "{:?}",
        model.nodes.keys()
    );
}

#[test]
fn blueprint_skeleton_transliterates_mapped_nodes() {
    let s = skeleton();
    let event = node_of(&s, "on.ContactBegan");
    let var = node_of(&s, "var.get.OpenAngle");
    let lerp = node_of(&s, "math.lerp");
    let euler = node_of(&s, "quat.from_euler");
    let set = node_of(&s, "set.Transform.rotation");
    let n = |id: &str| &s.graph.nodes[id];
    assert_eq!(
        n(&lerp).inputs["b"],
        Input::Link(var.clone(), "value".into())
    );
    assert_eq!(n(&lerp).inputs["a"], Input::Value(Literal::Float(0.0)));
    // Unreal's yaw is degrees, clockwise from above: a scale node converts it (coordinate note).
    let Input::Link(scaled, pin) = &n(&euler).inputs["yaw"] else {
        panic!("yaw is linked: {:?}", n(&euler).inputs);
    };
    assert_eq!(pin, "out");
    assert_eq!(n(scaled).op, "math.mul");
    assert_eq!(
        n(scaled).inputs["a"],
        Input::Link(lerp.clone(), "out".into())
    );
    assert_eq!(
        n(&set).inputs["value"],
        Input::Link(euler.clone(), "out".into())
    );
    let timeline = s
        .placeholders
        .iter()
        .find(|p| p.source == "K2Node_Timeline_0")
        .unwrap();
    assert_eq!(
        n(&lerp).inputs["t"],
        Input::Link(timeline.node.clone(), "Alpha".into())
    );
    let exec: BTreeSet<(String, String, String, String)> = s
        .graph
        .exec
        .iter()
        .map(|e| (e.0.clone(), e.1.clone(), e.2.clone(), e.3.clone()))
        .collect();
    assert!(exec.contains(&(event, "out".into(), timeline.node.clone(), "Play".into())));
    assert!(exec.contains(&(timeline.node.clone(), "Update".into(), set, "in".into())));
    assert_eq!(s.graph.variables.len(), 1);
    assert_eq!(s.graph.variables[0].name, "OpenAngle");
    assert_eq!(s.graph.variables[0].ty, "f32");
    assert_eq!(s.graph.variables[0].default, Some(Literal::Float(90.0)));
    assert!(
        s.review.iter().all(|r| !r.note.contains("was dropped")),
        "every unlinked BP_Door pin is mapped or ignored: {:#?}",
        s.review
    );
    insta::assert_snapshot!("bp_door_skeleton", write_graph(&s.graph).unwrap());
}

#[test]
fn unmapped_k2_node_becomes_placeholder_with_source_payload() {
    let s = skeleton();
    let sources: BTreeSet<&str> = s.placeholders.iter().map(|p| p.source.as_str()).collect();
    assert_eq!(
        sources,
        BTreeSet::from(["K2Node_Timeline_0", "K2Node_VariableGet_1"]),
        "the timeline and the component reference have no graph node"
    );
    let raw: serde_json::Value = serde_json::from_str(&door_text()).unwrap();
    let original = raw["graphs"][0]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "K2Node_Timeline_0")
        .unwrap()
        .clone();
    let timeline = s
        .placeholders
        .iter()
        .find(|p| p.source == "K2Node_Timeline_0")
        .unwrap();
    let node = &s.graph.nodes[&timeline.node];
    assert_eq!(node.op, concordia_graph::PLACEHOLDER);
    let Input::Value(Literal::Text(payload)) = &node.inputs["source"] else {
        panic!("{:?}", node.inputs);
    };
    let payload: serde_json::Value = serde_json::from_str(payload).unwrap();
    assert_eq!(
        payload, original,
        "the placeholder carries the original node JSON"
    );
    assert_eq!(timeline.key, "K2Node_Timeline");
    assert!(!timeline.reason.is_empty());
}

#[test]
fn graph_with_placeholders_fails_compile_listing_them() {
    let s = skeleton();
    let (_dir, engine) = engine();
    let library = concordia_graph_script::engine_library(engine.registry());
    let errors = compile_event("bp_door", &s.graph, &library, engine.registry()).unwrap_err();
    let listed: BTreeSet<&str> = errors
        .iter()
        .filter(|d| d.code == Code::placeholder)
        .filter_map(|d| d.node_id.as_deref())
        .collect();
    let placeholders: BTreeSet<&str> = s.placeholders.iter().map(|p| p.node.as_str()).collect();
    assert_eq!(listed, placeholders, "{errors:#?}");
    assert!(
        errors.iter().all(|d| d.code == Code::placeholder),
        "only placeholders stop it: {errors:#?}"
    );
    assert!(
        errors
            .iter()
            .any(|d| d.message.contains("K2Node_Timeline_0")),
        "{errors:#?}"
    );
}

#[test]
fn blueprint_skeleton_is_deterministic_and_canonical() {
    let a = write_graph(&skeleton().graph).unwrap();
    let b = write_graph(&skeleton().graph).unwrap();
    assert_eq!(a, b);
    let read = read_graph(&a).expect("ids are UUIDv7 and the text reads back");
    assert_eq!(write_graph(&read).unwrap(), a, "canonical");
}

/// An agent's view of BP_Door over the methods: `inspect` serves the model, `map` the K2 entries
/// (with a hint when a key is unknown), `scaffold` the skeleton text and what is left to do.
#[test]
fn translate_methods_serve_a_blueprint() {
    let mut rig = Rig::new();
    let script = "blueprints/BP_Door.json";
    let inspected = rig.ok(
        "translate.inspect",
        json!({"source": bundle(), "script": script}),
    );
    assert_eq!(inspected["blueprint"]["name"], "BP_Door", "{inspected:#}");
    assert!(inspected["structure"].is_null());
    let lerp = rig.ok("translate.map", json!({"k2": "KismetMathLibrary::Lerp"}));
    assert_eq!(lerp["k2"][0]["graph_node"], "math.lerp", "{lerp:#}");
    let err = rig
        .call("translate.map", json!({"k2": "KismetMathLibrary::Lerpp"}))
        .unwrap_err();
    assert!(
        err.message.contains("KismetMathLibrary::Lerp"),
        "suggests: {}",
        err.message
    );
    let all = rig.ok("translate.map", json!({}));
    assert!(
        all["k2"].as_array().unwrap().len() >= 30,
        "lists the K2 map too"
    );
    let out = rig.ok(
        "translate.scaffold",
        json!({"source": bundle(), "script": script}),
    );
    assert_eq!(
        out["files"][0]["path"], "graphs/BP_Door.graph.ron",
        "{out:#}"
    );
    assert_eq!(
        out["files"][0]["text"].as_str().unwrap(),
        write_graph(&skeleton().graph).unwrap()
    );
    assert_eq!(out["placeholders"].as_array().unwrap().len(), 2, "{out:#}");
    assert_eq!(out["placeholders"][0]["graph"], "EventGraph");
    assert!(
        out["review"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["key"] == "KismetMathLibrary::MakeRotator"),
        "approximate entries are listed for review: {out:#}"
    );
}

/// A Blueprint unit has no Godot suites: it is verified by linked playtests, which must pass.
#[test]
fn a_blueprint_unit_is_verified_by_its_linked_playtests() {
    let mut rig = Rig::with(vec![Arc::new(concordia_replay::ReplayModule::new())]);
    let unit = TranslateUnits
        .unit(&IxScriptRef {
            unit_id: "blueprints/BP_Door.json".into(),
            language: IxScriptLanguage::Blueprint,
            source_path: "blueprints/BP_Door.json".into(),
            field_values: Default::default(),
            singleton: None,
        })
        .unwrap();
    rig.write(&unit.path, &unit.text);
    let id = "blueprints/BP_Door.json";
    rig.ok(
        "translate.mark",
        json!({"unit": id, "status": "Translated", "actor": ACTOR}),
    );
    let err = rig
        .call(
            "translate.mark",
            json!({"unit": id, "status": "Verified", "actor": ACTOR}),
        )
        .unwrap_err();
    assert!(err.message.contains("playtests"), "{}", err.message);

    rig.ok(
        "entity.spawn",
        json!({"components": {"Name": "Door", "Transform": {"translation": [1.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}}, "actor": ACTOR}),
    );
    rig.ok("scene.save", json!({"actor": ACTOR}));
    // A converted trace gives the playtest (and its replay): the door at x = 2 fails, x = 1 passes.
    let oracle = |rig: &mut Rig, x: f64| {
        rig.write(
            "port/oracle/open.trace.json",
            &json!({"kind": "trace", "hz": 60, "frames": 3, "samples": [
                {"frame": 2, "door": [x, 0.0, 0.0]},
            ]})
            .to_string(),
        );
        rig.write(
            "port/oracle/open.bindings.ron",
            "(scene: \"scenes/main.scene.ron\", properties: {\"door\": (select: Name(\"Door\"), field: \"Transform.translation\", tolerance: 0.01)})",
        );
        rig.ok(
            "translate.oracle",
            json!({"trace": {"trace": "port/oracle/open.trace.json", "bindings": "port/oracle/open.bindings.ron", "name": "open"}, "actor": ACTOR}),
        );
    };
    oracle(&mut rig, 2.0);
    let linked = rig.ok(
        "translate.mark",
        json!({"unit": id, "playtests": ["port/oracle/open.playtest.ron"], "actor": ACTOR}),
    );
    assert_eq!(
        linked["playtests"],
        json!(["port/oracle/open.playtest.ron"])
    );
    let err = rig
        .call(
            "translate.mark",
            json!({"unit": id, "status": "Verified", "actor": ACTOR}),
        )
        .unwrap_err();
    assert!(err.message.contains("open.playtest.ron"), "{}", err.message);
    oracle(&mut rig, 1.0);
    let ok = rig.ok(
        "translate.mark",
        json!({"unit": id, "status": "Verified", "actor": ACTOR}),
    );
    assert_eq!(ok["status"], "Verified");
}

/// Playtest links (M5 5.12): only project-relative `.playtest.ron` files, once each; a linked
/// playtest with no assertions never verifies a unit (`assert.eval` refuses it).
#[test]
fn playtest_links_are_checked_and_an_empty_playtest_never_verifies() {
    let mut rig = Rig::with(vec![Arc::new(concordia_replay::ReplayModule::new())]);
    let unit = TranslateUnits
        .unit(&IxScriptRef {
            unit_id: "blueprints/BP_Door.json".into(),
            language: IxScriptLanguage::Blueprint,
            source_path: "blueprints/BP_Door.json".into(),
            field_values: Default::default(),
            singleton: None,
        })
        .unwrap();
    rig.write(&unit.path, &unit.text);
    let id = "blueprints/BP_Door.json";
    for (i, bad) in [
        json!(["port/oracle/open.replay.ron"]),
        json!(["../open.playtest.ron"]),
        json!([
            "port/oracle/open.playtest.ron",
            "port/oracle/open.playtest.ron"
        ]),
    ]
    .into_iter()
    .enumerate()
    {
        let err = rig
            .call(
                "translate.mark",
                json!({"unit": id, "playtests": bad, "actor": ACTOR}),
            )
            .unwrap_err();
        assert!(
            err.message.contains("playtest") || err.message.contains(".."),
            "{i}: {}",
            err.message
        );
    }
    rig.write(
        "port/oracle/empty.playtest.ron",
        "(scene: \"scenes/main.scene.ron\", max_ticks: 2, assertions: [])",
    );
    rig.ok(
        "translate.mark",
        json!({"unit": id, "status": "Translated", "playtests": ["port/oracle/empty.playtest.ron"], "actor": ACTOR}),
    );
    let err = rig
        .call(
            "translate.mark",
            json!({"unit": id, "status": "Verified", "actor": ACTOR}),
        )
        .unwrap_err();
    assert!(err.message.contains("no assertions"), "{}", err.message);
}
