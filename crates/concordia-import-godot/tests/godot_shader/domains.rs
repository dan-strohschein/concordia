//! Sky and fog shaders (M21 21.17): `shader_type sky` and `shader_type fog` become Sky- and
//! Fog-domain Slang materials whose built-ins map mechanically; what has no engine input is
//! `NeedsAgent` with what to do instead.

use concordia_assets::MaterialDomain;
use concordia_import_godot::shader::translate::{NoteKind, Outcome};
use concordia_material_graph::FOG_DENSITY;

use crate::support::{notes_of, run, slang};

const SKY: &str = "shader_type sky;
uniform vec3 zenith : source_color = vec3(0.1, 0.3, 0.8);
void sky() {
    float up = clamp(EYEDIR.y, 0.0, 1.0);
    vec3 base = mix(vec3(0.8, 0.7, 0.6), zenith, up);
    float sun = smoothstep(0.995, 0.999, dot(EYEDIR, LIGHT0_DIRECTION));
    COLOR = base + LIGHT0_COLOR * LIGHT0_ENERGY * sun + vec3(SKY_COORDS, 0.0) * 0.0 + POSITION * 0.0 + TIME * 0.0;
}
";

const FOG: &str = "shader_type fog;
uniform float thickness = 2.0;
void fog() {
    DENSITY = thickness * (1.0 - UVW.y) * clamp(-SDF, 0.0, 1.0) + length(SIZE) * 0.0;
    ALBEDO = vec3(0.9, 0.8, 0.7);
    EMISSION = vec3(0.1) * sin(TIME + WORLD_POSITION.x + OBJECT_POSITION.y);
}
";

#[test]
fn a_sky_shader_becomes_a_sky_material() {
    let (s, notes) = slang(SKY);
    assert_eq!(s.domain, MaterialDomain::Sky);
    assert_eq!(s.header.drives, ["base.emissive"]);
    assert!(s.header.per_frame, "it reads TIME");
    for want in [
        "gd_cx.i.domain[0].xyz",
        "gd_cx.i.domain[1].xyz",
        "sg_equirect_uv(",
        "gd_cx.i.camera",
        "gd_cx.i.time",
    ] {
        assert!(s.code.contains(want), "{want}:\n{}", s.code);
    }
    assert!(s.header.parameters.contains_key("zenith"));
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "LIGHT0_ENERGY").is_empty(),
        "{notes:#?}"
    );
    assert_eq!(
        notes_of(&notes, NoteKind::Approximated, "LIGHT0_ENERGY").len(),
        1
    );
    assert!(
        !s.graph.drives.is_empty(),
        "a stand-in graph drives the emission"
    );
}

#[test]
fn a_fog_shader_becomes_a_fog_material() {
    let (s, notes) = slang(FOG);
    assert_eq!(s.domain, MaterialDomain::Fog);
    let mut drives = s.header.drives.clone();
    drives.sort();
    assert!(drives.iter().any(|d| d == FOG_DENSITY), "{drives:?}");
    assert!(
        drives.iter().any(|d| d.ends_with(".base_color")),
        "{drives:?}"
    );
    assert!(
        drives.iter().any(|d| d.ends_with(".emissive")),
        "{drives:?}"
    );
    for want in [
        "gd_cx.i.domain[0].xyz",
        "gd_cx.i.domain[1].xyz",
        "gd_cx.i.domain[2].x",
        "gd_cx.i.world",
        "gd_cx.i.model[3].xyz",
    ] {
        assert!(s.code.contains(want), "{want}:\n{}", s.code);
    }
    // A negative DENSITY subtracts fog, as Godot's does (M21 21.86): not clamped, no note.
    assert!(!s.code.contains("max(gd_f.DENSITY"), "{}", s.code);
    assert!(notes_of(&notes, NoteKind::Approximated, "DENSITY").is_empty());
}

#[test]
fn unmapped_sky_built_ins_need_an_agent_with_a_hint() {
    let code = "shader_type sky;\nvoid sky() {\n    COLOR = LIGHT1_COLOR + vec3(SCREEN_UV, LIGHT0_SIZE);\n}\n";
    let t = run(code);
    assert!(matches!(t.outcome, Outcome::Slang(_)), "{:?}", t.outcome);
    for (feature, hint) in [
        ("LIGHT1_COLOR", "first directional light"),
        ("SCREEN_UV", "use EYEDIR"),
        ("LIGHT0_SIZE", "size uniform"),
    ] {
        let found = notes_of(&t.notes, NoteKind::NeedsAgent, feature);
        assert!(
            found.iter().any(|n| n.message.contains(hint)),
            "{feature}: {:#?}",
            t.notes
        );
    }
    assert!(!t.is_complete());
}

#[test]
fn surface_built_ins_are_refused_in_sky_and_fog_shaders() {
    for code in [
        "shader_type sky;\nvoid sky() {\n    COLOR = vec3(UV, 0.0);\n}\n",
        "shader_type fog;\nvoid fog() {\n    DENSITY = NORMAL.y;\n}\n",
    ] {
        let t = run(code);
        assert!(
            matches!(t.outcome, Outcome::Untranslated(_)),
            "{code}: {:?}",
            t.outcome
        );
    }
    let t = run("shader_type sky;\nvoid fragment() {}\n");
    match t.outcome {
        Outcome::Untranslated(u) => assert!(u.message.contains("without sky()"), "{u:?}"),
        other => panic!("{other:?}"),
    }
}
