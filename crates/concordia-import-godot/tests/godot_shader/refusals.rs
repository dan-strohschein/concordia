//! Refusals and hints: what can't be translated keeps a stand-in, or is substituted, with a
//! precise note (its line, and the step that will cover it); never a broken shader.

use concordia_import_godot::shader::translate::{NoteKind, Outcome, step};

use crate::support::{fragment, notes_of, run, slang};

/// The refusal of `code`: its feature, line and message.
fn refused(code: &str) -> (String, u32, String) {
    match run(code).outcome {
        Outcome::Untranslated(u) => (u.feature, u.at.line, u.message),
        other => panic!("translated: {other:?}"),
    }
}

#[test]
fn other_shader_types_are_refused_with_their_reason() {
    let (f, line, why) = refused("// a\nshader_type canvas_item;\nvoid fragment() {}\n");
    assert_eq!((f.as_str(), line), ("shader_type canvas_item", 2));
    assert!(why.contains("2D"), "{why}");
    let (f, _, why) = refused("shader_type particles;\nvoid process() {}\n");
    assert_eq!(f, "shader_type particles");
    assert!(why.contains("Sparx"), "{why}");
    for kind in ["sky", "fog"] {
        let t = run(&format!("shader_type {kind};\nvoid {kind}() {{}}\n"));
        assert!(matches!(t.outcome, Outcome::Untranslated(_)));
        let planned = notes_of(
            &t.notes,
            NoteKind::NeedsAgent,
            &format!("shader_type {kind}"),
        );
        assert_eq!(planned[0].step, Some(step::SKY_FOG), "{:#?}", t.notes);
    }
    assert!(matches!(
        run("void fragment() {}").outcome,
        Outcome::Untranslated(_)
    ));
}

#[test]
fn scene_reads_are_substituted_and_name_21_15() {
    for (decl, read) in [
        (
            "uniform sampler2D s : hint_screen_texture;",
            "texture(s, SCREEN_UV).rgb",
        ),
        (
            "uniform sampler2D d : hint_depth_texture;",
            "vec3(texture(d, SCREEN_UV).r)",
        ),
        (
            "uniform sampler2D n : hint_normal_roughness_texture;",
            "texture(n, SCREEN_UV).rgb",
        ),
    ] {
        let (_, notes) = slang(&fragment(decl, &format!("ALBEDO = {read};")));
        assert!(
            notes
                .iter()
                .any(|n| n.kind == NoteKind::NeedsAgent && n.step == Some(step::SCENE_READS)),
            "{decl}: {notes:#?}"
        );
    }
}

#[test]
fn light_and_instance_uniforms_name_their_steps() {
    let (_, notes) = slang(
        "shader_type spatial;\nvoid fragment() { ALBEDO = vec3(1.0); }\n\nvoid light() {\n\
         DIFFUSE_LIGHT += vec3(1.0);\n}\n",
    );
    let light = notes_of(&notes, NoteKind::NeedsAgent, "light");
    assert_eq!(
        (light[0].at.line, light[0].step),
        (4, Some(step::CUSTOM_LIGHTING))
    );
    let (s, notes) = slang(&fragment(
        "instance uniform float glow = 1.0;",
        "EMISSION = vec3(glow);",
    ));
    assert!(s.header.parameters.contains_key("glow"));
    let inst = notes_of(&notes, NoteKind::NeedsAgent, "instance_uniform");
    assert_eq!(inst[0].step, Some(step::INSTANCE_PARAMS), "{notes:#?}");
}

#[test]
fn unknown_constructs_name_their_line() {
    let (f, line, why) = refused(&fragment("", "\nALBEDO = vec3(no_such_function(1.0));"));
    assert_eq!(line, 5, "{f}: {why}");
    assert!(why.contains("no_such_function"), "{why}");
    let (f, line, _) = refused(&fragment("", "ALBEDO = vec3(1.0)\nROUGHNESS = 0.5;"));
    assert_eq!((f.as_str(), line), ("syntax", 5));
    let (_, line, why) = refused(&fragment("", "ALBEDO = UNKNOWN_BUILTIN;"));
    assert_eq!(line, 4, "{why}");
    assert!(why.contains("UNKNOWN_BUILTIN"), "{why}");
}

#[test]
fn discard_outside_fragment_is_refused() {
    let (f, line, _) =
        refused("shader_type spatial;\nvoid vertex() {\ndiscard;\n}\nvoid fragment() {}\n");
    assert_eq!((f.as_str(), line), ("discard", 3));
}

#[test]
fn every_note_has_a_line_and_a_message() {
    for (name, code) in crate::support::fixtures() {
        for n in run(&code).notes {
            assert!(n.at.line > 0, "{name}: {n:?}");
            assert!(!n.message.is_empty(), "{name}: {n:?}");
        }
    }
}
