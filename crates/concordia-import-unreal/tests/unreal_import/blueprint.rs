//! The Blueprint dump parsed into its graph model (translation is 5.12's).

use concordia_import_unreal::Blueprint;
use concordia_import_unreal::blueprint::{GraphKind, PinDirection};

use crate::common::*;

fn bp_door_text() -> String {
    std::fs::read_to_string(sample_root().join("blueprints/BP_Door.json")).unwrap()
}

#[test]
fn blueprint_dump_parsed_into_graph_model() {
    let bp = Blueprint::from_json(&bp_door_text()).unwrap();
    assert_eq!(bp.generated_class, "/Game/BP_Door.BP_Door_C");
    assert_eq!(bp.parent_class, "/Script/Engine.Actor");
    let names: Vec<&str> = bp.components.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["DefaultSceneRoot", "DoorMesh", "Trigger"]);
    assert_eq!(bp.variables[0].name, "OpenAngle");
    assert_eq!(bp.variables[0].default.as_deref(), Some("90.0"));
    let graph = &bp.graphs[0];
    assert_eq!(
        (graph.kind, graph.name.as_str()),
        (GraphKind::Ubergraph, "EventGraph")
    );
    assert_eq!(graph.nodes.len(), 7);
    let event = bp
        .node("EventGraph", "K2Node_ComponentBoundEvent_0")
        .unwrap();
    assert_eq!(
        event.member.as_ref().unwrap().name,
        "OnComponentBeginOverlap"
    );
    assert_eq!(event.extra["component"], "Trigger");
    let then = &event.pins[0];
    assert_eq!(
        (then.name.as_str(), then.direction),
        ("then", PinDirection::Output)
    );
    assert_eq!(then.pin_type.category, "exec");
    assert_eq!(then.links[0].node, "K2Node_Timeline_0");
    let set = bp.node("EventGraph", "K2Node_CallFunction_2").unwrap();
    assert_eq!(set.member.as_ref().unwrap().name, "K2_SetRelativeRotation");
    let rotation = set.pins.iter().find(|p| p.name == "NewRotation").unwrap();
    assert_eq!(
        rotation.pin_type.object.as_deref(),
        Some("/Script/CoreUObject.Rotator")
    );
    let timeline = &bp.timelines[0];
    assert_eq!(
        (timeline.name.as_str(), timeline.length),
        ("OpenTimeline", 1.0)
    );
    assert_eq!(timeline.tracks[0].keys.len(), 2);
    let key = &timeline.tracks[0].keys[1];
    assert_eq!(
        (key.arrive_tangent, key.leave_tangent),
        (Some(0.0), Some(0.0)),
        "FRichCurveKey tangents, value per second"
    );
    // Tangents are optional (dumps from before bundle 1.2 have none).
    let mut older: serde_json::Value = serde_json::from_str(&bp_door_text()).unwrap();
    for key in older["timelines"][0]["tracks"][0]["keys"]
        .as_array_mut()
        .unwrap()
    {
        let key = key.as_object_mut().unwrap();
        key.remove("arrive_tangent");
        key.remove("leave_tangent");
    }
    let older = Blueprint::from_json(&older.to_string()).unwrap();
    assert_eq!(older.timelines[0].tracks[0].keys[0].arrive_tangent, None);
    assert_eq!(older.timelines[0].tracks[0].keys[0].leave_tangent, None);

    // A link that doesn't link back is refused.
    let broken = bp_door_text().replacen("\"pin\": \"Play\"", "\"pin\": \"Stop\"", 1);
    let err = Blueprint::from_json(&broken).unwrap_err().to_string();
    assert!(err.contains("doesn't link back"), "{err}");
    // So is a dump that breaks the schema.
    assert!(Blueprint::from_json("{\"kind\": \"blueprint\"}").is_err());
}

#[test]
fn bundle_reads_every_blueprint() {
    let bundle = concordia_import_unreal::Bundle::open(&sample_root()).unwrap();
    assert_eq!(
        bundle.blueprints.keys().collect::<Vec<_>>(),
        ["/Game/BP_Door.BP_Door"]
    );
}

#[test]
fn a_link_back_must_name_the_linking_node() {
    // Timeline_0.Alpha links to CallFunction_0.Alpha, whose only link goes to a pin of the same
    // name on another node (which links back to it): Timeline_0's link isn't returned.
    let mut v: serde_json::Value = serde_json::from_str(&bp_door_text()).unwrap();
    let nodes = v["graphs"][0]["nodes"].as_array_mut().unwrap();
    let pin_of = |nodes: &mut Vec<serde_json::Value>, node: &str, pin: &str| {
        let n = nodes.iter_mut().find(|n| n["id"] == node).unwrap();
        let pins = n["pins"].as_array_mut().unwrap();
        pins.iter().position(|p| p["name"] == pin).unwrap()
    };
    let i = nodes
        .iter()
        .position(|n| n["id"] == "K2Node_CallFunction_0")
        .unwrap();
    let alpha = pin_of(nodes, "K2Node_CallFunction_0", "Alpha");
    let mut copy = nodes[i]["pins"][alpha].clone();
    nodes[i]["pins"][alpha]["links"] =
        serde_json::json!([{"node": "K2Node_VariableGet_0", "pin": "Alpha"}]);
    copy["links"] = serde_json::json!([{"node": "K2Node_CallFunction_0", "pin": "Alpha"}]);
    copy["direction"] = serde_json::json!("output");
    let j = nodes
        .iter()
        .position(|n| n["id"] == "K2Node_VariableGet_0")
        .unwrap();
    nodes[j]["pins"].as_array_mut().unwrap().push(copy);
    let err = Blueprint::from_json(&v.to_string())
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("K2Node_Timeline_0") && err.contains("doesn't link back"),
        "{err}"
    );
}
