//! Per-instance data (M21 21.10, ADR-0440 point 3): `instance.*` nodes declare per-instance
//! parameters (rows after the custom data), `input.instance_custom` reads the custom data, the
//! CPU and the generated code read the instance's block, and a graph without them compiles and
//! emits exactly as before.

mod support;

use concordia_graph::{Input, Literal};
use concordia_material_graph::{
    INSTANCE_CUSTOM_ROW, INSTANCE_ROWS, MAX_INSTANCE_PARAMS, ShaderProgram, emit_slang,
    instance_rows_of,
};
use support::{compile, f, graph, link, node, point, run, targets};

fn colour(c: [f32; 4]) -> Input {
    Input::Value(Literal::Vec4(c))
}

/// `tint` (a colour) drives the base colour; `gloss` (a number) the roughness, scaled by the
/// custom data's x.
fn tinted() -> concordia_material_graph::ShaderGraph {
    graph(
        &[
            (
                "tint",
                node(
                    "instance.color",
                    &[("value", colour([0.5, 0.25, 0.125, 1.0]))],
                ),
            ),
            ("gloss", node("instance.float", &[("value", f(0.75))])),
            ("custom", node("input.instance_custom", &[])),
            ("x", node("vector.split", &[("v", link("custom", "out"))])),
            (
                "rough",
                node(
                    "math.mul",
                    &[("a", link("gloss", "out")), ("b", link("x", "x"))],
                ),
            ),
        ],
        &[
            ("surface.base_color", link("tint", "out")),
            ("surface.roughness", link("rough", "out")),
        ],
    )
}

#[test]
fn instance_nodes_declare_rows_after_the_custom_data_with_defaults() {
    let p = compile(&tinted());
    let params = p.instance_params();
    let names: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"tint") && names.contains(&"gloss"));
    let tint = p.instance_param("tint").unwrap();
    assert_eq!((tint.width, tint.default), (4, [0.5, 0.25, 0.125, 1.0]));
    let gloss = p.instance_param("gloss").unwrap();
    assert_eq!((gloss.width, gloss.default), (1, [0.75, 0.0, 0.0, 0.0]));
    let rows: Vec<usize> = params.iter().map(|p| p.row).collect();
    assert_eq!(
        rows,
        [1, 2],
        "rows follow the custom data, in compile order"
    );
    assert!(p.reads_instance());
    assert_eq!(p.instance_rows(), 3);
    assert!(p.slots().is_empty(), "defaults are not literal slots");
}

#[test]
fn the_block_holds_custom_data_then_overrides_or_defaults() {
    let p = compile(&tinted());
    let block = p.instance_block([2.0, 0.0, 0.0, 0.0], &|param| {
        (param.name == "gloss").then_some([0.5, 9.0, 9.0, 9.0])
    });
    let tint_row = p.instance_param("tint").unwrap().row;
    let gloss_row = p.instance_param("gloss").unwrap().row;
    assert_eq!(block[INSTANCE_CUSTOM_ROW], [2.0, 0.0, 0.0, 0.0]);
    assert_eq!(block[tint_row], [0.5, 0.25, 0.125, 1.0], "the default");
    assert_eq!(
        block[gloss_row],
        [0.5, 0.0, 0.0, 0.0],
        "narrowed to its width"
    );
    let bad = p.instance_block([f32::NAN; 4], &|_| Some([f32::INFINITY; 4]));
    assert!(
        bad.iter().flatten().all(|x| *x == 0.0),
        "non-finite data reads as zero"
    );
}

#[test]
fn the_cpu_reads_the_instances_block() {
    let p = compile(&tinted());
    let block = p.instance_block([0.5, 0.0, 0.0, 0.0], &|param| {
        (param.name == "tint").then_some([0.9, 0.1, 0.2, 1.0])
    });
    let at = concordia_material_graph::ShaderIn {
        instance: instance_rows_of(&block),
        ..point([0.0, 0.0])
    };
    let out = run(&p, &at);
    assert_eq!(out["surface.base_color"], [0.9, 0.1, 0.2, 1.0]);
    assert!(
        (out["surface.roughness"][0] - 0.375).abs() < 1e-6,
        "0.75 × 0.5"
    );
}

