//! Slang materials (M21 21.14a, ADR-0441): the source checks (drive table, functions, the vertex
//! stage's rules, imports), binding to the CPU stand-in (parameters first in the slots and
//! textures, the stand-in's own after, the same drives), and the generated module.

mod support;

use std::collections::BTreeMap;

use concordia_graph::{Input, Literal};
use concordia_material_graph::slang::SlangBindError;
use concordia_material_graph::{
    ParamValue, ShaderGraph, ShaderIn, ShaderProgram, SlangHeader, SlangModule, SlangParam,
    WORLD_POSITION_OFFSET, emit_slang, emit_stand_in_slang,
};
use support::{f, graph, node, targets};

/// The test targets plus the World Position Offset.
fn vertex_targets() -> BTreeMap<String, u8> {
    let mut t = targets();
    t.insert(WORLD_POSITION_OFFSET.to_owned(), 3);
    t
}

/// The header block the test sources start with (comments only: the tests build headers
/// directly, so lines below it count from 4).
const HEADER: &str = "/* concordia:material\n(drives: [\"surface.base_color\"])\n*/\n";

/// A colour and wobble material: a tinted colour and a sine offset along the normal.
const WOBBLE: &str = r#"/* concordia:material
(drives: ["surface.base_color", "vertex.world_position_offset"])
*/
void material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)
{
    o.surface_base_color = p.tint * float4(cx.i.uv0, 1.0, 1.0);
}

float3 material_vertex<D : IShaderData>(ShaderCx<D> cx, MaterialParams p)
{
    return cx.i.normal * p.amplitude * sin(cx.i.time * 3.0);
}
"#;

fn param(default: ParamValue) -> SlangParam {
    SlangParam {
        default,
        label: None,
        docs: None,
        min: None,
        max: None,
    }
}

fn module(code: &str, drives: &[&str]) -> SlangModule {
    SlangModule {
        file: "materials/wobble.slang".to_owned(),
        code: code.to_owned(),
        header: SlangHeader {
            parameters: [
                ("tint", param(ParamValue::Color([1.0, 0.5, 0.25, 1.0]))),
                ("amplitude", param(ParamValue::Float(0.1))),
                (
                    "detail",
                    param(ParamValue::Texture("builtin:texture/white".to_owned())),
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
            drives: drives.iter().map(|d| (*d).to_owned()).collect(),
            ..SlangHeader::default()
        },
    }
}

fn wobble() -> SlangModule {
    module(WOBBLE, &["surface.base_color", WORLD_POSITION_OFFSET])
}

fn messages(m: &SlangModule) -> Vec<String> {
    m.check(&vertex_targets())
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// The stand-in: the colour constant and a zero offset, with a literal of its own.
fn stand_in() -> ShaderGraph {
    graph(
        &[(
            "tint",
            node(
                "param.color",
                &[("value", Input::Value(Literal::Vec4([0.0; 4])))],
            ),
        )],
        &[
            ("surface.base_color", support::link("tint", "out")),
            (
                WORLD_POSITION_OFFSET,
                Input::Value(Literal::Vec3([0.0, 0.0, 0.0])),
            ),
        ],
    )
}

fn bound(overrides: &[(&str, ParamValue)]) -> Result<ShaderProgram, SlangBindError> {
    let m = wobble();
    let overrides: BTreeMap<String, ParamValue> = overrides
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let values = m.values(&overrides);
    let program = ShaderProgram::compile(&stand_in().with_parameters(&values), &vertex_targets())
        .expect("stand-in");
    program.with_slang(&m, &overrides)
}

#[test]
fn a_well_formed_module_has_no_problems() {
    assert_eq!(messages(&wobble()), Vec::<String>::new());
}

#[test]
fn a_missing_pixel_function_is_refused_with_its_signature() {
    let m = module(HEADER, &["surface.base_color"]);
    let found = messages(&m);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].starts_with("materials/wobble.slang:1:1: the source does not define `void material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)`"),
        "{found:?}"
    );
    assert!(
        found[1].contains("never writes `o.surface_base_color`"),
        "{found:?}"
    );
}

#[test]
fn an_unknown_drive_is_refused_at_its_header_line() {
    let code = WOBBLE.replace("\"surface.base_color\"", "\"surface.colour\"");
    let m = module(&code, &["surface.colour", WORLD_POSITION_OFFSET]);
    let found = messages(&m);
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("materials/wobble.slang:2:")
                && p.contains("no drivable input `surface.colour`; it has:")),
        "{found:?}"
    );
}

#[test]
fn a_drive_named_twice_and_a_node_with_a_dash_are_refused() {
    let mut t = vertex_targets();
    t.insert("top-coat.roughness".to_owned(), 1);
    let m = module(
        WOBBLE,
        &[
            "surface.base_color",
            "surface.base_color",
            "top-coat.roughness",
        ],
    );
    let found: Vec<String> = m.check(&t).iter().map(ToString::to_string).collect();
    assert!(
        found.iter().any(|p| p.contains("declared twice")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|p| p.contains("can't be a Slang field (`top-coat_roughness`)")),
        "{found:?}"
    );
}

