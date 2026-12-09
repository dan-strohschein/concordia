//! The material vertex stage (M21 21.13, ADR-0441): a shader graph may drive
//! `vertex.world_position_offset`, bounded by `max_world_position_offset`; the bound is checked,
//! written only when it isn't the default, and pixel-only nodes are refused per vertex.

use concordia_assets::{Material, MaterialError, read_material, write_material};

/// A wave of `amplitude` metres along x over one second, bounded by `bound` (none: the default).
fn swaying(amplitude: f32, bound: Option<f32>) -> String {
    let bound = bound.map_or(String::new(), |b| {
        format!("max_world_position_offset: {b:?},")
    });
    format!(
        r#"(
    nodes: {{ "surface": Slab(()) }},
    root: "surface",
    {bound}
    shader: (
        nodes: {{
            "wave": (op: "input.time_sine"),
            "off": (op: "math.mul", inputs: {{"a": Link("wave", "out"), "b": Value(Vec3(({amplitude:?}, 0.0, 0.0)))}}),
        }},
        drives: {{ "vertex.world_position_offset": Link("off", "out") }},
    ),
)"#
    )
}

#[test]
fn the_offset_is_a_drivable_target() {
    let m = Material::default();
    assert_eq!(
        m.shader_targets().get("vertex.world_position_offset"),
        Some(&3)
    );
    assert_eq!(m.displacement(), None, "no graph, no offset");
    let m = read_material(&swaying(0.3, None)).expect("reads");
    assert_eq!(
        m.displacement(),
        Some(Material::DEFAULT_MAX_WORLD_POSITION_OFFSET)
    );
    let bounded = read_material(&swaying(0.3, Some(0.25))).expect("reads");
    assert_eq!(bounded.displacement(), Some(0.25));
}

#[test]
fn the_bound_is_range_checked() {
    for bad in [-0.5, 1.0e6] {
        let e = read_material(&swaying(0.3, Some(bad))).expect_err("refused");
        assert!(
            matches!(&e, MaterialError::OutOfRange { field, .. } if field == "max_world_position_offset")
                || e.to_string().contains("max_world_position_offset"),
            "{e}"
        );
    }
    let m = Material {
        max_world_position_offset: f32::NAN,
        ..Material::default()
    };
    assert!(m.validate().is_err(), "not finite");
}

/// The default bound is left out of the text, so materials written before it are unchanged; any
/// other bound round-trips.
#[test]
fn the_default_bound_is_not_written() {
    let text = write_material(&Material::default()).unwrap();
    assert!(!text.contains("max_world_position_offset"), "{text}");
    let bounded = read_material(&swaying(0.3, Some(2.5))).unwrap();
    let text = write_material(&bounded).unwrap();
    assert!(text.contains("max_world_position_offset: 2.5"), "{text}");
    assert_eq!(read_material(&text).unwrap(), bounded);
}

/// A texture read in the vertex stage is refused at its node, naming the stage.
#[test]
fn a_texture_read_per_vertex_is_refused_at_its_node() {
    let text = r#"(
    nodes: { "surface": Slab(()) },
    root: "surface",
    shader: (
        nodes: {
            "t": (op: "param.texture", inputs: {"texture": Value(Text("builtin:texture/white"))}),
            "s": (op: "texture.sample", inputs: {"texture": Link("t", "out")}),
        },
        drives: { "vertex.world_position_offset": Link("s", "rgb") },
    ),
)"#;
    let e = read_material(text).expect_err("refused");
    assert_eq!(e.node(), Some("s"), "{e}");
    assert!(e.to_string().contains("per vertex"), "{e}");
}
