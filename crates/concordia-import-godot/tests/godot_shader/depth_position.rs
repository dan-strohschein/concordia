//! Godot's written `DEPTH` and clip-space `POSITION`, the Unreal way (M21 21.71, ADR-0505): a
//! written depth drives a Pixel Depth Offset, a clip-space position places the vertex through a
//! World Position Offset; neither leaves a NeedsAgent entry.

use concordia_import_godot::shader::translate::{Note, NoteKind};

use crate::support::{notes_of, slang};

/// A sphere ray-marched inside a box, writing the hit's depth (an impostor).
const IMPOSTOR: &str = "shader_type spatial;\n\
render_mode unshaded, cull_back, shadows_disabled;\n\
uniform float radius = 0.4;\n\
void fragment() {\n\
    vec3 eye = (INV_VIEW_MATRIX * vec4(0.0, 0.0, 0.0, 1.0)).xyz;\n\
    vec3 at = (INV_VIEW_MATRIX * vec4(VERTEX, 1.0)).xyz;\n\
    vec3 dir = normalize(at - eye);\n\
    vec3 centre = NODE_POSITION_WORLD;\n\
    float b = dot(eye - centre, dir);\n\
    float c = dot(eye - centre, eye - centre) - radius * radius;\n\
    float h = b * b - c;\n\
    if (h < 0.0) { discard; }\n\
    vec3 front = eye + dir * (-b - sqrt(h));\n\
    vec4 clip = PROJECTION_MATRIX * VIEW_MATRIX * MODEL_MATRIX * vec4((inverse(MODEL_MATRIX) * vec4(front, 1.0)).xyz, 1.0);\n\
    DEPTH = clip.z / clip.w;\n\
    ALBEDO = vec3(0.8, 0.3, 0.2);\n\
}\n";

/// An inverted-hull outline a constant number of pixels wide.
const OUTLINE: &str = "shader_type spatial;\n\
render_mode cull_front, unshaded;\n\
uniform float width = 2.0;\n\
void vertex() {\n\
    vec4 clip_position = PROJECTION_MATRIX * (MODELVIEW_MATRIX * vec4(VERTEX, 1.0));\n\
    vec3 clip_normal = mat3(PROJECTION_MATRIX) * (mat3(MODELVIEW_MATRIX) * NORMAL);\n\
    vec2 offset = normalize(clip_normal.xy) / VIEWPORT_SIZE * clip_position.w * width * 2.0;\n\
    clip_position.xy += offset;\n\
    POSITION = clip_position;\n\
}\n\
void fragment() {\n\
    ALBEDO = vec3(0.0);\n\
}\n";

/// A full-screen quad tinting the scene by a mask over the world's ground plane.
const FULL_SCREEN: &str = "shader_type spatial;\n\
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, blend_mix, fog_disabled;\n\
uniform sampler2D depth_texture : hint_depth_texture;\n\
uniform sampler2D mask;\n\
void vertex() {\n\
    POSITION = vec4(VERTEX.xy, 1.0, 1.0);\n\
}\n\
void fragment() {\n\
    float depth = texture(depth_texture, SCREEN_UV).x;\n\
    vec4 view = INV_PROJECTION_MATRIX * vec4(SCREEN_UV * 2.0 - 1.0, depth, 1.0);\n\
    vec3 world = (INV_VIEW_MATRIX * vec4(view.xyz / view.w, 1.0)).xyz;\n\
    float shroud = texture(mask, world.xz * 0.01).r;\n\
    ALBEDO = vec3(0.05);\n\
    ALPHA = 1.0 - shroud;\n\
}\n";

fn needs_agent(notes: &[Note]) -> Vec<&Note> {
    notes
        .iter()
        .filter(|n| n.kind == NoteKind::NeedsAgent)
        .collect()
}

