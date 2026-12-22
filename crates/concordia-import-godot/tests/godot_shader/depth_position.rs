//! Godot's written `DEPTH` and clip-space `POSITION`, the Unreal way (M21 21.71, ADR-0505): a
//! written depth drives a Pixel Depth Offset, a clip-space position places the vertex through a
//! World Position Offset; neither leaves a NeedsAgent entry.

use concordia_import_godot::shader::translate::{Note, NoteKind};
use concordia_material_graph::OffsetSpace;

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

/// M21 21.73, 21.100 (review item 5): a `vertex()` moving `VERTEX` toward a point a script sets
/// can't be bounded: no bound, so unclamped and culled by the mesh's own bounds, as in Godot.
#[test]
fn a_moved_vertex_has_room_to_reach_its_target() {
    const POUR: &str = "shader_type spatial;\n\
uniform vec3 sink;\n\
uniform float amount = 0.0;\n\
void vertex() {\n\
    VERTEX = mix(VERTEX, sink, amount);\n\
}\n";
    let (s, notes) = slang(POUR);
    assert_eq!(s.header.max_world_position_offset, Some(0.0));
    let moved = notes_of(&notes, NoteKind::Info, "VERTEX");
    assert!(moved[0].message.contains("unclamped"), "{notes:#?}");
}

/// M21 21.76: a sway whose size its uniforms' `hint_range`s limit gets that bound (through the
/// shader's own functions, `sin`, `clamp`, `smoothstep`, `mix` and `normalize`), not 10 m.
#[test]
fn a_bounded_sway_gets_a_tight_offset_bound() {
    const SWAY: &str = "shader_type spatial;\n\
uniform vec3 direction = vec3(1.0, 0.0, 0.0);\n\
uniform float strength : hint_range(0.0, 0.2) = 0.05;\n\
uniform float gain : hint_range(0.0, 2.0) = 1.0;\n\
uniform float height : hint_range(0.05, 4.0) = 1.0;\n\
float weight(vec3 v) {\n\
    float h = clamp(v.y / max(height, 0.001), 0.0, 1.0);\n\
    float w = max(smoothstep(0.4, 1.0, h), mix(0.45, 1.0, h));\n\
    return w * w;\n\
}\n\
vec3 sway(vec3 v, float time) {\n\
    float amplitude = strength * gain;\n\
    if (amplitude <= 0.0) {\n\
        return vec3(0.0);\n\
    }\n\
    float gust = 0.35 + 0.65 * (sin(time) * 0.5 + 0.5);\n\
    vec3 push = normalize(direction) * amplitude * weight(v) * gust;\n\
    push.y -= amplitude * 0.35 * gust;\n\
    return push;\n\
}\n\
void vertex() {\n\
    VERTEX += sway(VERTEX, TIME);\n\
}\n";
    let (s, notes) = slang(SWAY);
    // amplitude <= 0.4, weight <= 1, gust <= 1: 0.4 + 0.4 * 0.35 = 0.54.
    let bound = s.header.max_world_position_offset.expect("a bound");
    assert!((0.54..0.55).contains(&bound), "{bound}");
    // M21 21.84: in the mesh's own units, scaled per instance: exact, so Info.
    assert_eq!(s.header.offset_scaling.space, OffsetSpace::Object);
    assert!(notes_of(&notes, NoteKind::Approximated, "VERTEX").is_empty());
    let moved = notes_of(&notes, NoteKind::Info, "VERTEX");
    assert!(moved[0].message.contains("0.541 m"), "{notes:#?}");
    assert!(moved[0].message.contains("hint_range"), "{notes:#?}");
    assert!(moved[0].message.contains("node's scale"), "{notes:#?}");
}

