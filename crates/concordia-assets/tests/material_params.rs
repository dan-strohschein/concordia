//! `MaterialParams` (M21 21.10, ADR-0440 point 3): values are checked against the parameters the
//! material declares (every problem named, never a panic), only fitting values reach the block,
//! and the component is set and patched through the Engine API like any other.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig};
use concordia_assets::{
    AssetsModule, MaterialParams, MaterialParamsError, ParamValue, instance_block,
};
use concordia_graph::{Input, Literal, Node};
use concordia_material_graph::{ShaderGraph, ShaderProgram};
use serde_json::json;

fn node(op: &str, value: Literal) -> Node {
    Node {
        op: op.to_owned(),
        inputs: [("value".to_owned(), Input::Value(value))].into(),
    }
}

/// A program declaring `tint` (a colour, default grey) and `gloss` (a number, default 0.5).
fn program() -> ShaderProgram {
    let graph = ShaderGraph {
        nodes: [
            (
                "tint".to_owned(),
                node("instance.color", Literal::Vec4([0.5, 0.5, 0.5, 1.0])),
            ),
            (
                "gloss".to_owned(),
                node("instance.float", Literal::Float(0.5)),
            ),
        ]
        .into(),
        drives: [
            (
                "s.base_color".to_owned(),
                Input::Link("tint".into(), "out".into()),
            ),
            (
                "s.roughness".to_owned(),
                Input::Link("gloss".into(), "out".into()),
            ),
        ]
        .into(),
    };
    let targets = BTreeMap::from([
        ("s.base_color".to_owned(), 4),
        ("s.roughness".to_owned(), 1),
    ]);
    ShaderProgram::compile(&graph, &targets).expect("compiles")
}

fn params(values: &[(&str, ParamValue)]) -> MaterialParams {
    MaterialParams::with_values(values.iter().map(|(k, v)| ((*k).to_owned(), *v)))
}

#[test]
fn fitting_values_have_no_problems() {
    let p = params(&[
        ("tint", ParamValue::Color([1.0, 0.0, 0.0, 1.0])),
        ("gloss", ParamValue::Float(0.2)),
    ]);
    assert!(p.problems(Some(&program())).is_empty());
    assert!(p.check(Some(&program())).is_ok());
    assert!(
        MaterialParams::default().check(None).is_ok(),
        "nothing to check"
    );
}

#[test]
fn every_problem_is_named() {
    let mut p = params(&[
        ("gloss", ParamValue::Vec3([1.0; 3])),
        ("shine", ParamValue::Float(1.0)),
        ("tint", ParamValue::Color([f32::NAN, 0.0, 0.0, 1.0])),
    ]);
    p.custom[2] = f32::INFINITY;
    let problems = p.problems(Some(&program()));
    assert_eq!(problems.len(), 4, "{problems:?}");
    assert_eq!(
        problems[0],
        MaterialParamsError::NotFinite {
            name: "custom".into()
        }
    );
    let text: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(
        text[1].contains("\"gloss\" takes a Float value, not a Vec3"),
        "{text:?}"
    );
    assert!(
        text[2].contains("\"shine\"") && text[2].contains("gloss"),
        "{text:?}"
    );
    assert!(text[3].contains("\"tint\" is not finite"), "{text:?}");
    let none = params(&[("tint", ParamValue::Float(1.0))]).problems(None);
    assert!(none[0].to_string().contains("it has: none"), "{none:?}");
}

#[test]
fn only_fitting_values_reach_the_block() {
    let program = program();
    let mut p = params(&[
        ("tint", ParamValue::Color([0.9, 0.1, 0.1, 1.0])),
        ("gloss", ParamValue::Vec2([0.1, 0.2])),
        ("shine", ParamValue::Float(1.0)),
    ]);
    p.custom = [1.0, 2.0, 3.0, 4.0];
    let block = instance_block(Some(&p), &program);
    let row = |name| program.instance_param(name).unwrap().row;
    assert_eq!(block.len(), 3);
    assert_eq!(block[0], [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(block[row("tint")], [0.9, 0.1, 0.1, 1.0]);
    assert_eq!(
        block[row("gloss")],
        [0.5, 0.0, 0.0, 0.0],
        "the wrong type keeps the default"
    );
    let defaults = instance_block(None, &program);
    assert_eq!(defaults[row("tint")], [0.5, 0.5, 0.5, 1.0]);
    assert_eq!(instance_block(Some(&p), &program), block, "deterministic");
}

#[test]
fn the_component_round_trips_and_refuses_unknown_fields() {
    let p = params(&[("tint", ParamValue::Color([1.0, 0.5, 0.25, 1.0]))]);
    let text = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<MaterialParams>(&text).unwrap(), p);
    assert!(serde_json::from_str::<MaterialParams>(r#"{"values": {}, "colour": 1}"#).is_err());
    let empty: MaterialParams = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, MaterialParams::default());
}

#[test]
fn the_engine_api_sets_and_patches_material_params() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.threads = NonZeroUsize::MIN;
    config.modules = vec![Arc::new(AssetsModule::new(dir.path()))];
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let mut ok = |method: &str, params: serde_json::Value| {
        engine
            .call(s, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    };
    ok(
        "scene.new",
        json!({"path": "scenes/t.scene.ron", "name": "T", "actor": "agent:test"}),
    );
    let id = ok(
        "entity.spawn",
        json!({"actor": "agent:test", "components": {
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": "builtin:material/default"},
        }}),
    )["id"]
        .clone();
    ok(
        "component.set",
        json!({"actor": "agent:test", "entity": id, "component": "MaterialParams",
        "value": {"values": {"tint": {"Color": [1.0, 0.0, 0.0, 1.0]}}}}),
    );
    ok(
        "component.patch",
        json!({"actor": "agent:test", "entity": id, "component": "MaterialParams",
        "patch": {"custom": [0.0, 0.0, 0.0, 1.0], "values": {"gloss": {"Float": 0.25}}}}),
    );
    let got = ok(
        "component.get",
        json!({"entity": id, "component": "MaterialParams"}),
    );
    let value = got.get("value").unwrap_or(&got);
    assert_eq!(
        value["values"]["tint"]["Color"],
        json!([1.0, 0.0, 0.0, 1.0]),
        "{got}"
    );
    assert_eq!(value["values"]["gloss"]["Float"], json!(0.25), "{got}");
    assert_eq!(value["custom"], json!([0.0, 0.0, 0.0, 1.0]), "{got}");
}
