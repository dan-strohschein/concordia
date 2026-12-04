//! K2 pins in the Blueprint skeleton (M5 5.12): ignored pins, unlisted pins with a literal,
//! integer pins with a scale, a pin named like the placeholder's payload, graph names that
//! can't be file names, and the rotator's angle signs.

mod common;

use concordia_graph::{Input, Literal, PLACEHOLDER};
use concordia_interchange::{Basis, IxCoordSys};
use concordia_translate::blueprint::BlueprintDump;
use concordia_translate::maps::K2Map;
use concordia_translate::scaffold::{Skeleton, blueprint_skeletons};
use glam::{DQuat, DVec3, EulerRot};
use serde_json::{Value, json};

use common::Rig;
use common::k2::{dump_text, node, pin};

const ACTOR: &str = "/Script/Engine.Actor";
const MATH: &str = "/Script/Engine.KismetMathLibrary";

/// The skeleton of a one-graph Blueprint `BP_Pins` holding `nodes`, through `map`.
fn skeleton_with(map: &K2Map, nodes: Vec<Value>) -> Skeleton {
    let dump =
        BlueprintDump::from_json("BP_Pins", &dump_text("BP_Pins", "EventGraph", nodes)).unwrap();
    blueprint_skeletons(&dump, map).unwrap().remove(0)
}

fn skeleton(nodes: Vec<Value>) -> Skeleton {
    skeleton_with(&K2Map::builtin().unwrap(), nodes)
}

/// The graph id the skeleton gives K2 node `node`.
fn gid(node: &str) -> String {
    concordia_graph::named_id(&format!("/Game/BP_Pins.BP_Pins#EventGraph/{node}"))
}

/// `K2_SetActorLocation` with an ignored pin set (`bSweep`), an unlisted pin set
/// (`bLevelUp`), and an unlisted pin with nothing set (`Unset`).
fn set_location() -> Value {
    node(
        "K2Node_CallFunction",
        "SetLoc",
        Some((ACTOR, "K2_SetActorLocation")),
        vec![
            pin("execute", "input", "exec", None, &[]),
            pin("bSweep", "input", "bool", Some("true"), &[]),
            pin("bLevelUp", "input", "bool", Some("true"), &[]),
            pin("Unset", "input", "object", None, &[]),
        ],
        0,
    )
}

#[test]
fn an_ignored_unlinked_pin_is_dropped_without_review() {
    // A static library call's hidden target: the library's default object.
    let lerp = node(
        "K2Node_CallFunction",
        "Lerp",
        Some((MATH, "Lerp")),
        vec![pin(
            "self",
            "input",
            "object",
            Some("/Script/Engine.Default__KismetMathLibrary"),
            &[],
        )],
        300,
    );
    let s = skeleton(vec![set_location(), lerp]);
    let node = &s.graph.nodes[&gid("SetLoc")];
    assert_eq!(node.op, "set.Transform.translation");
    assert!(
        s.review
            .iter()
            .all(|r| !r.note.contains("bSweep") && !r.note.contains("Default__")),
        "bSweep and a library's `self` are in their entries' ignore lists: {:#?}",
        s.review
    );
}

#[test]
fn an_unlisted_pin_with_a_literal_is_listed_for_review() {
    let s = skeleton(vec![set_location()]);
    let flagged: Vec<_> = s
        .review
        .iter()
        .filter(|r| r.note.contains("bLevelUp"))
        .collect();
    assert_eq!(flagged.len(), 1, "{:#?}", s.review);
    let r = flagged[0];
    assert_eq!(r.node, gid("SetLoc"));
    assert_eq!(r.source, "SetLoc");
    assert_eq!(r.key, "Actor::K2_SetActorLocation");
    assert!(r.note.contains("true"), "names the value: {}", r.note);
    assert!(
        s.review.iter().all(|r| !r.note.contains("Unset")),
        "a pin with nothing set loses nothing: {:#?}",
        s.review
    );
}

/// A map whose integer add scales `A` by 2.
fn int_map() -> K2Map {
    K2Map::parse(
        r#"(version: 1, entries: [(
            source: "KismetMathLibrary::Add_IntInt",
            kind: Function,
            graph_node: Some("math.add"),
            pins: {"A": (to: "a", scale: Some(2.0)), "B": (to: "b"), "ReturnValue": (to: "out")},
            semantics: "A + B.",
            confidence: Exact,
        )])"#,
    )
    .unwrap()
}

#[test]
fn an_integer_pin_with_a_scale_is_reviewed_not_truncated() {
    let s = skeleton_with(
        &int_map(),
        vec![node(
            "K2Node_CallFunction",
            "Add",
            Some((MATH, "Add_IntInt")),
            vec![
                pin("A", "input", "int", Some("3"), &[]),
                pin("B", "input", "int", Some("4"), &[]),
                pin("ReturnValue", "output", "int", None, &[]),
            ],
            0,
        )],
    );
    let add = &s.graph.nodes[&gid("Add")];
    assert_eq!(add.inputs.get("b"), Some(&Input::Value(Literal::Int(4))));
    assert_eq!(
        add.inputs.get("a"),
        None,
        "3 × 2 is not written as 3: {:?}",
        add.inputs
    );
    let r = s
        .review
        .iter()
        .find(|r| r.note.contains("`A`"))
        .unwrap_or_else(|| panic!("{:#?}", s.review));
    assert!(r.note.contains('3') && r.note.contains('2'), "{}", r.note);
}

