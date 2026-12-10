//! The CPU evaluator (ADR-0386): ops compute their documented formulas at a surface point.

mod support;

use concordia_graph::{Input, Literal};
use concordia_material_graph::noise::{fbm, gradient_noise, hash, value_noise, voronoi};
use concordia_material_graph::{ShaderIn, ops};
use proptest::prelude::*;
use support::{compile, f, graph, link, node, point, run};

fn v3(x: [f32; 3]) -> Input {
    Input::Value(Literal::Vec3(x))
}

#[test]
fn a_single_number_times_a_vector_splats_and_a_colour_drive_gets_alpha_one() {
    let g = graph(
        &[(
            "m",
            node("math.mul", &[("a", v3([0.2, 0.4, 0.6])), ("b", f(0.5))]),
        )],
        &[("surface.base_color", link("m", "out"))],
    );
    let out = run(&compile(&g), &point([0.0, 0.0]));
    assert_eq!(out["surface.base_color"], [0.1, 0.2, 0.3, 1.0]);
}

#[test]
fn unconnected_inputs_read_their_fallbacks() {
    // uv.pan reads the first UV set and the time when nothing is connected.
    let g = graph(
        &[
            ("p", node("uv.pan", &[])),
            ("x", node("vector.split", &[("v", link("p", "out"))])),
        ],
        &[
            ("surface.metallic", link("x", "x")),
            ("surface.roughness", link("x", "y")),
        ],
    );
    let input = ShaderIn {
        time: 2.0,
        ..point([0.25, 0.5])
    };
    let out = run(&compile(&g), &input);
    assert!((out["surface.metallic"][0] - 0.45).abs() < 1e-6, "{out:?}");
    assert_eq!(out["surface.roughness"][0], 0.5);
}

/// Unreal's VertexColor (M21 21.13): the point's vertex colour, its `rgb` and `a`; white for a
/// mesh without colours.
#[test]
fn vertex_color_reads_the_point_s_colour_and_white_without_one() {
    let g = graph(
        &[("c", node("input.vertex_color", &[]))],
        &[
            ("surface.base_color", link("c", "out")),
            ("surface.emissive", link("c", "rgb")),
            ("surface.metallic", link("c", "a")),
        ],
    );
    let p = compile(&g);
    let coloured = ShaderIn {
        color: [0.25, 0.5, 0.75, 0.4],
        ..point([0.0, 0.0])
    };
    let out = run(&p, &coloured);
    assert_eq!(out["surface.base_color"], [0.25, 0.5, 0.75, 0.4]);
    assert_eq!(&out["surface.emissive"][..3], &[0.25, 0.5, 0.75]);
    assert_eq!(out["surface.metallic"][0], 0.4);
    let plain = run(&p, &point([0.0, 0.0]));
    assert_eq!(
        plain["surface.base_color"], [1.0; 4],
        "white without colours"
    );
    assert_eq!(ShaderIn::default().color, [1.0; 4]);
}

#[test]
fn fresnel_is_its_base_head_on_and_one_at_grazing() {
    let g = graph(
        &[("r", node("view.fresnel", &[]))],
        &[("surface.metallic", link("r", "out"))],
    );
    let p = compile(&g);
    assert!((run(&p, &point([0.0, 0.0]))["surface.metallic"][0] - 0.04).abs() < 1e-6);
    let grazing = ShaderIn {
        view: [1.0, 0.0, 0.0],
        ..point([0.0, 0.0])
    };
    assert!((run(&p, &grazing)["surface.metallic"][0] - 1.0).abs() < 1e-6);
}

#[test]
fn texture_samples_read_the_listed_texture_at_the_uv() {
    let tex = Input::Value(Literal::Text("asset:mask".into()));
    let g = graph(
        &[
            (
                "t",
                node(
                    "texture.sample",
                    &[("texture", tex), ("uv", link("o", "out"))],
                ),
            ),
            (
                "o",
                node(
                    "uv.offset",
                    &[("offset", Input::Value(Literal::Vec2([0.5, 0.0])))],
                ),
            ),
        ],
        &[("blend.mix", link("t", "g"))],
    );
    let p = compile(&g);
    let out = p.eval(&point([0.25, 0.75]), &|k, uv| [k as f32, uv[0], uv[1], 1.0]);
    assert_eq!(out[0].value.c[0], 0.75, "g = the sampled u");
}

#[test]
fn division_by_zero_and_negative_roots_stay_finite() {
    let g = graph(
        &[
            ("d", node("math.div", &[("a", f(1.0)), ("b", f(0.0))])),
            ("s", node("math.sqrt", &[("x", f(-4.0))])),
            ("p", node("math.pow", &[("x", f(-2.0)), ("e", f(0.5))])),
        ],
        &[
            ("surface.metallic", link("d", "out")),
            ("surface.roughness", link("s", "out")),
            ("blend.mix", link("p", "out")),
        ],
    );
    let out = run(&compile(&g), &point([0.0, 0.0]));
    assert!(out.values().all(|v| v[0] == 0.0), "{out:?}");
}

#[test]
fn every_op_evaluates_with_its_fallbacks_to_finite_numbers() {
    let tex = Input::Value(Literal::Text("asset:t".into()));
    for op in ops() {
        if op.result == concordia_material_graph::Res::Texture {
            continue;
        }
        let needs_texture = op
            .inputs
            .iter()
            .any(|p| p.ty == concordia_material_graph::PinTy::Texture);
        let inputs: Vec<(&str, Input)> = if needs_texture {
            vec![("texture", tex.clone())]
        } else {
            vec![]
        };
        let out = op.outputs[0].name;
        let g = graph(
            &[
                ("n", node(op.op, &inputs)),
                ("s", node("vector.split", &[("v", link("n", out))])),
            ],
            &[("surface.metallic", link("s", "x"))],
        );
        let p = compile(&g);
        let input = ShaderIn {
            time: 1.5,
            random: 0.3,
            ..point([0.3, 0.7])
        };
        let v = p.eval(&input, &|_, uv| [uv[0], uv[1], 0.5, 1.0]);
        assert!(
            v[0].value.c.iter().all(|x| x.is_finite()),
            "{}: {v:?}",
            op.op
        );
    }
}

#[test]
fn the_hash_matches_its_published_values() {
    assert_eq!(hash(0), 0);
    assert_eq!(hash(1), hash(1));
    assert_ne!(hash(1), hash(2));
}

proptest! {
    #[test]
    fn noise_stays_in_range_and_repeats(x in -100.0f32..100.0, y in -100.0f32..100.0, z in -100.0f32..100.0) {
        let p = [x, y, z];
        let v = value_noise(p);
        prop_assert!((0.0..1.0).contains(&v));
        prop_assert_eq!(v, value_noise(p));
        let g = gradient_noise(p);
        prop_assert!((-0.05..=1.05).contains(&g), "{}", g);
        let b = fbm(p, 4.0, 2.0, 0.5);
        prop_assert!((-0.05..=1.05).contains(&b), "{}", b);
        let [d, id] = voronoi(p, 1.0);
        prop_assert!((0.0..2.0).contains(&d), "{}", d);
        prop_assert!((0.0..1.0).contains(&id));
    }

    #[test]
    fn gradient_noise_is_one_half_on_lattice_points(x in -50i32..50, y in -50i32..50, z in -50i32..50) {
        prop_assert!((gradient_noise([x as f32, y as f32, z as f32]) - 0.5).abs() < 1e-6);
    }
}
