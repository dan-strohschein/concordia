//! Named material parameters and the UI domain (M21 21.40): a material's parameters are its
//! graph's `param.*` nodes (and its Slang file's); setting one by name shapes the value by its
//! kind and refuses unknown names and wrong shapes. A Ui-domain material is one slab whose base
//! colour a graph drives from `input.uv0`, `ui.size` and the tint, and refuses surface inputs.

use concordia_assets::{MaterialDomain, UI_TARGETS, read_material};
use concordia_material_graph::ParamValue;
use serde_json::json;

fn glow() -> concordia_assets::Material {
    read_material(
        r#"(
    nodes: { "surface": Slab(()) },
    root: "surface",
    shader: (
        nodes: {
            "glow": (op: "param.color"),
            "speed": (op: "param.float", inputs: { "value": Value(Float(1.5)) }),
            "tiles": (op: "param.texture"),
        },
        drives: { "surface.base_color": Link("glow", "out") },
    ),
)"#,
    )
    .unwrap()
}

#[test]
fn a_graph_materials_param_nodes_are_its_named_parameters() {
    let m = glow();
    let names: Vec<_> = m.parameters().into_keys().collect();
    assert_eq!(names, ["glow", "speed", "tiles"]);
    assert_eq!(m.parameters()["speed"], ParamValue::Float(1.5));
}

#[test]
fn setting_a_parameter_by_name_shapes_it_by_kind() {
    let mut m = glow();
    m.set_parameter("glow", &json!([1.0, 0.5, 0.25])).unwrap();
    m.set_parameter("speed", &json!(3)).unwrap();
    m.set_parameter("tiles", &json!("builtin:texture/white"))
        .unwrap();
    let values = m.parameters();
    assert_eq!(values["glow"], ParamValue::Color([1.0, 0.5, 0.25, 1.0]));
    assert_eq!(values["speed"], ParamValue::Float(3.0));
    assert_eq!(
        values["tiles"],
        ParamValue::Texture("builtin:texture/white".into())
    );
    assert!(m.shader_program().unwrap().is_some(), "still compiles");
}

#[test]
fn unknown_names_and_wrong_shapes_are_refused() {
    let mut m = glow();
    let unknown = m.set_parameter("glw", &json!(1.0)).unwrap_err();
    assert!(unknown.contains("glow, speed, tiles"), "{unknown}");
    let shape = m.set_parameter("speed", &json!("fast")).unwrap_err();
    assert!(!shape.is_empty());
    let nan = m.set_parameter("glow", &json!([1.0, f64::NAN, 0.0]));
    assert!(nan.is_err(), "a colour must be finite");
}

#[test]
fn a_ui_material_drives_its_base_colour_from_the_widget() {
    let m = read_material(
        r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "uv": (op: "input.uv0"),
            "size": (op: "ui.size"),
            "tint": (op: "input.vertex_color"),
        },
        drives: { "fill.base_color": Link("tint", "out") },
    ),
)"#,
    )
    .unwrap();
    assert_eq!(m.domain, MaterialDomain::Ui);
    let targets: Vec<_> = m.shader_targets().into_keys().collect();
    assert_eq!(targets, ["fill.base_color"]);
    assert_eq!(UI_TARGETS, [("base_color", 4)]);
}

#[test]
fn ui_inputs_stay_in_the_ui_and_surface_inputs_out_of_it() {
    let ui_in_surface = read_material(
        r#"(
    nodes: { "s": Slab(()) },
    root: "s",
    shader: (
        nodes: {
            "size": (op: "ui.size"),
            "split": (op: "vector.split", inputs: { "v": Link("size", "out") }),
        },
        drives: { "s.roughness": Link("split", "x") },
    ),
)"#,
    )
    .unwrap_err()
    .to_string();
    assert!(ui_in_surface.contains("ui.size"), "{ui_in_surface}");
    let normal_in_ui = read_material(
        r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (nodes: { "n": (op: "input.normal") }, drives: { "fill.base_color": Link("n", "out") }),
)"#,
    )
    .unwrap_err()
    .to_string();
    assert!(normal_in_ui.contains("input.normal"), "{normal_in_ui}");
}
