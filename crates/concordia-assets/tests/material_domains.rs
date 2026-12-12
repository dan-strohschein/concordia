//! Sky and fog material domains (M21 21.17): a material in the Sky domain drives its root slab's
//! emission from `sky.*` inputs; one in the Fog domain its albedo, emission and `fog.density`
//! from the point's position and `fog.*` inputs. Each is one slab, and a node or Slang input of
//! another domain (a surface's UVs, normals or derivatives) is refused with what to use instead.

use std::path::Path;

use concordia_assets::{
    AssetRef, Builtin, BuiltinAsset, FOG_TARGETS, MaterialDomain, SKY_TARGETS, SlangMaterial,
    read_material, read_slang_module,
};
use concordia_material_graph::{FOG_DENSITY, StandIn};

/// A one-slab material in `domain` whose graph is `nodes` and `drives` (RON).
fn graph(domain: &str, nodes: &str, drives: &str) -> Result<concordia_assets::Material, String> {
    read_material(&format!(
        r#"(
    nodes: {{ "medium": Slab(()) }},
    root: "medium",
    domain: {domain},
    shader: (nodes: {{ {nodes} }}, drives: {{ {drives} }}),
)"#
    ))
    .map_err(|e| e.to_string())
}

const EYE: &str = r#""eye": (op: "sky.eye_direction"),"#;

#[test]
fn a_sky_material_drives_its_emission_from_the_view_direction() {
    let m = graph("Sky", EYE, r#""medium.emissive": Link("eye", "out")"#).unwrap();
    assert_eq!(m.domain, MaterialDomain::Sky);
    let targets = m.shader_targets();
    assert!(targets.iter().any(|(t, _)| t == "medium.emissive"));
    assert!(
        !targets.iter().any(|(t, _)| t.ends_with(".roughness")),
        "a sky has no surface inputs: {targets:?}"
    );
    assert_eq!(SKY_TARGETS.len(), 2);
    assert!(m.shader_program().unwrap().is_some());
}

#[test]
fn a_fog_material_drives_density_albedo_and_emission() {
    let nodes = r#""uvw": (op: "fog.uvw"), "split": (op: "vector.split", inputs: {"v": Link("uvw", "out")}),"#;
    let drives = format!(
        r#""{FOG_DENSITY}": Link("split", "y"), "medium.base_color": Value(Vec4((0.5, 0.6, 0.7, 1.0))), "medium.emissive": Link("uvw", "out")"#
    );
    let m = graph("Fog", nodes, &drives).unwrap();
    assert!(
        m.shader_targets()
            .iter()
            .any(|(t, w)| t == FOG_DENSITY && *w == 1)
    );
    assert_eq!(FOG_TARGETS.len(), 3);
    let builtin: AssetRef = "builtin:material/fog".parse().unwrap();
    assert!(matches!(
        Builtin::of(&builtin),
        Some(BuiltinAsset::Material(f)) if f.domain == MaterialDomain::Fog
    ));
}

#[test]
fn a_surface_only_node_in_a_sky_material_is_an_error() {
    let uv = graph(
        "Sky",
        r#""uv": (op: "input.uv0"), "s": (op: "vector.split", inputs: {"v": Link("uv", "out")}),"#,
        r#""medium.emissive": Link("s", "x")"#,
    )
    .unwrap_err();
    assert!(uv.contains("input.uv0") && uv.contains("sky"), "{uv}");
    let normal = graph(
        "Fog",
        r#""n": (op: "input.normal"),"#,
        r#""medium.emissive": Link("n", "out")"#,
    )
    .unwrap_err();
    assert!(
        normal.contains("input.normal") && normal.contains("fog"),
        "{normal}"
    );
}

#[test]
fn domain_inputs_are_refused_outside_their_domain() {
    let in_surface = graph("Surface", EYE, r#""medium.emissive": Link("eye", "out")"#).unwrap_err();
    assert!(in_surface.contains("sky.eye_direction"), "{in_surface}");
    let fog_in_sky = graph(
        "Sky",
        r#""uvw": (op: "fog.uvw"),"#,
        r#""medium.emissive": Link("uvw", "out")"#,
    )
    .unwrap_err();
    assert!(fog_in_sky.contains("fog.uvw"), "{fog_in_sky}");
    let surface_drive = graph("Sky", EYE, r#""medium.roughness": Value(Float(0.5))"#).unwrap_err();
    assert!(
        surface_drive.contains("medium.roughness"),
        "{surface_drive}"
    );
}

#[test]
fn sky_and_fog_materials_are_one_slab() {
    let layered = read_material(
        r#"(
    nodes: { "a": Slab(()), "b": Slab(()), "mix": Horizontal(a: "a", b: "b", mix: 0.5) },
    root: "mix",
    domain: Sky,
)"#,
    )
    .unwrap_err()
    .to_string();
    assert!(layered.contains("single slab"), "{layered}");
}

/// A sky Slang material whose pixel code is `body`.
fn sky_slang(body: &str) -> Result<concordia_assets::Material, String> {
    let code = format!(
        "/* concordia:material\n(\n    drives: [\"medium.emissive\"],\n)\n*/\nvoid material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)\n{{\n{body}\n}}\n"
    );
    let module = read_slang_module(Path::new("sky.slang"), &code).map_err(|e| e.to_string())?;
    let mut m = graph("Sky", EYE, r#""medium.emissive": Link("eye", "out")"#)?;
    m.slang = Some(SlangMaterial {
        file: "sky.slang".into(),
        parameters: Default::default(),
        stand_in: StandIn::Matches { tolerance: 0.02 },
        module: Some(module),
    });
    m.validate().map_err(|e| e.to_string())?;
    Ok(m)
}

#[test]
fn a_sky_slang_material_reads_only_sky_inputs() {
    sky_slang("    o.medium_emissive = cx.i.domain[0].xyz * 0.5 + 0.5;").unwrap();
    let uv = sky_slang("    o.medium_emissive = float3(cx.i.uv0, 0.0);").unwrap_err();
    assert!(uv.contains("sky.slang:8:") && uv.contains("UVs"), "{uv}");
    let ddx = sky_slang("    o.medium_emissive = ddx(cx.i.domain[0].xyz);").unwrap_err();
    assert!(
        ddx.contains("sky.slang:8:") && ddx.contains("derivatives"),
        "{ddx}"
    );
}

#[test]
fn a_light_model_is_for_surfaces_only() {
    for domain in ["Sky", "Fog", "Decal"] {
        let lit = read_material(&format!(
            r#"(nodes: {{ "m": Slab((light: Some((diffuse: Toon(bands: 3, smoothness: 0.1))))) }}, root: "m", domain: {domain})"#
        ))
        .unwrap_err()
        .to_string();
        assert!(
            lit.contains("light model is for surfaces"),
            "{domain}: {lit}"
        );
    }
}
