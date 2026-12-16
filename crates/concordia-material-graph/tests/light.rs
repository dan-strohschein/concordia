//! The light stage (M21 21.16): `light.diffuse` and `light.specular` run once per light, read the
//! `light.*` context nodes (refused anywhere else), refuse pixel-only ops, get their own
//! generated `shader_light`, and evaluate on the CPU exactly as written.

mod support;

use std::collections::BTreeMap;

use concordia_material_graph::{
    LIGHT_DIFFUSE, LIGHT_SPECULAR, ShaderGraph, ShaderIn, ShaderLight, ShaderProgram, Stage,
    emit_slang,
};
use support::{f, graph, link, node, targets};

/// The test targets plus the light drives.
fn light_targets() -> BTreeMap<String, u8> {
    let mut t = targets();
    t.insert(LIGHT_DIFFUSE.to_owned(), 3);
    t.insert(LIGHT_SPECULAR.to_owned(), 3);
    t
}

fn compile(g: &ShaderGraph) -> Result<ShaderProgram, String> {
    ShaderProgram::compile(g, &light_targets()).map_err(|e| format!("{e:?}"))
}

/// Diffuse = max(N·L, 0) × colour × attenuation; the surface's roughness is a constant.
fn lambert() -> ShaderGraph {
    graph(
        &[
            ("n", node("light.normal", &[])),
            ("l", node("light.direction", &[])),
            ("c", node("light.color", &[])),
            ("a", node("light.attenuation", &[])),
            (
                "nl",
                node(
                    "vector.dot",
                    &[("a", link("n", "out")), ("b", link("l", "out"))],
                ),
            ),
            (
                "lit",
                node("math.max", &[("a", link("nl", "out")), ("b", f(0.0))]),
            ),
            (
                "ca",
                node(
                    "math.mul",
                    &[("a", link("c", "out")), ("b", link("a", "out"))],
                ),
            ),
            (
                "out",
                node(
                    "math.mul",
                    &[("a", link("ca", "out")), ("b", link("lit", "out"))],
                ),
            ),
        ],
        &[
            (LIGHT_DIFFUSE, link("out", "out")),
            ("surface.roughness", f(0.4)),
        ],
    )
}

#[test]
fn the_light_drives_are_the_light_stage() {
    assert_eq!(Stage::of(LIGHT_DIFFUSE), Stage::Light);
    assert_eq!(Stage::of(LIGHT_SPECULAR), Stage::Light);
    assert_eq!(Stage::of("surface.roughness"), Stage::Pixel);
    let p = compile(&lambert()).unwrap();
    assert!(p.lights());
    assert!(
        !compile(&graph(&[], &[("surface.roughness", f(0.5))]))
            .unwrap()
            .lights()
    );
}

#[test]
fn light_nodes_are_refused_outside_the_light_stage() {
    let g = graph(
        &[("a", node("light.attenuation", &[]))],
        &[("surface.roughness", link("a", "out"))],
    );
    let err = compile(&g).unwrap_err();
    assert!(
        err.contains("light.attenuation") && err.contains("per pixel"),
        "{err}"
    );
}

#[test]
fn pixel_only_nodes_are_refused_in_the_light_stage() {
    let g = graph(
        &[("s", node("scene.color", &[]))],
        &[(LIGHT_DIFFUSE, link("s", "out"))],
    );
    let err = compile(&g).unwrap_err();
    assert!(
        err.contains("scene.color") && err.contains("per light"),
        "{err}"
    );
}

#[test]
fn the_light_function_evaluates_on_the_cpu() {
    let p = compile(&lambert()).unwrap();
    let input = ShaderIn {
        light: ShaderLight {
            direction: [0.6, 0.0, 0.8],
            color: [2.0, 1.0, 0.5],
            attenuation: 3.0,
            normal: [0.0, 0.0, 1.0],
            ..ShaderLight::default()
        },
        ..ShaderIn::default()
    };
    let [diffuse, specular] = p.eval_light(&input, &|_, _| [1.0; 4]).unwrap();
    let want = [2.0 * 3.0 * 0.8, 3.0 * 0.8, 0.5 * 3.0 * 0.8];
    for k in 0..3 {
        assert!((diffuse[k] - want[k]).abs() < 1e-5, "{diffuse:?}");
    }
    assert_eq!(specular, [0.0; 3], "undriven: zero");
    let plain = compile(&graph(&[], &[("surface.roughness", f(0.5))])).unwrap();
    assert!(plain.eval_light(&input, &|_, _| [1.0; 4]).is_none());
}

#[test]
fn the_light_stage_gets_its_own_function() {
    let p = compile(&lambert()).unwrap();
    let code = emit_slang(&p);
    let (run, light) = code.split_once("void shader_light<").expect("shader_light");
    assert!(
        !run.contains("li.direction"),
        "the light stays out of shader_run:\n{run}"
    );
    assert!(
        light.contains("li.direction") && light.contains("diffuse ="),
        "{light}"
    );
    let plain = compile(&graph(&[], &[("surface.roughness", f(0.5))])).unwrap();
    assert!(!emit_slang(&plain).contains("shader_light"));
}