/// M21 21.81: a material's own values bound its offset tighter than the shader's ranges: a set
/// uniform is its value, an unset one its range (or, without one, its default when nothing in the
/// project sets it, M21 21.84); the shader's bound stays the ceiling, so values no tighter give
/// none.
#[test]
fn a_materials_values_tighten_its_offset_bound() {
    use std::collections::BTreeMap;
    let values = |v: &[(&str, &[f64])]| -> BTreeMap<String, Vec<f64>> {
        v.iter()
            .map(|(k, x)| ((*k).to_owned(), x.to_vec()))
            .collect()
    };
    let (sway, _) = slang(&a_sway());
    // amplitude 0.1 × 1: 0.1 + 0.1 × 0.35 = 0.135.
    let b = sway
        .material_bound(&values(&[("strength", &[0.1]), ("gain", &[1.0])]))
        .expect("tighter");
    assert!((0.135..0.136).contains(&b), "{b}");
    assert_eq!(sway.material_bound(&values(&[])), None, "the ranges alone");
    let (push, _) = slang(
        "shader_type spatial;\nuniform float push = 0.1;\nvoid vertex() {\n    VERTEX.y += push;\n}\n",
    );
    assert_eq!(push.header.max_world_position_offset, Some(0.0));
    let set = push.material_bound(&values(&[("push", &[0.3])])).unwrap();
    assert!((0.3..0.301).contains(&set), "{set}");
    // M21 21.84: unset, its default holds only when no script may set it.
    assert_eq!(
        push.material_bound(&values(&[])),
        None,
        "not known: unbounded"
    );
    let fixed = push_with(Some(&[]));
    let unset = fixed.material_bound(&values(&[])).unwrap();
    assert!((0.1..0.101).contains(&unset), "the default: {unset}");
    let scripted = push_with(Some(&["push"]));
    assert_eq!(
        scripted.material_bound(&values(&[])),
        None,
        "a script sets it"
    );
    assert_eq!(push.material_bound(&values(&[("push", &[50.0])])), None);
}

/// `VERTEX.y += push` translated knowing which uniforms the project sets (`set`).
fn push_with(set: Option<&[&str]>) -> concordia_import_godot::shader::translate::SlangShader {
    use concordia_import_godot::shader::translate::{Nearest, Outcome, translate_with};
    let set: Option<std::collections::BTreeSet<String>> =
        set.map(|s| s.iter().map(|n| (*n).to_owned()).collect());
    let t = translate_with(
        "shader_type spatial;\nuniform float push = 0.1;\nvoid vertex() {\n    VERTEX.y += push;\n}\n",
        "res://push.gdshader",
        &|_| None,
        &Nearest::default(),
        set.as_ref(),
    );
    match t.outcome {
        Outcome::Slang(s) => *s,
        other => panic!("{other:?}"),
    }
}

