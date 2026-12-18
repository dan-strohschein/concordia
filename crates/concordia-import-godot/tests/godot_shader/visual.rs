//! VisualShader node graphs (M21 21.65): each fixture graph generates code that translates to a
//! Slang material, each node family generates its formula, and an unknown node stands in as zeros
//! with a note naming its class while the rest of the material translates.

use std::path::Path;

use concordia_import_godot::document::ResourceDocument;
use concordia_import_godot::shader::translate::Outcome;
use concordia_import_godot::shader::visual::{VisualCode, generate};
use concordia_import_godot::text::ResourceRef;

use crate::support::run;

const VISUAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/visual");

/// The fixture graph `name` generated.
fn generated(name: &str) -> VisualCode {
    let text = std::fs::read_to_string(Path::new(VISUAL).join(format!("{name}.tres"))).unwrap();
    let doc = ResourceDocument::parse(&text).unwrap();
    let main = doc.resource.as_ref().unwrap();
    generate(&doc, &main.properties).unwrap()
}

/// `name` generated, asserting its code translates to Slang with no stand-in nodes.
fn translated(name: &str) -> String {
    let v = generated(name);
    assert!(v.notes.is_empty(), "{name}: {:#?}\n{}", v.notes, v.code);
    let t = run(&v.code);
    assert!(
        matches!(t.outcome, Outcome::Slang(_)),
        "{name} doesn't translate: {:?}\n{}",
        t.outcome,
        v.code
    );
    v.code
}

fn assert_has(code: &str, parts: &[&str]) {
    for p in parts {
        assert!(code.contains(p), "missing `{p}` in:\n{code}");
    }
}

#[test]
fn every_fixture_graph_translates() {
    for name in ["basic", "math", "stages"] {
        translated(name);
    }
}

/// Inputs, constants, parameters (their hints and defaults), operators, a sampler port, UV
/// panning, expanded ports and the render modes.
#[test]
fn inputs_parameters_and_operators_generate_their_code() {
    let code = translated("basic");
    assert_has(
        &code,
        &[
            "shader_type spatial;",
            "render_mode cull_disabled, unshaded;",
            "uniform vec4 Tint : source_color = vec4(1.0, 0.5, 0.25, 0.75);",
            "uniform sampler2D Mask : source_color, repeat_enable;",
            "uniform vec2 Speed = vec2(0.5, 0.0);",
            "uniform float Glow : hint_range(0.0, 4.0) = 2.0;",
            "uniform bool Flip;",
            "vec2(TIME) * Speed + UV",
            "texture(Mask, n_out8p0)",
            "n_out4p0.x * Tint.w",
            "Tint.xyz * vec3(Glow)",
            "ALBEDO = n_out10p0;",
            "ALPHA = n_out5p0;",
            "ROUGHNESS = 0.5;",
            "vec3 n_out12p0 = vec3(0.0, 1.0, 0.0);",
            "NORMAL = n_out12p0;",
            "(Flip ? 1.0 : 0.25)",
        ],
    );
}

/// Functions, mix/step/smoothstep/clamp, fresnel, dot, length, compare, if, switch, remap,
/// colour ops and an expression node.
#[test]
fn math_nodes_generate_their_formulas() {
    let code = translated("math");
    assert_has(
        &code,
        &[
            "sin(UV.x)",
            "1.0 - (UV.y)",
            "clamp(n_out6p0, 0.0, 1.0)",
            "step(0.5, UV.x)",
            "smoothstep(0.0, 1.0, UV.y)",
            "clamp(n_out10p0, 0.1, 0.9)",
            "pow(1.0 - clamp(dot(NORMAL, VIEW), 0.0, 1.0), 3.0)",
            "dot(vec3(0.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0))",
            "length(UV)",
            "0.2 + (1.0 - 0.2) * ((n_out14p0 - 0.0) / (1.4 - 0.0))",
            "(n_out17p0 > 0.0)",
            "if (abs(UV.x - 0.5) < 1.0e-5)",
            "mix(n_out7p0, n_out16p0, n_out9p0)",
            "vec3(1.0) - (vec3(1.0) - n_out8p0) * (vec3(1.0) - n_out18p0)",
            "col = vec3(uv, x);",
            "ALPHA = n_out18p1;",
            "METALLIC = n_out12p0;",
        ],
    );
}

/// The vertex billboard, a node's own texture, proximity fade and a light stage.
#[test]
fn stages_and_scene_reads_generate() {
    let v = generated("stages");
    assert_eq!(
        v.textures,
        vec![(
            "tex_frg_2".to_owned(),
            ResourceRef::External("1_grain".to_owned())
        )]
    );
    let code = translated("stages");
    assert_has(
        &code,
        &[
            "render_mode blend_add, shadows_disabled;",
            "uniform sampler2D tex_frg_2 : source_color;",
            "uniform sampler2D depth_tex_frg_3 : hint_depth_texture;",
            "void vertex() {",
            "MODELVIEW_MATRIX = n_out2p0;",
            "length(MODEL_MATRIX[0].xyz)",
            "smoothstep(n_pos3.z + 0.5, n_pos3.z, VERTEX.z)",
            "ALBEDO = n_out2p0.xyz;",
            "void light() {",
            "DIFFUSE_LIGHT = n_out6p0;",
            "dot(LIGHT, NORMAL)",
        ],
    );
}

/// An unknown node stands in as zeros with a note naming its class; the material still translates.
#[test]
fn an_unknown_node_stands_in_and_is_named() {
    let v = generated("unknown");
    assert_eq!(v.notes.len(), 1, "{:#?}", v.notes);
    let note = &v.notes[0];
    assert_eq!(note.class, "VisualShaderNodeCurveTexture");
    assert_eq!(note.at, "nodes/fragment/2");
    assert!(
        note.message.contains("isn't translated"),
        "{}",
        note.message
    );
    assert_has(
        &v.code,
        &[
            "vec3(0.0) + vec3(0.25, 0.5, 1.0)",
            "vec4 n_out4p0 = vec4(1.0, 1.0, 1.0, 0.5);",
            "EMISSION = n_out4p0.xyz;",
        ],
    );
    assert!(
        matches!(run(&v.code).outcome, Outcome::Slang(_)),
        "{}",
        v.code
    );
}

/// Particles, sky and fog graphs aren't generated; the error says which mode.
#[test]
fn other_modes_are_refused_with_their_name() {
    let doc = ResourceDocument::parse(
        "[gd_resource type=\"VisualShader\" format=3]\n\n[resource]\nmode = 3\n",
    )
    .unwrap();
    let main = doc.resource.as_ref().unwrap();
    let e = generate(&doc, &main.properties).unwrap_err();
    assert!(e.to_string().contains("sky"), "{e}");
}