#[test]
fn a_written_depth_drives_the_pixel_depth_offset() {
    let (s, notes) = slang(IMPOSTOR);
    assert!(needs_agent(&notes).is_empty(), "{notes:#?}");
    assert!(
        s.header.drives.iter().any(|d| d == "pixel.depth_offset"),
        "{:?}",
        s.header.drives
    );
    assert!(
        s.code
            .contains("o.pixel_depth_offset = gd_depth_offset(cx.i, gd_f.DEPTH);"),
        "{}",
        s.code
    );
    // Unwritten, DEPTH is the surface's own: no offset.
    assert!(
        s.code.contains("gd_f.DEPTH = gd_fragcoord(gd_cx.i).z;"),
        "{}",
        s.code
    );
    assert!(s.code.contains("float gd_depth_offset("), "{}", s.code);
    // The stand-in carries the drive, so the material's depth passes run it.
    assert!(
        s.graph.drives.contains_key("pixel.depth_offset"),
        "{:?}",
        s.graph.drives.keys()
    );
    let info = notes_of(&notes, NoteKind::Info, "DEPTH");
    assert_eq!(info.len(), 1, "{notes:#?}");
    assert!(
        info[0].message.contains("held at the surface's"),
        "{info:?}"
    );
}

#[test]
fn an_unwritten_depth_has_no_offset() {
    let (s, _) = slang("shader_type spatial;\nvoid fragment() {\nALBEDO = vec3(FRAGCOORD.z);\n}\n");
    assert!(
        !s.header.drives.iter().any(|d| d == "pixel.depth_offset"),
        "{:?}",
        s.header.drives
    );
}

#[test]
fn a_clip_space_outline_places_its_vertices_through_the_offset() {
    let (s, notes) = slang(OUTLINE);
    assert!(needs_agent(&notes).is_empty(), "{notes:#?}");
    assert!(
        s.header
            .drives
            .iter()
            .any(|d| d == "vertex.world_position_offset"),
        "{:?}",
        s.header.drives
    );
    assert_eq!(s.header.max_world_position_offset, Some(1000.0));
    assert!(
        s.code
            .contains("return gd_clip_world(cx.i, gd_v.POSITION) - cx.i.world;"),
        "{}",
        s.code
    );
    assert!(s.code.contains("float3 gd_clip_world("), "{}", s.code);
    let info = notes_of(&notes, NoteKind::Info, "POSITION");
    assert_eq!(info.len(), 1, "{notes:#?}");
    assert!(info[0].message.contains("w <= 0"), "{info:?}");
    assert!(!info[0].message.contains("full-screen"), "{info:?}");
}

#[test]
fn a_full_screen_quad_is_placed_at_the_near_plane() {
    let (s, notes) = slang(FULL_SCREEN);
    assert!(needs_agent(&notes).is_empty(), "{notes:#?}");
    assert!(
        s.header
            .drives
            .iter()
            .any(|d| d == "vertex.world_position_offset"),
        "{:?}",
        s.header.drives
    );
    assert_eq!(s.header.max_world_position_offset, Some(1000.0));
    // Unwritten paths keep the vertex's own clip position (no offset).
    assert!(
        s.code
            .contains("gd_v.POSITION = mul(mul(float4(gd_cx.i.world, 1.0)"),
        "{}",
        s.code
    );
    let info = notes_of(&notes, NoteKind::Info, "POSITION");
    assert_eq!(info.len(), 1, "{notes:#?}");
    assert!(info[0].message.contains("full-screen quad"), "{info:?}");
}

/// M21 21.73 (review item 5): a `vertex()` that moves `VERTEX` toward a point a script sets gets
/// a 10 m World Position Offset bound, not the material's 1 m default.
#[test]
fn a_moved_vertex_has_room_to_reach_its_target() {
    const POUR: &str = "shader_type spatial;\n\
uniform vec3 sink;\n\
uniform float amount = 0.0;\n\
void vertex() {\n\
    VERTEX = mix(VERTEX, sink, amount);\n\
}\n";
    let (s, notes) = slang(POUR);
    assert_eq!(s.header.max_world_position_offset, Some(10.0));
    let moved = notes_of(&notes, NoteKind::Approximated, "VERTEX");
    assert!(moved[0].message.contains("10 m"), "{notes:#?}");
}