#[test]
fn a_texture_read_in_the_vertex_function_is_refused_at_its_line() {
    let code = WOBBLE.replace(
        "return cx.i.normal",
        "float h = cx.d.sample(p.detail, cx.i.uv0).r;\n    return h * cx.i.normal",
    );
    let found = messages(&module(
        &code,
        &["surface.base_color", WORLD_POSITION_OFFSET],
    ));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("materials/wobble.slang:11:")
            && found[0].contains("reads a texture, which needs the pixel stage's derivatives"),
        "{found:?}"
    );
}

#[test]
fn a_derivative_in_the_vertex_function_is_refused_but_not_in_a_comment() {
    let commented = WOBBLE.replace(
        "return cx.i.normal",
        "// ddx would be wrong here\n    return cx.i.normal",
    );
    assert!(
        messages(&module(
            &commented,
            &["surface.base_color", WORLD_POSITION_OFFSET]
        ))
        .is_empty()
    );
    let code = WOBBLE.replace("sin(cx.i.time * 3.0)", "fwidth(cx.i.world.x)");
    let found = messages(&module(
        &code,
        &["surface.base_color", WORLD_POSITION_OFFSET],
    ));
    assert!(
        found
            .iter()
            .any(|p| p.contains("takes screen-space derivatives")),
        "{found:?}"
    );
    let pixel = WOBBLE.replace("float4(cx.i.uv0", "float4(fwidth(cx.i.uv0)");
    assert!(
        messages(&module(
            &pixel,
            &["surface.base_color", WORLD_POSITION_OFFSET]
        ))
        .is_empty(),
        "derivatives are fine per pixel"
    );
}

#[test]
fn an_undeclared_vertex_function_and_foreign_imports_are_refused() {
    let code = format!("import noise;\n#include \"x.slang\"\n{WOBBLE}");
    let found = messages(&module(&code, &["surface.base_color"]));
    assert!(
        found
            .iter()
            .any(|p| p.contains("may import only `shader_lib`, not `noise`")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("materials/wobble.slang:2:1: a Slang material can't #include")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|p| p.contains(
            "`material_vertex` is defined but the header declares no vertex.world_position_offset"
        )),
        "{found:?}"
    );
    let ok = format!("import shader_lib;\n{WOBBLE}");
    assert!(messages(&module(&ok, &["surface.base_color", WORLD_POSITION_OFFSET])).is_empty());
}

#[test]
fn bad_parameters_are_refused() {
    let mut m = wobble();
    let p = &mut m.header.parameters;
    p.insert("1st".to_owned(), param(ParamValue::Float(0.0)));
    p.insert(
        "wide".to_owned(),
        SlangParam {
            min: Some(0.0),
            ..param(ParamValue::Color([1.0; 4]))
        },
    );
    p.insert(
        "flipped".to_owned(),
        SlangParam {
            min: Some(2.0),
            max: Some(1.0),
            ..param(ParamValue::Float(1.5))
        },
    );
    p.insert("nan".to_owned(), param(ParamValue::Float(f32::NAN)));
    m.header.max_world_position_offset = Some(-1.0);
    m.header.offset_scaling.per_radius = -1.0;
    let found = messages(&m);
    for want in [
        "parameter `1st` must be a Slang identifier",
        "parameter `wide`: only a Float has a min and a max",
        "parameter `flipped`: min 2 is above max 1",
        "parameter `nan`'s default must be finite",
        "max_world_position_offset: -1 is outside 0..=1000",
        "offset_scaling: per_radius -1 is outside 0..=100",
    ] {
        assert!(found.iter().any(|p| p.contains(want)), "{want}: {found:?}");
    }
}

#[test]
fn parameters_take_the_first_slots_and_textures_and_the_stand_in_keeps_its_values() {
    let program = bound(&[("tint", ParamValue::Color([0.2, 0.4, 0.6, 1.0]))]).unwrap();
    // amplitude, tint (name order; the texture has no slot), then the stand-in's literals.
    assert_eq!(program.slots()[0], [0.1, 0.0, 0.0, 0.0]);
    assert_eq!(program.slots()[1], [0.2, 0.4, 0.6, 1.0]);
    assert_eq!(program.textures()[0], "builtin:texture/white");
    let part = program.slang().expect("a Slang part");
    let names: Vec<(&str, usize)> = part
        .params
        .iter()
        .map(|p| (p.name.as_str(), p.index))
        .collect();
    assert_eq!(names, [("amplitude", 0), ("detail", 0), ("tint", 1)]);
    // The stand-in reads the override through its `param.color` node named `tint`.
    let driven = program.eval(&ShaderIn::default(), &|_, _| [1.0; 4]);
    assert_eq!(driven[0].target, "surface.base_color");
    assert_eq!(driven[0].value.c, [0.2, 0.4, 0.6, 1.0]);
    assert_eq!(
        program.eval_offset(&ShaderIn::default(), 1.0),
        Some([0.0; 3])
    );
}