/// M21 21.84 fidelity: Godot moves `VERTEX` in the mesh's own units, so a node scaled 3 moves it
/// 3 times as far in the world, and a mesh's normals are unit length. Before, `NORMAL * swell`
/// had no bound (10 m, clamped and culled in world units) and a scale `VERTEX *= 1 + k` none
/// either; now each has its exact bound, in the mesh's units, a part following the mesh's own
/// radius, which the renderer sizes per instance.
#[test]
fn offsets_in_the_meshs_own_units_follow_its_size_and_scale() {
    let cases: [(&str, f32, f32); 5] = [
        // A swell along the normal: at most 0.05.
        (
            "uniform float swell : hint_range(0.0, 0.05) = 0.004;\nvoid vertex() {\n    VERTEX += NORMAL * swell;\n}\n",
            0.05,
            0.0,
        ),
        // A flare with height: the radius times at most 1.
        (
            "uniform float flare : hint_range(0.0, 1.0) = 0.18;\nvarying float v_h;\nvoid vertex() {\n    v_h = clamp(VERTEX.y + 0.5, 0.0, 1.0);\n    VERTEX.xz *= 1.0 + v_h * v_h * flare;\n}\n",
            0.01,
            1.0,
        ),
        // A flare by a height a material sets (no range): the radius times at most 4.
        (
            "uniform float tall = 1.0;\nuniform float flare : hint_range(0.0, 1.0);\nvarying float v_h;\nvoid vertex() {\n    v_h = clamp((VERTEX.y + tall) / max(tall, 0.001), 0.0, 1.0);\n    VERTEX.xz *= 1.0 + v_h * v_h * flare;\n}\n",
            0.01,
            1.0,
        ),
        // A grow: the radius times at most 1.
        (
            "uniform float k : hint_range(0.0, 1.0);\nvoid vertex() {\n    VERTEX *= 1.0 + k;\n}\n",
            0.01,
            1.0,
        ),
        // A replaced position: its own length plus the radius.
        (
            "uniform float lift : hint_range(0.0, 2.0) = 1.0;\nvoid vertex() {\n    VERTEX = vec3(0.0, lift, 0.0);\n}\n",
            2.0,
            1.0,
        ),
    ];
    for (vertex, len, per_radius) in cases {
        let (s, notes) = slang(&format!("shader_type spatial;\n{vertex}"));
        let bound = s.header.max_world_position_offset.expect("a bound");
        assert!((len..len * 1.002).contains(&bound), "{vertex}: {bound}");
        let scaling = s.header.offset_scaling;
        assert_eq!(scaling.space, OffsetSpace::Object, "{vertex}");
        let per = scaling.per_radius;
        assert!(
            (per_radius..=per_radius * 1.002).contains(&per),
            "{vertex}: {per}"
        );
        assert!(
            notes_of(&notes, NoteKind::Approximated, "VERTEX").is_empty(),
            "{notes:#?}"
        );
        // A node scaled 3, a mesh of radius 2: the world reach.
        let reach = scaling.reach(bound, 3.0, 2.0);
        let want = 3.0 * (len + per_radius * 2.0);
        assert!(
            (want..want * 1.003 + 0.001).contains(&reach),
            "{vertex}: {reach}"
        );
    }
    // In world coordinates the offset is the world's: clamped, and the mesh's size isn't part.
    let (world, _) = slang(
        "shader_type spatial;\nrender_mode world_vertex_coords;\nuniform float swell : hint_range(0.0, 0.05);\nvoid vertex() {\n    VERTEX += NORMAL * swell;\n}\n",
    );
    assert_eq!(world.header.offset_scaling.space, OffsetSpace::World);
    assert!(world.header.offset_scaling.clamps());
}

/// The bounded sway of `a_bounded_sway_gets_a_tight_offset_bound`.
fn a_sway() -> String {
    "shader_type spatial;\n\
uniform vec3 direction = vec3(1.0, 0.0, 0.0);\n\
uniform float strength : hint_range(0.0, 0.2) = 0.05;\n\
uniform float gain : hint_range(0.0, 2.0) = 1.0;\n\
uniform float height : hint_range(0.05, 4.0) = 1.0;\n\
float weight(vec3 v) {\n\
    float h = clamp(v.y / max(height, 0.001), 0.0, 1.0);\n\
    float w = max(smoothstep(0.4, 1.0, h), mix(0.45, 1.0, h));\n\
    return w * w;\n\
}\n\
vec3 sway(vec3 v, float time) {\n\
    float amplitude = strength * gain;\n\
    if (amplitude <= 0.0) {\n\
        return vec3(0.0);\n\
    }\n\
    float gust = 0.35 + 0.65 * (sin(time) * 0.5 + 0.5);\n\
    vec3 push = normalize(direction) * amplitude * weight(v) * gust;\n\
    push.y -= amplitude * 0.35 * gust;\n\
    return push;\n\
}\n\
void vertex() {\n\
    VERTEX += sway(VERTEX, TIME);\n\
}\n"
    .to_owned()
}

