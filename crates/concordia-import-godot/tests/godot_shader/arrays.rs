//! Texture arrays (M21 21.40): a `sampler2DArray` uniform becomes a texture parameter with a
//! `<name>_layout` parameter beside it (layers, rows, gutter, mips), and `texture(arr, vec3(uv, layer))` reads
//! one layer of the packed array through `sample_layer`. A script binds an array it made with
//! `set_texture_array_parameter`, which sets both.

use concordia_import_godot::shader::translate::NoteKind;
use concordia_material_graph::ParamValue;

use crate::support::{notes_of, slang};

const TILES: &str = "shader_type spatial;
uniform sampler2DArray tiles : source_color;
uniform float layer = 1.0;
void fragment() {
    ALBEDO = texture(tiles, vec3(UV, layer)).rgb;
    ivec3 size = textureSize(tiles, 0);
    ROUGHNESS = float(size.z) * 0.0 + 0.5;
}
";

#[test]
fn an_array_uniform_reads_a_layer_of_the_packed_array() {
    let (s, notes) = slang(TILES);
    let params = &s.header.parameters;
    assert!(
        matches!(params["tiles"].default, ParamValue::Texture(_)),
        "{params:?}"
    );
    assert_eq!(
        params["tiles_layout"].default,
        ParamValue::Vec4([1.0, 1.0, 1.0, 1.0]),
        "one layer until a script binds an array"
    );
    assert!(s.code.contains("sample_layer("), "{}", s.code);
    assert!(s.code.contains("gd_p.tiles_layout"), "{}", s.code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "tiles").is_empty(),
        "sampling and its size translate: {notes:#?}"
    );
}

#[test]
fn other_array_reads_need_an_agent() {
    let shader = "shader_type spatial;
uniform sampler2DArray tiles;
void fragment() {
    ALBEDO = texelFetch(tiles, ivec3(0, 0, 1), 0).rgb;
}
";
    let (_, notes) = slang(shader);
    assert!(
        !notes
            .iter()
            .filter(|n| n.kind == NoteKind::NeedsAgent)
            .collect::<Vec<_>>()
            .is_empty(),
        "{notes:#?}"
    );
}

#[test]
fn a_vector_uniform_indexed_by_a_variable_keeps_its_index() {
    let shader = "shader_type spatial;
uniform vec4 contrast = vec4(1.0);
void fragment() {
    float sum = 0.0;
    for (int k = 0; k < 4; k++) {
        sum += contrast[k];
    }
    ALBEDO = vec3(sum) * contrast[2];
}
";
    let (s, notes) = slang(shader);
    assert!(
        s.code.contains("(gd_p.contrast)[k]"),
        "a vec4 uniform's element is read with its index: {}",
        s.code
    );
    assert!(s.code.contains("(gd_p.contrast)[2]"), "{}", s.code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "contrast").is_empty(),
        "{notes:#?}"
    );
}
