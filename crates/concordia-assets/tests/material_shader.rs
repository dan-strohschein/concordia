//! A material's shader graph (M18 18.27a, ADR-0386): the `shader` field round-trips as canonical
//! text, materials without one are written as before, and bad graphs are refused naming the
//! shader node and pin or the drive.

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig};
use concordia_assets::{AssetsModule, Material, MaterialError, read_material, write_material};
use serde_json::json;

const RUSTY: &str = r#"(
    nodes: {
        "paint": Slab((roughness: 0.5)),
        "rust": Slab((base_color: (0.4, 0.15, 0.05, 1.0), roughness: 0.9)),
        "mix": Horizontal(a: "paint", b: "rust", mix: 0.5),
    },
    root: "mix",
    shader: (
        nodes: {
            "noise": (op: "noise.fbm", inputs: {"scale": Value(Float(4.0))}),
            "mask": (op: "math.smoothstep", inputs: {"lo": Value(Float(0.4)), "hi": Value(Float(0.6)), "x": Link("noise", "out")}),
        },
        drives: {
            "mix.mix": Link("mask", "out"),
            "paint.roughness": Link("noise", "out"),
        },
    ),
)
"#;

#[test]
fn a_shader_graph_round_trips_as_canonical_text() {
    let material = read_material(RUSTY).expect("reads");
    let shader = material.shader.as_ref().expect("has a shader");
    assert_eq!(shader.nodes.len(), 2);
    let text = write_material(&material).expect("writes");
    assert!(text.contains("shader:"), "{text}");
    assert_eq!(read_material(&text).expect("re-reads"), material);
    assert_eq!(
        write_material(&read_material(&text).unwrap()).unwrap(),
        text,
        "canonical"
    );
}

#[test]
fn materials_without_a_shader_are_written_as_before() {
    let text = write_material(&Material::default()).unwrap();
    assert!(!text.contains("shader"), "{text}");
}

#[test]
fn targets_are_each_nodes_drivable_inputs() {
    let material = read_material(RUSTY).unwrap();
    let targets = material.shader_targets();
    assert_eq!(targets["paint.base_color"], 4);
    assert_eq!(targets["paint.normal"], 3);
    assert_eq!(targets["mix.mix"], 1);
    assert!(!targets.contains_key("mix.roughness"));
}

#[test]
fn a_bad_graph_fails_validation_naming_the_shader_node() {
    let text = RUSTY.replace(
        "\"x\": Link(\"noise\", \"out\")",
        "\"x\": Link(\"nois\", \"out\")",
    );
    let err = read_material(&text).expect_err("refused");
    let MaterialError::Shader { first, .. } = &err else {
        panic!("{err:?}")
    };
    assert_eq!(first.pointer(), "shader.nodes.mask.x");
    assert_eq!(err.node(), Some("mask"));
    assert!(err.to_string().contains("nois"), "{err}");
}

fn engine(dir: &std::path::Path) -> Engine {
    let mut config = EngineConfig::new(dir);
    config.threads = NonZeroUsize::MIN;
    config.modules = vec![Arc::new(AssetsModule::new(dir))];
    Engine::new(config).unwrap()
}

#[test]
fn material_list_nodes_offers_the_library_and_slab_targets() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = engine(dir.path());
    let session = engine.open_session();
    let got = engine
        .call(session, "material.list_nodes", json!({}))
        .unwrap();
    assert_eq!(got["nodes"]["noise.fbm"]["category"], "noise");
    assert_eq!(got["slab_targets"]["base_color"], 4);
    let method = engine.methods().get("material.list_nodes").unwrap();
    assert!(method.is_agent_tool() && !method.mutates);
}

#[test]
fn material_set_refuses_a_bad_drive_pointing_at_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = engine(dir.path());
    let session = engine.open_session();
    let mut material = serde_json::to_value(read_material(RUSTY).unwrap()).unwrap();
    material["shader"]["drives"]["paint.shininess"] = json!({"Link": ["noise", "out"]});
    let err = engine
        .call(
            session,
            "material.set",
            json!({"path": "materials/rust.material.ron", "material": material}),
        )
        .expect_err("refused");
    assert_eq!(
        err.data.pointer.as_deref(),
        Some("/material/shader/drives/paint.shininess"),
        "{err:?}"
    );
    assert_eq!(err.data.extra["drive"], "paint.shininess");
    assert!(
        err.message.contains("paint.roughness"),
        "lists what can be driven: {}",
        err.message
    );
}
