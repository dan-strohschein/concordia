//! World Position Offset on the CPU program (M21 21.13, ADR-0441): the oracle of the renderer's
//! vertex stage. The offset is clamped to the material's bound, its bound row follows the graph's
//! literal slots, and pixel drives ignore it.

use concordia_assets::read_material;
use concordia_material::MaterialProgram;
use concordia_material::rows::{material_rows, shader_section};
use concordia_material_graph::ShaderIn;

/// Offset (`amplitude`, 0, 0) × a one-second sine of the time, bounded by `bound`; the
/// roughness follows the first UV's u.
fn program(amplitude: f32, bound: f32) -> MaterialProgram {
    let text = format!(
        r#"(
    nodes: {{ "surface": Slab((roughness: 0.5)) }},
    root: "surface",
    max_world_position_offset: {bound:?},
    shader: (
        nodes: {{
            "wave": (op: "input.time_sine"),
            "off": (op: "math.mul", inputs: {{"a": Link("wave", "out"), "b": Value(Vec3(({amplitude:?}, 0.0, 0.0)))}}),
            "u": (op: "input.uv0"),
            "x": (op: "vector.split", inputs: {{"v": Link("u", "out")}}),
        }},
        drives: {{
            "vertex.world_position_offset": Link("off", "out"),
            "surface.roughness": Link("x", "x"),
        }},
    ),
)"#
    );
    MaterialProgram::compile(&read_material(&text).unwrap()).unwrap()
}

fn at(time: f32) -> ShaderIn {
    ShaderIn {
        time,
        uv0: [0.3, 0.0],
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        ..ShaderIn::default()
    }
}

#[test]
fn the_offset_follows_the_graph_and_its_bound() {
    let p = program(0.4, 1.0);
    assert_eq!(p.displacement(), Some(1.0));
    let o = p.world_position_offset(&at(0.25)).unwrap();
    assert!(
        (o[0] - 0.4).abs() < 1e-5 && o[1] == 0.0 && o[2] == 0.0,
        "{o:?}"
    );
    let o = p.world_position_offset(&at(0.0)).unwrap();
    assert!(o[0].abs() < 1e-6, "{o:?}");
    let clamped = program(0.4, 0.1).world_position_offset(&at(0.25)).unwrap();
    assert!((clamped[0] - 0.1).abs() < 1e-6, "{clamped:?}");
    let still = MaterialProgram::compile(&concordia_assets::Material::default()).unwrap();
    assert_eq!(still.displacement(), None);
    assert_eq!(still.world_position_offset(&at(0.25)), None);
}

/// M21 21.100: a bound of 0 is none (Unreal's Max World Position Offset Displacement 0): the
/// offset moves as the graph says, unclamped, and culling bounds don't grow by it. Before, a
/// 0 bound clamped a 5 m offset to nothing.
#[test]
fn a_zero_bound_is_none() {
    let p = program(5.0, 0.0);
    assert_eq!(p.displacement(), Some(0.0));
    assert_eq!(p.offset_clamp(), Some(f32::MAX));
    assert_eq!(p.offset_reach(3.0, 2.0), Some(0.0));
    let o = p.world_position_offset(&at(0.25)).unwrap();
    assert!((o[0] - 5.0).abs() < 1e-5, "unclamped: {o:?}");
}

/// Pixel drives apply as before; the offset changes no factor.
#[test]
fn pixel_drives_ignore_the_offset() {
    let p = program(0.4, 1.0);
    let driven = p.driven(&at(0.25), &|_, _| [1.0; 4]);
    assert!((driven.program.slabs()[0].1.roughness - 0.3).abs() < 1e-6);
}

/// The bound is the row after the literal slots (`SHADER_WPO_BOUND`), inside the section.
#[test]
fn the_bound_row_follows_the_slots() {
    let p = program(0.4, 0.75);
    let section = shader_section(&p).unwrap();
    let slots = p.shader().unwrap().slots().len();
    assert_eq!(section.end, section.slots + slots + 1);
    let rows = material_rows(&concordia_assets::Material::default(), &p, &|_| None).unwrap();
    assert_eq!(rows[section.slots + slots], [0.75f32.to_bits(), 0, 0, 0]);
}
