//! Shader-graph drives on the CPU program (M18 18.27a, ADR-0386): after textures, a drive
//! replaces the factor it targets, wherever the node is used; driven nodes never merge.

use concordia_assets::read_material;
use concordia_material::{ClosureBudget, MaterialProgram, Op, fit_budget};
use concordia_material_graph::ShaderIn;

const TEXT: &str = r#"(
    nodes: {
        "paint": Slab((roughness: 0.5, metallic_roughness_texture: Some("asset:01a25300-4fc0-71f3-bcf6-808f22fe85f4"))),
        "rust": Slab((roughness: 0.9)),
        "dust": Slab((roughness: 0.7)),
        "mix": Horizontal(a: "paint", b: "rust", mix: 0.5),
        "dusty": Horizontal(a: "mix", b: "dust", mix: 0.1),
    },
    root: "dusty",
    shader: (
        nodes: {
            "u": (op: "input.uv0"),
            "x": (op: "vector.split", inputs: {"v": Link("u", "out")}),
            "glow": (op: "const.vec3", inputs: {"value": Value(Vec3((2.0, 0.5, 0.0)))}),
            "up": (op: "const.vec3", inputs: {"value": Value(Vec3((0.0, 0.0, 1.0)))}),
        },
        drives: {
            "paint.roughness": Link("x", "x"),
            "paint.emissive": Link("glow", "out"),
            "paint.normal": Link("up", "out"),
            "mix.mix": Link("x", "y"),
        },
    ),
)
"#;

fn at(uv: [f32; 2]) -> ShaderIn {
    ShaderIn {
        uv0: uv,
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        ..ShaderIn::default()
    }
}

#[test]
fn drives_replace_their_fields_after_textures() {
    let program = MaterialProgram::compile(&read_material(TEXT).unwrap()).unwrap();
    assert!(program.shader().is_some());
    let textured = program.textured(&|_| Some([1.0, 0.2, 1.0, 1.0]));
    assert_eq!(
        textured.slabs()[0].1.roughness,
        0.1,
        "the texture scaled it first"
    );
    let point = textured.driven(&at([0.25, 0.75]), &|_, _| [1.0; 4]);
    let paint = &point.program.slabs()[0].1;
    assert_eq!(paint.roughness, 0.25, "the drive replaced it");
    assert_eq!(paint.emissive, [2.0, 0.5, 0.0], "emission may exceed 1");
    assert_eq!(point.normals[0], Some([0.0, 0.0, 1.0]));
    assert_eq!(point.normals[1], None);
    let mixes: Vec<f32> = point
        .program
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::Horizontal { mix, .. } => Some(*mix),
            _ => None,
        })
        .collect();
    assert_eq!(mixes, [0.75, 0.1], "only the driven blend changes");
}

#[test]
fn drives_clamp_to_the_fields_range() {
    let program = MaterialProgram::compile(&read_material(TEXT).unwrap()).unwrap();
    let point = program.driven(&at([3.0, -2.0]), &|_, _| [1.0; 4]);
    assert_eq!(point.program.slabs()[0].1.roughness, 1.0);
    assert!(matches!(point.program.ops()[2], Op::Horizontal { mix, .. } if mix == 0.0));
}

#[test]
fn materials_without_a_shader_are_unchanged_by_driving() {
    let text = TEXT.split("    shader:").next().unwrap().to_owned() + ")\n";
    let program = MaterialProgram::compile(&read_material(&text).unwrap()).unwrap();
    let point = program.driven(&at([0.5, 0.5]), &|_, _| [1.0; 4]);
    assert_eq!(point.program, program);
    assert!(point.normals.iter().all(Option::is_none));
}

#[test]
fn the_budget_never_merges_driven_nodes() {
    let material = read_material(TEXT).unwrap();
    let (fitted, report) = fit_budget(&material, ClosureBudget::new(2).unwrap()).unwrap();
    assert!(report.merges.iter().all(|m| m.node != "mix"), "{report:?}");
    assert!(fitted.nodes.contains_key("paint") && fitted.nodes.contains_key("mix"));
    MaterialProgram::compile(&fitted).expect("drives still find their targets");
}
