//! Written normals (M21 21.66): a `NORMAL` written in `fragment()` (view space) or in `vertex()`
//! (model space, beside a vertex offset) drives the surface's normal input in the vertex tangent
//! frame the engine reads it in (Unreal's Normal with Tangent Space Normal off, and the matching
//! Normal output beside World Position Offset); a `NORMAL_MAP` perturbs the written normal.

use concordia_import_godot::shader::translate::{NoteKind, SlangShader};

use crate::support::{fragment, notes_of, slang};

/// The pixel entry's body.
fn pixel(s: &SlangShader) -> &str {
    let start = s.code.find("void material_pixel<").expect("a pixel entry");
    &s.code[start..]
}

fn drives(s: &SlangShader) -> Vec<&str> {
    s.header.drives.iter().map(String::as_str).collect()
}

#[test]
fn a_fragment_normal_drives_the_surface_normal_in_its_tangent_frame() {
    let (s, notes) = slang(&fragment(
        "",
        "\tALBEDO = vec3(0.8);\n\tNORMAL = normalize(NORMAL + vec3(0.2, 0.0, 0.0));",
    ));
    assert!(drives(&s).contains(&"base.normal"), "{:?}", drives(&s));
    assert!(
        pixel(&s)
            .contains("o.base_normal = gd_frame_normal(cx.i, gd_f.NORMAL, float3(0.0, 0.0, 1.0));"),
        "{}",
        s.code
    );
    // The helper reads the context's vertex tangent frame, and its fallback.
    assert!(
        s.code.contains("float3 gd_frame_normal(ShaderIn i"),
        "{}",
        s.code
    );
    assert!(s.code.contains("i.tangent.xyz") && s.code.contains("i.tangent.w"));
    assert!(s.code.contains("float3 gd_tangent(float3 n)"), "{}", s.code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "NORMAL").is_empty(),
        "{notes:#?}"
    );
}

#[test]
fn a_normal_map_perturbs_a_written_normal() {
    let (s, _) = slang(&fragment(
        "uniform sampler2D bumps : hint_normal;",
        "\tNORMAL = -NORMAL;\n\tNORMAL_MAP = texture(bumps, UV).rgb;",
    ));
    assert!(
        pixel(&s).contains(
            "o.base_normal = gd_frame_normal(cx.i, gd_f.NORMAL, gd_normal_map(gd_f.NORMAL_MAP, gd_f.NORMAL_MAP_DEPTH));"
        ),
        "{}",
        s.code
    );
    // A map alone keeps its own drive.
    let (s, _) = slang(&fragment(
        "uniform sampler2D bumps : hint_normal;",
        "\tNORMAL_MAP = texture(bumps, UV).rgb;",
    ));
    assert!(
        pixel(&s)
            .contains("o.base_normal = gd_normal_map(gd_f.NORMAL_MAP, gd_f.NORMAL_MAP_DEPTH);"),
        "{}",
        s.code
    );
    assert!(!s.code.contains("gd_frame_normal("), "{}", s.code);
}

#[test]
fn a_vertex_normal_beside_an_offset_shades_the_surface() {
    let code = "shader_type spatial;\n\
        void vertex() {\n\tVERTEX.y += sin(VERTEX.x);\n\tNORMAL = normalize(vec3(-cos(VERTEX.x), 1.0, 0.0));\n}\n\
        void fragment() {\n\tALBEDO = vec3(0.8);\n}\n";
    let (s, notes) = slang(code);
    let d = drives(&s);
    assert!(
        d.contains(&"base.normal") && d.contains(&"vertex.world_position_offset"),
        "{d:?}"
    );
    let p = pixel(&s);
    let run = p
        .find("gd_vertex(cx, p, gd_v, gd_vy);")
        .expect("vertex() runs per pixel");
    let set = p
        .find("gd_f.NORMAL = normalize(mul(float4(mul(gd_v.NORMAL, cx.i.model_normal), 0.0), cx.i.view_matrix).xyz);")
        .expect("vertex()'s normal, in view space");
    let frag = p.find("gd_fragment(cx, p, gd_v, gd_vy, gd_f);").unwrap();
    assert!(run < set && set < frag, "{p}");
    assert!(p.contains("gd_frame_normal(cx.i, gd_f.NORMAL"), "{p}");
    // The offset is still bounded; nothing says normals are left behind.
    let vertex = notes_of(&notes, NoteKind::Approximated, "VERTEX");
    assert!(
        vertex.len() == 1 && !vertex[0].message.contains("normals"),
        "{notes:#?}"
    );
}

#[test]
fn a_world_space_vertex_normal_skips_the_model_matrix() {
    let code = "shader_type spatial;\nrender_mode world_vertex_coords;\n\
        void vertex() {\n\tNORMAL = vec3(0.0, 1.0, 0.0);\n}\n";
    let (s, _) = slang(code);
    // No fragment(): the written normal alone makes the pixel entry.
    let p = pixel(&s);
    assert!(
        p.contains("gd_f.NORMAL = normalize(mul(float4(gd_v.NORMAL, 0.0), cx.i.view_matrix).xyz);"),
        "{p}"
    );
    assert_eq!(drives(&s), vec!["base.normal"]);
}
