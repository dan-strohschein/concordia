//! Pixel Depth Offset on the CPU program (M21 21.71, ADR-0505): the oracle of the renderer's
//! depth write. The drive is a 1-wide pixel drive, held at 0 or more; materials report it, and
//! the generated Slang carries it as a drive like any other pixel drive.

use concordia_assets::{Material, read_material};
use concordia_material::MaterialProgram;
use concordia_material_graph::{PIXEL_DEPTH_OFFSET, ShaderIn, emit_slang};

/// A slab whose depth offset is `scale` × the first UV's u (metres).
fn material(scale: f32) -> Material {
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab(()) }},
    root: "surface",
    shader: (
        nodes: {{
            "u": (op: "input.uv0"),
            "x": (op: "vector.split", inputs: {{"v": Link("u", "out")}}),
            "d": (op: "math.mul", inputs: {{"a": Link("x", "x"), "b": Value(Float({scale:?}))}}),
        }},
        drives: {{ "pixel.depth_offset": Link("d", "out") }},
    ),
)"#
    ))
    .unwrap()
}

fn at(u: f32) -> ShaderIn {
    ShaderIn {
        uv0: [u, 0.0],
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        ..ShaderIn::default()
    }
}

const NO_TEXTURE: &dyn Fn(usize, [f32; 2]) -> [f32; 4] = &|_, _| [1.0; 4];

#[test]
fn the_depth_offset_follows_the_graph_and_never_pulls_nearer() {
    let m = material(2.0);
    assert!(m.offsets_depth());
    assert_eq!(m.shader_targets().get(PIXEL_DEPTH_OFFSET), Some(&1));
    let p = MaterialProgram::compile(&m).unwrap();
    assert!(p.offsets_depth());
    let d = p.pixel_depth_offset(&at(0.25), NO_TEXTURE).unwrap();
    assert!((d - 0.5).abs() < 1e-6, "{d}");
    // A negative offset would pull the pixel nearer: held at 0, as Unreal's.
    let pulled = MaterialProgram::compile(&material(-2.0)).unwrap();
    assert_eq!(pulled.pixel_depth_offset(&at(0.25), NO_TEXTURE), Some(0.0));
    let plain = MaterialProgram::compile(&Material::default()).unwrap();
    assert!(!plain.offsets_depth() && !Material::default().offsets_depth());
    assert_eq!(plain.pixel_depth_offset(&at(0.25), NO_TEXTURE), None);
}

/// The drive is one wide: a colour can't drive it.
#[test]
fn a_wider_value_is_refused() {
    let wide = read_material(
        r#"(
    nodes: { "surface": Slab(()) },
    root: "surface",
    shader: (
        nodes: { "n": (op: "input.normal") },
        drives: { "pixel.depth_offset": Link("n", "out") },
    ),
)"#,
    );
    let compiled = wide.map(|m| MaterialProgram::compile(&m));
    assert!(
        !matches!(compiled, Ok(Ok(_))),
        "a 3-wide value drove the depth offset"
    );
}

/// The generated module runs the offset as a pixel drive, and the program names it.
#[test]
fn the_generated_slang_drives_the_offset_per_pixel() {
    let p = MaterialProgram::compile(&material(2.0)).unwrap();
    let shader = p.shader().unwrap();
    let d = shader.depth_drive().expect("the depth drive");
    assert_eq!(shader.drives()[d].target, PIXEL_DEPTH_OFFSET);
    assert_eq!(shader.drives()[d].width, 1);
    assert_eq!(shader.vertex_drive(), None);
    let code = emit_slang(shader);
    assert!(
        code.contains(&format!("// {PIXEL_DEPTH_OFFSET}\n    drives[{d}] =")),
        "{code}"
    );
}