#[test]
fn values_are_data_and_plain_graphs_emit_as_before() {
    let code = |g| emit_slang(&compile(&g));
    let mut other = tinted();
    other
        .nodes
        .get_mut("tint")
        .unwrap()
        .inputs
        .insert("value".into(), colour([0.0; 4]));
    other
        .nodes
        .get_mut("gloss")
        .unwrap()
        .inputs
        .insert("value".into(), f(0.1));
    assert_eq!(
        compile(&tinted()).shape(),
        compile(&other).shape(),
        "defaults are data"
    );
    assert_eq!(code(tinted()), code(other));
    assert!(code(tinted()).contains("cx.d.instance(1u)"));
    let plain = graph(
        &[("n", node("noise.fbm", &[("scale", f(4.0))]))],
        &[("surface.roughness", link("n", "out"))],
    );
    let p = compile(&plain);
    assert!(!p.reads_instance() && p.instance_rows() == 0);
    assert!(p.instance_block([1.0; 4], &|_| Some([1.0; 4])).is_empty());
    let text = emit_slang(&p);
    assert!(!text.contains("instance"), "no per-instance code:\n{text}");
}

#[test]
fn custom_data_alone_is_a_one_row_block() {
    let g = graph(
        &[("custom", node("input.instance_custom", &[]))],
        &[("surface.base_color", link("custom", "out"))],
    );
    let p = compile(&g);
    assert!(p.reads_instance() && p.instance_params().is_empty());
    assert_eq!(
        p.instance_block([0.1, 0.2, 0.3, 0.4], &|_| None),
        [[0.1, 0.2, 0.3, 0.4]]
    );
}

#[test]
fn bad_declarations_are_refused_at_their_node() {
    let linked = graph(
        &[
            ("n", node("noise.fbm", &[])),
            ("p", node("instance.float", &[("value", link("n", "out"))])),
        ],
        &[("surface.roughness", link("p", "out"))],
    );
    let e = ShaderProgram::compile(&linked, &targets()).expect_err("a linked default");
    assert_eq!(e[0].node.as_deref(), Some("p"));
    assert!(e[0].message.contains("not a link"), "{}", e[0].message);
    let wide = graph(
        &[("p", node("instance.float", &[("value", colour([1.0; 4]))]))],
        &[("surface.roughness", link("p", "out"))],
    );
    let e = ShaderProgram::compile(&wide, &targets()).expect_err("a wide default");
    assert_eq!(e[0].pin.as_deref(), Some("value"));
    let nan = graph(
        &[("p", node("instance.float", &[("value", f(f64::NAN))]))],
        &[("surface.roughness", link("p", "out"))],
    );
    assert!(
        ShaderProgram::compile(&nan, &targets()).is_err(),
        "a NaN default"
    );
}

#[test]
fn at_most_sixteen_parameters_fit_a_block() {
    let names: Vec<String> = (0..=MAX_INSTANCE_PARAMS)
        .map(|i| format!("p{i:02}"))
        .collect();
    let mut nodes = Vec::new();
    let mut sum = None::<String>;
    for (i, name) in names.iter().enumerate() {
        nodes.push((name.clone(), node("instance.float", &[])));
        let s = format!("s{i:02}");
        let a = sum.as_ref().map_or(f(0.0), |prev| link(prev, "out"));
        nodes.push((
            s.clone(),
            node("math.add", &[("a", a), ("b", link(name, "out"))]),
        ));
        sum = Some(s);
    }
    let refs: Vec<(&str, concordia_graph::Node)> =
        nodes.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let g = graph(
        &refs,
        &[("surface.roughness", link(sum.as_ref().unwrap(), "out"))],
    );
    let e = ShaderProgram::compile(&g, &targets()).expect_err("seventeen");
    assert!(e[0].message.contains("at most 16"), "{}", e[0].message);
    assert_eq!(INSTANCE_ROWS, MAX_INSTANCE_PARAMS + 1);
}
