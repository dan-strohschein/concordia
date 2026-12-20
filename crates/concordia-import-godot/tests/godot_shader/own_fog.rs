//! Godot's written `FOG`, the Unreal way (M21 21.78, ADR-0509): a material with Apply Fogging off
//! that adds its own haze. The write drives `pixel.fog`, which replaces the scene's fog on the
//! surface; no Dropped entry is left.

use concordia_import_godot::shader::translate::NoteKind;

use crate::support::{notes_of, slang};

/// A far backdrop hazed toward the sky by its own fog, not the scene's.
const BACKDROP: &str = "shader_type spatial;\n\
render_mode unshaded;\n\
uniform vec3 haze_color : source_color = vec3(0.6, 0.7, 0.8);\n\
uniform float haze = 0.4;\n\
void fragment() {\n\
    ALBEDO = vec3(0.3, 0.4, 0.2);\n\
    FOG = vec4(haze_color, haze);\n\
}\n";

#[test]
fn a_written_fog_drives_the_materials_own_fog() {
    let (s, notes) = slang(BACKDROP);
    assert!(
        notes
            .iter()
            .all(|n| n.kind != NoteKind::Dropped && n.kind != NoteKind::NeedsAgent),
        "{notes:#?}"
    );
    assert!(
        s.header.drives.iter().any(|d| d == "pixel.fog"),
        "{:?}",
        s.header.drives
    );
    assert!(s.code.contains("o.pixel_fog = gd_f.FOG;"), "{}", s.code);
    // Unwritten, FOG covers nothing.
    assert!(s.code.contains("gd_f.FOG = float4(0.0);"), "{}", s.code);
    assert!(
        s.graph.drives.contains_key("pixel.fog"),
        "{:?}",
        s.graph.drives.keys()
    );
    let info = notes_of(&notes, NoteKind::Info, "FOG");
    assert_eq!(info.len(), 1, "{notes:#?}");
    assert!(info[0].message.contains("replaces the scene's"), "{info:?}");
}

/// M21 21.81: the CPU stand-in follows a written `FOG` (the CPU path tracer's own fog reads it):
/// it drives `pixel.fog` from the shader's value, not the empty constant.
#[test]
fn the_stand_in_follows_the_written_fog() {
    use concordia_graph::{Input, Literal};
    use concordia_material_graph::StandIn;
    let (s, _) = slang(BACKDROP);
    let drive = &s.graph.drives["pixel.fog"];
    assert!(
        !matches!(drive, Input::Value(Literal::Vec4(v)) if *v == [0.0; 4]),
        "{drive:?}"
    );
    assert!(
        !matches!(&s.stand_in, StandIn::Approximate { reason } if reason.contains("fog")),
        "{:?}",
        s.stand_in
    );
}
