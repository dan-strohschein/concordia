//! Canvas-item shaders (M21 21.59; Unreal's User Interface material domain): `shader_type
//! canvas_item` becomes a Ui-domain Slang material through the same translator, its `fragment()`
//! writing `COLOR` (the base colour and alpha), reading `UV`, `TEXTURE` (the `ui_texture`
//! parameter), `COLOR` on entry (the tint), `SCREEN_UV` and `TIME`; array uniforms are one
//! parameter per element. A screen read makes it a post-process material (M21 21.61).

use concordia_assets::MaterialDomain;
use concordia_import_godot::shader::CANVAS_TEXTURE;
use concordia_import_godot::shader::translate::NoteKind;

use crate::support::{notes_of, slang};

/// A feedback step in the reference port's manner: the previous field advected, an array of
/// sources stamped in a loop with `break` and `continue`.
const ADVECT: &str = "shader_type canvas_item;
render_mode unshaded, blend_disabled;
uniform sampler2D previous : filter_linear, repeat_disable;
const int MAX_SOURCES = 4;
uniform vec4 sources[MAX_SOURCES];
uniform int source_count = 0;
uniform float decay : hint_range(0.0, 1.0) = 0.5;
void fragment() {
    vec2 uv = UV;
    vec4 prev = texture(previous, uv + vec2(sin(TIME) * 0.0));
    float stamp = 0.0;
    for (int i = 0; i < MAX_SOURCES; i++) {
        if (i >= source_count) {
            break;
        }
        vec4 src = sources[i];
        if (src.x < 0.0) {
            continue;
        }
        if (distance(uv, src.xy) < src.z) {
            stamp = 1.0;
            break;
        }
    }
    COLOR = vec4(mix(prev.r * decay, 1.0, stamp), SCREEN_UV.y * 0.0, 0.0, 1.0);
}
";

/// A texture greyed by a mask, in the reference port's manner: straight-line code the CPU follows.
const MASKED: &str = "shader_type canvas_item;
uniform sampler2D mask : filter_linear, hint_default_black;
void fragment() {
    vec4 c = texture(TEXTURE, UV);
    float lit = texture(mask, UV).r;
    COLOR = vec4(mix(vec3(0.5), c.rgb, lit), c.a) * COLOR;
}
";

#[test]
fn a_canvas_item_shader_becomes_a_ui_material() {
    let (s, notes) = slang(ADVECT);
    assert_eq!(s.domain, MaterialDomain::Ui);
    assert_eq!(s.header.drives, ["base.base_color"]);
    assert!(s.header.per_frame, "it reads TIME");
    for want in ["gd_cx.i.uv0", "sg_screen_uv(gd_cx.i)", "gd_cx.i.time"] {
        assert!(s.code.contains(want), "{want}:\n{}", s.code);
    }
    for k in 0..4 {
        assert!(
            s.header.parameters.contains_key(&format!("sources_{k}")),
            "one parameter per element: {:?}",
            s.header.parameters.keys()
        );
    }
    assert!(s.header.parameters.contains_key("previous"));
    assert!(
        notes.iter().all(|n| n.kind != NoteKind::NeedsAgent),
        "{notes:#?}"
    );
    s.material().expect("it imports as a Ui material");
}

#[test]
fn texture_is_the_ui_texture_parameter_and_color_starts_as_the_tint() {
    let (s, notes) = slang(MASKED);
    assert_eq!(s.domain, MaterialDomain::Ui);
    assert!(
        s.header.parameters.contains_key(CANVAS_TEXTURE),
        "{:?}",
        s.header.parameters.keys()
    );
    assert!(s.code.contains("gd_f.COLOR = gd_cx.i.color;"), "{}", s.code);
    assert!(
        s.code.contains(&format!(
            "gd_f.COLOR *= cx.d.sample(p.{CANVAS_TEXTURE}, cx.i.uv0);"
        )),
        "COLOR on entry is the tint times the texture:\n{}",
        s.code
    );
    assert!(notes.is_empty(), "{notes:#?}");
    assert!(
        matches!(
            s.stand_in,
            concordia_material_graph::StandIn::Matches { .. }
        ),
        "straight-line code is followed on the CPU: {:?}",
        s.stand_in
    );
}

/// M21 21.61: a canvas item reading the screen is a full-screen overlay, lowered to a
/// post-process material reading the scene colour (Unreal's `PostProcessInput0`); 21.59 stood it
/// in, needing an agent.
#[test]
fn a_screen_read_in_a_canvas_item_becomes_a_post_process_material() {
    let code = "shader_type canvas_item;
uniform sampler2D screen_texture : hint_screen_texture, filter_linear_mipmap;
void fragment() {
    vec3 col = textureLod(screen_texture, SCREEN_UV, 0.0).rgb;
    COLOR = vec4(col * 0.5, 1.0);
}
";
    let (s, notes) = slang(code);
    assert_eq!(s.domain, MaterialDomain::PostProcess);
    assert!(
        notes.iter().all(|n| n.kind != NoteKind::NeedsAgent),
        "{notes:#?}"
    );
    // M21 21.86: drawn in its box after tone mapping, as Godot's canvas: kept, not approximated.
    let noted = notes_of(&notes, NoteKind::Info, "hint_screen_texture");
    assert!(noted[0].message.contains("after tone mapping"), "{noted:?}");
    assert!(s.code.contains("scene_color"), "{}", s.code);
    let m = s.material().expect("it imports as a post-process material");
    assert_eq!(m.domain, MaterialDomain::PostProcess);
    assert_eq!(
        m.blendable_location,
        concordia_assets::BlendableLocation::AfterTonemapping
    );
}

#[test]
fn canvas_render_modes_and_stages_are_noted() {
    let code = "shader_type canvas_item;
render_mode blend_add, light_only;
void vertex() { VERTEX += vec2(1.0); }
void fragment() {
    if (UV.x > 0.5) { discard; }
    COLOR = vec4(UV, 0.0, 1.0);
    NORMAL_MAP = vec3(0.5);
}
";
    let (s, notes) = slang(code);
    assert_eq!(
        notes_of(&notes, NoteKind::Approximated, "blend_add").len(),
        1
    );
    assert_eq!(notes_of(&notes, NoteKind::Dropped, "light_only").len(), 1);
    assert_eq!(notes_of(&notes, NoteKind::NeedsAgent, "vertex").len(), 1);
    assert_eq!(notes_of(&notes, NoteKind::Dropped, "NORMAL_MAP").len(), 1);
    assert!(
        s.code.contains("gd_f.discarded ? float4(0.0) : gd_f.COLOR"),
        "a discarded pixel is transparent:\n{}",
        s.code
    );
}