#[test]
fn a_k2_pin_named_source_keeps_its_link_on_a_placeholder() {
    let s = skeleton(vec![
        node(
            "K2Node_VariableGet",
            "Get",
            Some(("self", "Speed")),
            vec![pin("Speed", "output", "real", None, &[("Odd", "source")])],
            0,
        ),
        node(
            "K2Node_CallFunction",
            "Odd",
            Some((MATH, "NotInTheMap")),
            vec![pin("source", "input", "real", None, &[("Get", "Speed")])],
            300,
        ),
    ]);
    let odd = &s.graph.nodes[&gid("Odd")];
    assert_eq!(odd.op, PLACEHOLDER);
    let Some(Input::Value(Literal::Text(payload))) = odd.inputs.get("source") else {
        panic!("the payload stays under `source`: {:?}", odd.inputs);
    };
    let payload: Value = serde_json::from_str(payload).unwrap();
    assert_eq!(payload["id"], "Odd");
    assert_eq!(
        odd.inputs.get("k2.source"),
        Some(&Input::Link(gid("Get"), "value".into())),
        "{:?}",
        odd.inputs
    );
}

/// The engine-space unit vector of Unreal direction `v`.
fn engine_dir(v: [f64; 3]) -> DVec3 {
    let basis = Basis::between(&IxCoordSys::UNREAL, &IxCoordSys::ENGINE).unwrap();
    DVec3::from_array(basis.point(v)).normalize()
}

/// MakeRotator's angles per Unreal's FRotator reference: pitch turns X (forward) towards Z (up,
/// "+Up"), yaw X towards Y (right, turning right), roll Z towards Y (tilting your head
/// clockwise as you look forward); a rotator applies roll, then pitch, then yaw. The
/// skeleton's literals through `quat.from_euler` (glam's YXZ) must do the same in engine space.
#[test]
fn make_rotator_angles_turn_unreal_axes_as_unreal_does() {
    const X: [f64; 3] = [1.0, 0.0, 0.0];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];
    const Z: [f64; 3] = [0.0, 0.0, 1.0];
    /// `(node id, [roll, pitch, yaw] in degrees, Unreal axis, where the rotator turns it)`.
    type Case = (&'static str, [&'static str; 3], [f64; 3], [f64; 3]);
    let cases: [Case; 4] = [
        ("Roll", ["90.0", "0.0", "0.0"], Z, Y),
        ("Pitch", ["0.0", "90.0", "0.0"], X, Z),
        ("Yaw", ["0.0", "0.0", "90.0"], X, Y),
        // Roll first (Z → Y), then yaw (Y → −X).
        ("YawRoll", ["90.0", "0.0", "90.0"], Z, [-1.0, 0.0, 0.0]),
    ];
    let nodes = cases
        .iter()
        .enumerate()
        .map(|(i, (id, [roll, pitch, yaw], _, _))| {
            node(
                "K2Node_CallFunction",
                id,
                Some((MATH, "MakeRotator")),
                vec![
                    pin("Roll", "input", "real", Some(roll), &[]),
                    pin("Pitch", "input", "real", Some(pitch), &[]),
                    pin("Yaw", "input", "real", Some(yaw), &[]),
                    pin("ReturnValue", "output", "struct", None, &[]),
                ],
                300 * i as i64,
            )
        })
        .collect();
    let s = skeleton(nodes);
    for (id, _, from, to) in cases {
        let n = &s.graph.nodes[&gid(id)];
        let angle = |pin: &str| match n.inputs.get(pin) {
            Some(Input::Value(Literal::Float(v))) => *v,
            other => panic!("{id}.{pin}: {other:?}"),
        };
        let q = DQuat::from_euler(EulerRot::YXZ, angle("yaw"), angle("pitch"), angle("roll"));
        let got = q * engine_dir(from);
        let want = engine_dir(to);
        assert!(
            got.abs_diff_eq(want, 1e-9),
            "{id}: Unreal {from:?} should turn to {to:?} (engine {want}), got {got}"
        );
    }
}

/// A Blueprint graph whose name can't be part of a file name (`graphs/{bp}_{graph}.graph.ron`)
/// is refused by `translate.scaffold`, naming it.
#[test]
fn scaffold_refuses_graph_names_that_are_not_file_names() {
    for bad in ["../evil", "a/b", "a\\b", "a\u{7}b", ".."] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blueprints/BP_Pins.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, dump_text("BP_Pins", bad, vec![])).unwrap();
        // A second graph so the bad one isn't the main event graph's file.
        let mut text: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        text["graphs"].as_array_mut().unwrap().insert(
            0,
            json!({"kind": "ubergraph", "name": "EventGraph", "nodes": []}),
        );
        std::fs::write(&path, text.to_string()).unwrap();
        let mut rig = Rig::new();
        let err = rig
            .call(
                "translate.scaffold",
                json!({"source": dir.path().to_string_lossy(), "script": "blueprints/BP_Pins.json"}),
            )
            .unwrap_err();
        assert!(
            err.message.contains(&format!("{bad:?}")) && err.message.contains("file name"),
            "{bad:?}: {}",
            err.message
        );
    }
}
