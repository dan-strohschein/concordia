//! The vertex stage (M21 21.13, ADR-0441): World Position Offset drives run per vertex, refuse
//! ops that need the pixel stage, get their own generated function, and are clamped to a bound
//! on the CPU exactly as the GPU's `sg_clamp_length` does.

mod support;

use std::collections::BTreeMap;

use concordia_graph::{Input, Literal};
use concordia_material_graph::{
    ShaderGraph, ShaderIn, ShaderProgram, Stage, WORLD_POSITION_OFFSET, clamp_length, emit_slang,
};
use support::{f, graph, link, node, point, targets};

/// The test targets plus the World Position Offset.
fn vertex_targets() -> BTreeMap<String, u8> {
    let mut t = targets();
    t.insert(WORLD_POSITION_OFFSET.to_owned(), 3);
    t
}

fn compile(g: &ShaderGraph) -> ShaderProgram {
    ShaderProgram::compile(g, &vertex_targets()).unwrap_or_else(|e| panic!("compile: {e:?}"))
}

fn v3(v: [f32; 3]) -> Input {
    Input::Value(Literal::Vec3(v))
}

/// A sway: `amplitude` along x, scaled by a one-second sine of the time, the object's random
/// number and the first UV's v (the top of a quad moves, its base stays).
fn sway(amplitude: f32) -> ShaderGraph {
    graph(
        &[
            ("wave", node("input.time_sine", &[("period", f(1.0))])),
            ("rnd", node("input.object_random", &[])),
            ("uv", node("input.uv0", &[])),
            ("v", node("vector.split", &[("v", link("uv", "out"))])),
            (
                "wr",
                node(
                    "math.mul",
                    &[("a", link("wave", "out")), ("b", link("rnd", "out"))],
                ),
            ),
            (
                "wv",
                node(
                    "math.mul",
                    &[("a", link("wr", "out")), ("b", link("v", "y"))],
                ),
            ),
            ("p", node("param.float", &[("value", f(1.0))])),
            (
                "k",
                node(
                    "math.mul",
                    &[("a", link("wv", "out")), ("b", link("p", "out"))],
                ),
            ),
            (
                "off",
                node(
                    "math.mul",
                    &[("a", link("k", "out")), ("b", v3([amplitude, 0.0, 0.0]))],
                ),
            ),
            ("n", node("noise.value", &[("scale", f(3.0))])),
        ],
        &[
            (WORLD_POSITION_OFFSET, link("off", "out")),
            ("surface.roughness", link("n", "out")),
        ],
    )
}

fn at(time: f32, uv: [f32; 2], random: f32) -> ShaderIn {
    ShaderIn {
        time,
        random,
        ..point(uv)
    }
}

#[test]
fn stages_follow_the_target() {
    assert_eq!(Stage::of(WORLD_POSITION_OFFSET), Stage::Vertex);
    assert_eq!(Stage::of("surface.base_color"), Stage::Pixel);
    let p = compile(&sway(0.5));
    let d = p.vertex_drive().expect("a vertex drive");
    assert_eq!(p.drives()[d].target, WORLD_POSITION_OFFSET);
    let pixel_only = support::compile(&graph(
        &[("n", node("noise.value", &[]))],
        &[("surface.roughness", link("n", "out"))],
    ));
    assert_eq!(pixel_only.vertex_drive(), None);
}

/// Time, positions, UVs, parameters and the object's random number run per vertex; texture
/// reads are refused there, naming the node and why, though the pixel stage may use them.
#[test]
fn the_vertex_stage_refuses_texture_reads() {
    let tex = || Input::Value(Literal::Text("builtin:texture/white".into()));
    let refused = graph(
        &[
            ("t", node("param.texture", &[("texture", tex())])),
            (
                "s",
                node("texture.sample", &[("texture", link("t", "out"))]),
            ),
            (
                "off",
                node("math.mul", &[("a", link("s", "rgb")), ("b", f(0.1))]),
            ),
        ],
        &[(WORLD_POSITION_OFFSET, link("off", "out"))],
    );
    let e = ShaderProgram::compile(&refused, &vertex_targets()).expect_err("refused");
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].pointer(), "shader.nodes.s");
    assert!(e[0].message.contains("texture.sample"), "{}", e[0].message);
    assert!(e[0].message.contains("per vertex"), "{}", e[0].message);
    assert!(e[0].message.contains("derivatives"), "{}", e[0].message);
    let pixel = graph(
        &[
            ("t", node("param.texture", &[("texture", tex())])),
            (
                "s",
                node("texture.sample", &[("texture", link("t", "out"))]),
            ),
        ],
        &[("surface.base_color", link("s", "out"))],
    );
    ShaderProgram::compile(&pixel, &vertex_targets()).expect("the pixel stage reads textures");
    let fine = graph(
        &[
            ("pos", node("input.position", &[])),
            ("obj", node("input.object_position", &[])),
            ("nrm", node("input.normal", &[])),
            ("cam", node("input.camera_position", &[])),
            (
                "a",
                node(
                    "math.add",
                    &[("a", link("pos", "out")), ("b", link("obj", "out"))],
                ),
            ),
            (
                "b",
                node(
                    "math.add",
                    &[("a", link("a", "out")), ("b", link("nrm", "out"))],
                ),
            ),
            (
                "c",
                node(
                    "math.sub",
                    &[("a", link("b", "out")), ("b", link("cam", "out"))],
                ),
            ),
            (
                "n",
                node("noise.gradient", &[("position", link("c", "out"))]),
            ),
            (
                "off",
                node(
                    "math.mul",
                    &[("a", link("n", "out")), ("b", v3([0.0, 0.1, 0.0]))],
                ),
            ),
        ],
        &[(WORLD_POSITION_OFFSET, link("off", "out"))],
    );
    compile(&fine);
    compile(&sway(0.5));
}

