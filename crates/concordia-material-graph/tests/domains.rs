//! Sky and fog domains (M21 21.17): `sky.*` and `fog.*` ops read the domain's inputs, a program
//! is checked against its domain at the node that reads what it lacks, and hand-written Slang is
//! checked the same way.

mod support;

use concordia_material_graph::{
    FogIn, IDENTITY4, ShaderDomain, ShaderProgram, SkyIn, domain_code_problem, equirect_dir,
    equirect_uv,
};
use support::{graph, link, node, targets};

fn program(nodes: &[(&str, concordia_graph::Node)], out: &str) -> ShaderProgram {
    let g = graph(nodes, &[("surface.emissive", link(out, "out"))]);
    ShaderProgram::compile(&g, &targets()).unwrap()
}

fn emissive(p: &ShaderProgram, input: &concordia_material_graph::ShaderIn) -> [f32; 3] {
    let v = &p.eval(input, &|_, _| [0.0; 4])[0].value;
    [v.c[0], v.c[1], v.c[2]]
}

#[test]
fn sky_ops_read_the_view_and_the_sun() {
    let sky = SkyIn {
        eye: [0.0, 0.6, -0.8],
        sun_direction: [0.0, 1.0, 0.0],
        sun_color: [2.0, 3.0, 4.0],
        camera: [1.0, 2.0, 3.0],
        time: 5.0,
    };
    let input = sky.shader_in();
    for (op, want) in [
        ("sky.eye_direction", [0.0, 0.6, -0.8]),
        ("sky.sun_direction", [0.0, 1.0, 0.0]),
        ("sky.sun_color", [2.0, 3.0, 4.0]),
    ] {
        let p = program(&[("x", node(op, &[]))], "x");
        p.check_domain(ShaderDomain::Sky).unwrap();
        assert_eq!(emissive(&p, &input), want, "{op}");
    }
    let uv = equirect_uv(sky.eye);
    let back = equirect_dir(uv);
    assert!(
        back.iter().zip(sky.eye).all(|(a, b)| (a - b).abs() < 1e-5),
        "{back:?}"
    );
    assert_eq!(
        equirect_uv([0.0, 0.0, -1.0]),
        [0.5, 0.5],
        "−Z is the middle"
    );
}

#[test]
fn fog_ops_read_the_volume_point() {
    let fog = FogIn {
        world: [1.0, 2.0, 3.0],
        object: [0.5, 0.0, -0.5],
        model: IDENTITY4,
        uvw: [0.75, 0.5, 0.25],
        size: [2.0, 4.0, 2.0],
        sdf: -0.3,
        camera: [0.0; 3],
        time: 0.0,
    };
    let input = fog.shader_in();
    for (op, want) in [
        ("fog.uvw", [0.75, 0.5, 0.25]),
        ("fog.size", [2.0, 4.0, 2.0]),
        ("input.position", [1.0, 2.0, 3.0]),
    ] {
        let p = program(&[("x", node(op, &[]))], "x");
        p.check_domain(ShaderDomain::Fog).unwrap();
        assert_eq!(emissive(&p, &input), want, "{op}");
    }
    let sdf = program(&[("x", node("fog.sdf", &[]))], "x");
    assert!((emissive(&sdf, &input)[0] + 0.3).abs() < 1e-6);
}

#[test]
fn programs_are_checked_against_their_domain_at_the_node() {
    let uv = graph(
        &[
            ("uv", node("input.uv0", &[])),
            ("s", node("vector.split", &[("v", link("uv", "out"))])),
        ],
        &[("surface.emissive", link("s", "x"))],
    );
    let uv = ShaderProgram::compile(&uv, &targets()).unwrap();
    let errors = uv.check_domain(ShaderDomain::Sky).unwrap_err();
    assert_eq!(errors[0].node.as_deref(), Some("uv"));
    assert!(errors[0].message.contains("input.uv0"), "{errors:?}");
    uv.check_domain(ShaderDomain::Surface).unwrap();
    let eye = program(&[("e", node("sky.eye_direction", &[]))], "e");
    for wrong in [ShaderDomain::Surface, ShaderDomain::Fog] {
        let errors = eye.check_domain(wrong).unwrap_err();
        assert!(
            errors[0].message.contains("sky.eye_direction"),
            "{errors:?}"
        );
    }
    // A pin left to a surface fallback (a texture's UV) must be connected in a sky.
    let tex = program(&[("t", node("noise.fbm", &[]))], "t");
    assert!(tex.check_domain(ShaderDomain::Sky).is_err());
}

#[test]
fn slang_code_is_checked_against_its_domain() {
    let ok = "o.base_emissive = cx.i.domain[0].xyz;";
    assert_eq!(domain_code_problem(ok, ShaderDomain::Sky), None);
    let code = "float3 a = 1;\nfloat3 b = ddx(cx.i.domain[0].xyz);";
    let (at, why) = domain_code_problem(code, ShaderDomain::Sky).expect("refused");
    assert_eq!(&code[at..at + 3], "ddx");
    assert!(why.contains("derivatives") && why.contains("sky"), "{why}");
    let (_, why) = domain_code_problem("cx.i.uv0", ShaderDomain::Fog).expect("refused");
    assert!(why.contains("fog"), "{why}");
    assert_eq!(
        domain_code_problem("ddx(cx.i.uv0)", ShaderDomain::Surface),
        None
    );
}
