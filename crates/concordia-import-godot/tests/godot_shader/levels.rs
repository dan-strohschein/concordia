//! Explicit texture levels and replaced model-view matrices (M21 21.52): `textureLod` and
//! `textureGrad` sample at their own level (Unreal's Texture Sample MipValueMode MipLevel and
//! Derivative), so `vertex()` may read a texture at a level; a `vertex()` that replaces
//! `MODELVIEW_MATRIX` (a billboard) places the mesh through the World Position Offset.

use concordia_import_godot::shader::translate::{BILLBOARD_PER_RADIUS, NoteKind};
use concordia_material_graph::WORLD_POSITION_OFFSET;

use crate::support::{fragment, notes_of, slang};

const TEX: &str = "uniform sampler2D tex;";

#[test]
fn texture_lod_and_grad_sample_at_their_own_level() {
    let (s, notes) = slang(&fragment(
        TEX,
        "ALBEDO = textureLod(tex, UV, 2.0).rgb + textureGrad(tex, UV, vec2(0.01, 0.0), vec2(0.0, 0.02)).rgb \
         + textureProjLod(tex, vec3(UV, 2.0), 1.0).rgb;",
    ));
    assert!(s.code.contains("gd_cx.d.sample_level("), "{}", s.code);
    assert!(s.code.contains(", float(2.0))"), "{}", s.code);
    assert!(s.code.contains("gd_cx.d.sample_grad("), "{}", s.code);
    assert!(
        s.code.contains("float2(0.01, 0.0), float2(0.0, 0.02))"),
        "{}",
        s.code
    );
    assert!(
        s.code.contains(".xy / "),
        "textureProjLod divides: {}",
        s.code
    );
    for f in ["textureLod", "textureGrad", "textureProjLod"] {
        assert!(
            notes.iter().all(|n| n.feature != f),
            "{f} maps exactly: {notes:#?}"
        );
    }
}

#[test]
fn a_texture_read_at_a_level_moves_vertices() {
    let (s, notes) = slang(
        "shader_type spatial;\nuniform sampler2D height;\n\
         void vertex() {\nVERTEX.y += textureLod(height, UV, 0.0).r;\n}\n",
    );
    assert!(
        s.header.drives.iter().any(|d| d == WORLD_POSITION_OFFSET),
        "{:?}",
        s.header.drives
    );
    assert!(s.code.contains("sample_level("), "{}", s.code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "vertex_texture").is_empty(),
        "{notes:#?}"
    );
    let (_, notes) = slang(
        "shader_type spatial;\nuniform sampler2D height;\n\
         void vertex() {\nVERTEX.y += texture(height, UV).r;\n}\n\
         void fragment() {\nALBEDO = vec3(1.0);\n}\n",
    );
    assert!(
        !notes_of(&notes, NoteKind::NeedsAgent, "vertex_texture").is_empty(),
        "an implicit level still needs the pixel stage: {notes:#?}"
    );
}

#[test]
fn array_levels_read_the_packed_layer() {
    let (s, notes) = slang(&fragment(
        "uniform sampler2DArray tiles;",
        "ALBEDO = textureLod(tiles, vec3(UV, 1.0), 1.0).rgb + textureGrad(tiles, vec3(UV, 0.0), vec2(0.01), vec2(0.01)).rgb;",
    ));
    assert!(s.code.contains("sample_layer_level("), "{}", s.code);
    assert!(s.code.contains("sample_layer_grad("), "{}", s.code);
    assert!(
        notes
            .iter()
            .all(|n| n.feature != "textureLod" && n.feature != "textureGrad"),
        "{notes:#?}"
    );
}

const BILLBOARD: &str = "shader_type spatial;\nrender_mode unshaded;\n\
    void vertex() {\nMODELVIEW_MATRIX = VIEW_MATRIX * mat4(INV_VIEW_MATRIX[0], INV_VIEW_MATRIX[1], \
    INV_VIEW_MATRIX[2], MODEL_MATRIX[3]);\n}\n\
    void fragment() {\nALBEDO = vec3(1.0, 0.0, 0.0);\n}\n";

#[test]
fn a_replaced_modelview_matrix_places_the_mesh_through_the_offset() {
    let (s, notes) = slang(BILLBOARD);
    assert!(
        s.header.drives.iter().any(|d| d == WORLD_POSITION_OFFSET),
        "{:?}",
        s.header.drives
    );
    assert!(
        s.code
            .contains("gd_v.MODELVIEW_MATRIX), cx.i.inv_view_matrix).xyz"),
        "{}",
        s.code
    );
    // M21 21.84: the bound is the mesh's own size, per instance.
    assert_eq!(s.header.max_world_position_offset, Some(0.01));
    assert_eq!(
        s.header.offset_scaling,
        concordia_material_graph::OffsetScaling {
            space: concordia_material_graph::OffsetSpace::Billboard,
            per_radius: BILLBOARD_PER_RADIUS,
        }
    );
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "MODELVIEW_MATRIX").is_empty(),
        "{notes:#?}"
    );
    assert!(
        !notes_of(&notes, NoteKind::Info, "MODELVIEW_MATRIX").is_empty(),
        "unshaded, the unturned normals don't matter (M21 21.84): {notes:#?}"
    );
}

#[test]
fn a_replaced_modelview_matrix_with_world_coords_needs_an_agent() {
    let code = BILLBOARD.replace(
        "render_mode unshaded;",
        "render_mode unshaded, world_vertex_coords;",
    );
    let (s, notes) = slang(&code);
    assert!(
        !notes_of(&notes, NoteKind::NeedsAgent, "MODELVIEW_MATRIX").is_empty(),
        "{notes:#?}"
    );
    assert_eq!(s.header.max_world_position_offset, None);
}