/// M21 21.76: an offset from a uniform without a `hint_range`, a scale by one, or a
/// change in a loop can't be bounded: none, unclamped, Info (M21 21.100; was a 10 m fallback).
#[test]
fn an_unbounded_offset_keeps_the_fallback() {
    for vertex in [
        "uniform vec3 target;\nvoid vertex() {\n    VERTEX += NORMAL * target;\n}\n",
        "uniform float push = 0.1;\nvoid vertex() {\n    VERTEX.y += push;\n}\n",
        "void vertex() {\n    for (int i = 0; i < 4; i++) {\n        VERTEX.y += 0.1;\n    }\n}\n",
        "uniform vec3 sink;\nvoid vertex() {\n    VERTEX *= length(sink);\n}\n",
    ] {
        let (s, notes) = slang(&format!("shader_type spatial;\n{vertex}"));
        assert_eq!(s.header.max_world_position_offset, Some(0.0), "{vertex}");
        let moved = notes_of(&notes, NoteKind::Info, "VERTEX");
        assert!(moved[0].message.contains("unclamped"), "{notes:#?}");
    }
}

/// A wall's relief behind a uniform that is 0 by default (M21 21.82).
const RELIEF: &str = "shader_type spatial;\n\
uniform float relief : hint_range(0.0, 0.2) = 0.0;\n\
uniform float face : hint_range(0.0, 1.0) = 0.0;\n\
void vertex() {\n\
    if (face < 0.5 && relief > 0.0) {\n\
        VERTEX += NORMAL * (UV.x - 0.5) * relief * UV2.y;\n\
    }\n\
}\n";

fn relief(
    set: Option<&[&str]>,
) -> (
    concordia_import_godot::shader::translate::SlangShader,
    Vec<Note>,
) {
    use concordia_import_godot::shader::translate::{Nearest, Outcome, translate_with};
    let set: Option<std::collections::BTreeSet<String>> =
        set.map(|s| s.iter().map(|n| (*n).to_owned()).collect());
    let t = translate_with(
        RELIEF,
        "res://wall.gdshader",
        &|_| None,
        &Nearest::default(),
        set.as_ref(),
    );
    match t.outcome {
        Outcome::Slang(s) => (*s, t.notes),
        other => panic!("{other:?}"),
    }
}

/// M21 21.82: an offset in a branch a uniform's default switches off moves nothing when no
/// material, scene or script of the project sets that uniform (Unreal's static switch, compiled
/// out): the bound is the least, reported Info; set anywhere, or unknown, it keeps the fallback.
#[test]
fn an_offset_a_default_switches_off_moves_nothing() {
    use std::collections::BTreeMap;
    let (open, notes) = relief(None);
    assert_eq!(
        open.header.max_world_position_offset,
        Some(0.0),
        "not known: kept"
    );
    assert_eq!(notes_of(&notes, NoteKind::Info, "VERTEX").len(), 1);

    for set in [&[][..], &["face"][..], &["other", "face"][..]] {
        let (off, notes) = relief(Some(set));
        assert_eq!(off.header.max_world_position_offset, Some(0.01), "{set:?}");
        let info = notes_of(&notes, NoteKind::Info, "VERTEX");
        assert_eq!(info.len(), 1, "{notes:#?}");
        assert!(info[0].message.contains("0.01 m"), "{}", info[0].message);
        assert!(notes_of(&notes, NoteKind::Approximated, "VERTEX").is_empty());
    }

    let (set, notes) = relief(Some(&["relief"]));
    assert_eq!(
        set.header.max_world_position_offset,
        Some(0.0),
        "set somewhere: kept"
    );
    assert_eq!(notes_of(&notes, NoteKind::Info, "VERTEX").len(), 1);
    // A material's own 0 doesn't switch it off: a script may still raise it.
    let values = |v: f64| BTreeMap::from([("relief".to_owned(), vec![v])]);
    assert_eq!(set.material_bound(&values(0.0)), None);
    assert_eq!(
        set.material_bound(&values(0.1)),
        None,
        "unbounded: the header's"
    );
}