/// Exactly the ops sampling a texture (a texture parameter only passes one along) and the scene
/// reads (M21 21.15) are pixel-only; the rest of the library runs per vertex.
#[test]
fn only_texture_and_scene_reads_are_pixel_only() {
    use concordia_material_graph::{PinTy, Res};
    for o in concordia_material_graph::ops() {
        let samples = o.result != Res::Texture && o.inputs.iter().any(|i| i.ty == PinTy::Texture);
        let scene = o.family == "scene";
        assert_eq!(o.pixel_only().is_some(), samples || scene, "{}", o.op);
    }
    assert!(
        concordia_material_graph::op("texture.sample")
            .unwrap()
            .pixel_only()
            .is_some()
    );
    assert!(
        concordia_material_graph::op("input.time")
            .unwrap()
            .pixel_only()
            .is_none()
    );
}

/// The vertex drive gets `shader_wpo`, clamped by the bound slot after the literals;
/// `shader_run` leaves it and what only it reaches out. A graph without one emits as before.
#[test]
fn the_offset_gets_its_own_function() {
    let p = compile(&sway(0.5));
    let code = emit_slang(&p);
    let (run, wpo) = code.split_once("float3 shader_wpo").expect("shader_wpo");
    assert!(
        !run.contains("sin(cx.i.time"),
        "the sway stays out of shader_run:\n{run}"
    );
    assert!(run.contains("noise"), "{run}");
    assert!(wpo.contains("sin(cx.i.time"), "{wpo}");
    assert!(
        !wpo.contains("noise"),
        "the roughness stays out of shader_wpo:\n{wpo}"
    );
    assert!(
        code.contains(&format!("SHADER_WPO_BOUND = {};", p.slots().len())),
        "{code}"
    );
    assert!(wpo.contains("sg_clamp_length"), "{wpo}");
    let still = support::compile(&graph(
        &[("n", node("noise.value", &[]))],
        &[("surface.roughness", link("n", "out"))],
    ));
    let plain = emit_slang(&still);
    assert!(!plain.contains("shader_wpo") && !plain.contains("SHADER_WPO_BOUND"));
}

/// The CPU offset follows the inputs and is clamped to the bound's length; it is deterministic.
#[test]
fn the_cpu_offset_is_clamped_and_deterministic() {
    let p = compile(&sway(0.5));
    let quarter = at(0.25, [0.0, 1.0], 1.0);
    let o = p.eval_offset(&quarter, 10.0).unwrap();
    assert!(
        (o[0] - 0.5).abs() < 1e-5 && o[1] == 0.0 && o[2] == 0.0,
        "{o:?}"
    );
    let base = p.eval_offset(&at(0.25, [0.0, 0.0], 1.0), 10.0).unwrap();
    assert_eq!(base, [0.0; 3], "the base stays");
    let clamped = p.eval_offset(&quarter, 0.2).unwrap();
    assert!((clamped[0] - 0.2).abs() < 1e-6, "{clamped:?}");
    assert_eq!(p.eval_offset(&quarter, 10.0), Some(o), "deterministic");
    let none = support::compile(&graph(
        &[("n", node("noise.value", &[]))],
        &[("surface.roughness", link("n", "out"))],
    ));
    assert_eq!(none.eval_offset(&quarter, 1.0), None);
    let later = p.eval_offset(&at(0.75, [0.0, 1.0], 1.0), 10.0).unwrap();
    assert!((later[0] + 0.5).abs() < 1e-5, "it sways back: {later:?}");
}

#[test]
fn clamp_length_shortens_only_long_vectors() {
    assert_eq!(clamp_length([3.0, 4.0, 0.0], 10.0), [3.0, 4.0, 0.0]);
    let c = clamp_length([3.0, 4.0, 0.0], 1.0);
    assert!((c[0] - 0.6).abs() < 1e-6 && (c[1] - 0.8).abs() < 1e-6);
    assert_eq!(clamp_length([3.0, 4.0, 0.0], 0.0), [0.0; 3]);
    assert_eq!(clamp_length([0.0; 3], 0.0), [0.0; 3]);
}

/// The time and the camera make a vertex drive per-frame, as they do a pixel drive.
#[test]
fn a_swaying_offset_is_per_frame() {
    let p = compile(&sway(0.5));
    let d = p.vertex_drive().unwrap();
    assert!(p.per_frame(d));
    let still = compile(&graph(
        &[("pos", node("input.position", &[]))],
        &[(WORLD_POSITION_OFFSET, link("pos", "out"))],
    ));
    assert!(!still.per_frame(still.vertex_drive().unwrap()));
}
