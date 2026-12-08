//! Checking shader graphs (ADR-0386): every problem names its node and pin or drive, widths
//! broadcast only from single numbers, and loops are refused.

mod support;

use concordia_graph::{Input, Literal};
use concordia_material_graph::{ShaderError, ShaderProgram};
use support::{compile, f, graph, link, node, targets};

fn errors(g: &concordia_material_graph::ShaderGraph) -> Vec<ShaderError> {
    ShaderProgram::compile(g, &targets()).expect_err("refused")
}

#[test]
fn noise_driving_roughness_compiles_to_one_step_per_reached_node() {
    let g = graph(
        &[
            ("n", node("noise.fbm", &[("scale", f(4.0))])),
            ("unused", node("math.sin", &[])),
        ],
        &[("surface.roughness", link("n", "out"))],
    );
    let p = compile(&g);
    assert_eq!(p.steps().len(), 1, "only reached nodes compile");
    assert_eq!(p.steps()[0].op.op, "noise.fbm");
    assert_eq!(p.slots(), &[[4.0, 0.0, 0.0, 0.0]]);
    assert!(p.drives_target("surface.roughness"));
}

#[test]
fn unknown_ops_pins_and_links_name_their_place() {
    let g = graph(
        &[
            ("a", node("math.nope", &[])),
            ("b", node("math.add", &[("c", f(1.0))])),
            ("c", node("math.add", &[("a", link("ghost", "out"))])),
            ("d", node("math.add", &[("a", link("c", "rgb"))])),
        ],
        &[],
    );
    let e = errors(&g);
    let at: Vec<String> = e.iter().map(ShaderError::pointer).collect();
    assert_eq!(
        at,
        [
            "shader.nodes.a",
            "shader.nodes.b.c",
            "shader.nodes.c.a",
            "shader.nodes.d.a"
        ],
        "{e:?}"
    );
    assert!(e[0].message.contains("math.nope"));
    assert!(e[2].message.contains("ghost"));
}

#[test]
fn a_loop_is_refused_with_its_path() {
    let g = graph(
        &[
            ("a", node("math.add", &[("a", link("b", "out"))])),
            ("b", node("math.mul", &[("a", link("a", "out"))])),
        ],
        &[("surface.metallic", link("a", "out"))],
    );
    let e = errors(&g);
    assert!(e.iter().any(|e| e.message.contains("a → b → a")), "{e:?}");
}

#[test]
fn a_single_number_splats_but_mismatched_vectors_are_refused() {
    let splat = graph(
        &[
            (
                "m",
                node("math.mul", &[("a", link("p", "out")), ("b", f(2.0))]),
            ),
            ("p", node("input.position", &[])),
        ],
        &[("surface.emissive", link("m", "out"))],
    );
    let p = compile(&splat);
    assert_eq!((p.steps()[1].generic, p.steps()[1].width), (3, 3));

    let mixed = graph(
        &[
            (
                "m",
                node(
                    "math.add",
                    &[("a", link("p", "out")), ("b", link("u", "out"))],
                ),
            ),
            ("p", node("input.position", &[])),
            ("u", node("input.uv0", &[])),
        ],
        &[("surface.emissive", link("m", "out"))],
    );
    let e = errors(&mixed);
    assert_eq!(e[0].pointer(), "shader.nodes.m.b");
    assert!(e[0].message.contains("widths must match"), "{e:?}");
}

#[test]
fn drives_take_their_width_a_single_number_or_rgb_for_a_colour() {
    let p = graph(
        &[("p", node("input.position", &[]))],
        &[("surface.base_color", link("p", "out"))],
    );
    compile(&p);
    let scalar = graph(
        &[("t", node("input.time", &[]))],
        &[("surface.base_color", link("t", "out"))],
    );
    compile(&scalar);
    let uv = graph(
        &[("u", node("input.uv0", &[]))],
        &[("surface.normal", link("u", "out"))],
    );
    let e = errors(&uv);
    assert_eq!(e[0].pointer(), "shader.drives.surface.normal");
    assert!(e[0].message.contains("takes 3 numbers, not 2"), "{e:?}");
}

#[test]
fn unknown_drive_targets_list_the_known_ones() {
    let g = graph(
        &[("t", node("input.time", &[]))],
        &[("surface.shininess", link("t", "out"))],
    );
    let e = errors(&g);
    assert_eq!(e[0].drive.as_deref(), Some("surface.shininess"));
    assert!(e[0].message.contains("surface.roughness"), "{e:?}");
}

#[test]
fn textures_go_only_into_texture_pins_and_are_listed_once() {
    let tex = Input::Value(Literal::Text("asset:rust".into()));
    let g = graph(
        &[
            ("a", node("texture.sample", &[("texture", tex.clone())])),
            (
                "b",
                node(
                    "texture.sample",
                    &[("texture", tex.clone()), ("uv", link("t", "out"))],
                ),
            ),
            (
                "t",
                node(
                    "uv.tile",
                    &[("scale", Input::Value(Literal::Vec2([4.0, 4.0])))],
                ),
            ),
            (
                "m",
                node(
                    "math.mul",
                    &[("a", link("a", "rgb")), ("b", link("b", "rgb"))],
                ),
            ),
        ],
        &[("surface.emissive", link("m", "out"))],
    );
    let p = compile(&g);
    assert_eq!(p.textures(), ["asset:rust"]);

    let missing = graph(
        &[("a", node("texture.sample", &[]))],
        &[("surface.metallic", link("a", "r"))],
    );
    assert_eq!(errors(&missing)[0].pointer(), "shader.nodes.a.texture");
    let wrong = graph(
        &[("a", node("math.sin", &[("x", tex)]))],
        &[("surface.metallic", link("a", "out"))],
    );
    assert!(errors(&wrong)[0].message.contains("not a texture"));
}

#[test]
fn the_shape_ignores_values_but_not_wiring() {
    let at = |scale: f64, op: &str| {
        let g = graph(
            &[("n", node(op, &[("scale", f(scale))]))],
            &[("surface.roughness", link("n", "out"))],
        );
        compile(&g).shape()
    };
    assert_eq!(at(1.0, "noise.fbm"), at(9.0, "noise.fbm"));
    assert_ne!(at(1.0, "noise.fbm"), at(1.0, "noise.value"));
}

/// Drives reaching the time, the camera or the view change from frame to frame on a still
/// surface (cached shadows redraw them); the rest do not.
#[test]
fn per_frame_drives_are_those_reaching_the_time_camera_or_view() {
    let g = graph(
        &[
            ("pan", node("uv.pan", &[])),
            (
                "cells",
                node("pattern.checker", &[("uv", link("pan", "out"))]),
            ),
            ("rim", node("view.fresnel", &[])),
            ("n", node("noise.value", &[])),
            ("pulse", node("input.time_sine", &[])),
        ],
        &[
            ("blend.mix", f(0.5)),
            ("surface.base_color", link("cells", "out")),
            ("surface.emissive", link("pulse", "out")),
            ("surface.metallic", link("n", "out")),
            ("surface.roughness", link("rim", "out")),
        ],
    );
    let p = compile(&g);
    let targets: Vec<&str> = p.drives().iter().map(|d| d.target.as_str()).collect();
    assert_eq!(
        targets,
        [
            "blend.mix",
            "surface.base_color",
            "surface.emissive",
            "surface.metallic",
            "surface.roughness"
        ]
    );
    let per_frame: Vec<bool> = (0..5).map(|d| p.per_frame(d)).collect();
    assert_eq!(per_frame, [false, true, true, false, true]);
    assert!(!p.per_frame(5), "no such drive");
}