#[test]
fn the_stand_in_must_drive_what_the_slang_declares() {
    let m = module(WOBBLE, &["surface.base_color", "surface.roughness"]);
    let program = ShaderProgram::compile(&stand_in(), &vertex_targets()).unwrap();
    let err = program.with_slang(&m, &BTreeMap::new()).unwrap_err();
    assert_eq!(
        err,
        SlangBindError::StandInDrives {
            missing: vec!["surface.roughness".to_owned()],
            extra: vec![WORLD_POSITION_OFFSET.to_owned()],
        }
    );
}

#[test]
fn overrides_must_name_a_parameter_of_its_kind() {
    let unknown = bound(&[("tnt", ParamValue::Float(1.0))]).unwrap_err();
    assert!(
        unknown.to_string().contains(
            "`tnt` is not a parameter of the Slang material; it has: amplitude, detail, tint"
        ),
        "{unknown}"
    );
    let kind = bound(&[("tint", ParamValue::Float(1.0))]).unwrap_err();
    assert_eq!(kind.to_string(), "`tint` is a Color parameter, not Float");
    let nan = bound(&[("amplitude", ParamValue::Float(f32::INFINITY))]).unwrap_err();
    assert_eq!(nan.to_string(), "`amplitude` must be finite");
}

#[test]
fn the_generated_module_wraps_the_source_under_its_own_lines() {
    let program = bound(&[]).unwrap();
    let code = emit_slang(&program);
    for want in [
        "import shader_lib;",
        "static const uint SHADER_DRIVES = 2;",
        "static const uint SHADER_TEXTURES = 1;",
        "    float amplitude;\n    uint detail;\n    float4 tint;",
        "    float4 surface_base_color;\n};",
        "    p.amplitude = cx.d.slot(0).x;\n    p.detail = 0u;\n    p.tint = cx.d.slot(1);",
        "#line 1 \"materials/wobble.slang\"\n/* concordia:material",
        "    material_pixel(cx, material_params(cx), o);",
        "    drives[0] = o.surface_base_color;",
        "    drives[1] = float4(0.0);",
        &format!(
            "static const uint SHADER_WPO_BOUND = {};",
            program.slots().len()
        ),
        "return sg_clamp_length(material_vertex(cx, material_params(cx)), cx.d.slot(SHADER_WPO_BOUND).x);",
    ] {
        assert!(code.contains(want), "missing {want:?} in\n{code}");
    }
    // The generated lines after the source are numbered as they are in the file.
    let at = code
        .find("#line ")
        .and_then(|_| code.rfind("#line "))
        .unwrap();
    let line = code[..at].matches('\n').count() + 2;
    assert!(
        code[at..].starts_with(&format!("#line {line} \"shader_graph.slang\"")),
        "{}",
        &code[at..at + 40]
    );
    // The path tracer's kernels run the stand-in.
    let stand_in = emit_stand_in_slang(&program);
    assert!(
        !stand_in.contains("material_pixel") && stand_in.contains("shader_run"),
        "{stand_in}"
    );
}

#[test]
fn values_are_data_but_the_source_is_code() {
    let a = bound(&[]).unwrap();
    let b = bound(&[
        ("tint", ParamValue::Color([0.0, 1.0, 0.0, 1.0])),
        ("amplitude", ParamValue::Float(0.4)),
    ])
    .unwrap();
    assert_eq!(emit_slang(&a), emit_slang(&b), "overrides change no code");
    assert_eq!(a.shape(), b.shape());
    assert_eq!(
        emit_slang(&a),
        emit_slang(&bound(&[]).unwrap()),
        "deterministic"
    );
    let edited = module(
        &WOBBLE.replace("3.0", "4.0"),
        &["surface.base_color", WORLD_POSITION_OFFSET],
    );
    let program = ShaderProgram::compile(&stand_in(), &vertex_targets())
        .unwrap()
        .with_slang(&edited, &BTreeMap::new())
        .unwrap();
    assert_ne!(program.shape(), a.shape(), "an edit is a new shape");
    assert_ne!(emit_slang(&program), emit_slang(&a));
}

#[test]
fn per_frame_follows_the_source_or_the_header() {
    let program = bound(&[]).unwrap();
    assert!(
        program.per_frame(0) && program.per_frame(1),
        "it reads cx.i.time"
    );
    let still = module(
        &WOBBLE.replace("cx.i.time * 3.0", "1.0"),
        &["surface.base_color", WORLD_POSITION_OFFSET],
    );
    assert!(!still.per_frame());
    let declared = SlangModule {
        header: SlangHeader {
            per_frame: true,
            ..still.header.clone()
        },
        ..still
    };
    assert!(declared.per_frame());
}

#[test]
fn a_stand_in_param_node_takes_the_material_value() {
    let g = graph(
        &[("k", node("param.float", &[("value", f(0.5))]))],
        &[("surface.roughness", support::link("k", "out"))],
    );
    let values = BTreeMap::from([
        ("k".to_owned(), ParamValue::Float(0.9)),
        ("other".to_owned(), ParamValue::Float(0.1)),
    ]);
    let set = g.with_parameters(&values);
    assert_eq!(
        set.nodes["k"].inputs["value"],
        Input::Value(Literal::Float(f64::from(0.9f32)))
    );
    assert_eq!(set.nodes.len(), 1);
}
