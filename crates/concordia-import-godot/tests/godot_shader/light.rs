//! `light()` (M21 21.16): Godot's custom lighting becomes the material's light function
//! (`material_light`), run once per light; `DIFFUSE_LIGHT += ...` and `SPECULAR_LIGHT += ...`
//! drive `light.diffuse` and `light.specular`. What can't run per light stays NeedsAgent with the
//! reason, and the surface keeps the standard lighting.

use concordia_import_godot::shader::translate::{NoteKind, SlangShader};
use concordia_material_graph::{LIGHT_DIFFUSE, LIGHT_SPECULAR, StandIn};

use crate::support::{notes_of, slang};

/// A spatial shader with `extra` declarations, an albedo, and `body` as its `light()`.
fn lit(extra: &str, body: &str) -> String {
    format!(
        "shader_type spatial;\n{extra}\nvoid fragment() {{\n\tALBEDO = vec3(0.8, 0.5, 0.3);\n}}\n\nvoid light() {{\n{body}\n}}\n"
    )
}

fn drives(s: &SlangShader) -> Vec<&str> {
    s.header.drives.iter().map(String::as_str).collect()
}

/// The translated light function, with its drives' writes.
fn light_function(s: &SlangShader) -> &str {
    let start = s
        .code
        .find("void material_light<")
        .expect("a light function");
    &s.code[start..]
}

#[test]
fn cel_bands_become_the_light_function() {
    let (s, notes) = slang(&lit(
        "uniform float bands = 3.0;",
        "\tfloat d = max(dot(NORMAL, LIGHT), 0.0);\n\
         \tDIFFUSE_LIGHT += floor(d * bands) / bands * ATTENUATION * LIGHT_COLOR;",
    ));
    assert!(drives(&s).contains(&LIGHT_DIFFUSE), "{:?}", drives(&s));
    assert!(!drives(&s).contains(&LIGHT_SPECULAR), "no specular written");
    let f = light_function(&s);
    assert!(f.contains("o.light_diffuse = gd_l.DIFFUSE_LIGHT;"), "{f}");
    assert!(s.code.contains("gd_li.attenuation"), "{}", s.code);
    assert!(s.code.contains("gd_li.color"), "{}", s.code);
    assert!(
        s.code.contains("gd_l.DIFFUSE_LIGHT += "),
        "added to, per light: {}",
        s.code
    );
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
    // The CPU stand-in can't follow light(); it says so.
    match &s.stand_in {
        StandIn::Approximate { reason } => assert!(reason.contains("light()"), "{reason}"),
        other => panic!("{other:?}"),
    }
    assert!(s.graph.drives.contains_key(LIGHT_DIFFUSE));
}

#[test]
fn a_rim_drives_diffuse_and_specular() {
    let (s, notes) = slang(&lit(
        "",
        "\tfloat rim = pow(1.0 - clamp(dot(NORMAL, VIEW), 0.0, 1.0), 4.0);\n\
         \tDIFFUSE_LIGHT += clamp(dot(NORMAL, LIGHT), 0.0, 1.0) * ATTENUATION * LIGHT_COLOR / PI;\n\
         \tSPECULAR_LIGHT += rim * ATTENUATION * LIGHT_COLOR;",
    ));
    let d = drives(&s);
    assert!(
        d.contains(&LIGHT_DIFFUSE) && d.contains(&LIGHT_SPECULAR),
        "{d:?}"
    );
    let f = light_function(&s);
    assert!(f.contains("o.light_specular = gd_l.SPECULAR_LIGHT;"), "{f}");
    // NORMAL, VIEW and LIGHT are in Godot's view space, as in fragment().
    assert!(s.code.contains("gd_li.normal"), "{}", s.code);
    assert!(s.code.contains("gd_cx.i.view_matrix"), "{}", s.code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
}

#[test]
fn wrap_lighting_reads_its_uniform() {
    let (s, notes) = slang(&lit(
        "uniform float wrap : hint_range(0.0, 1.0) = 0.5;",
        "\tfloat w = max((dot(NORMAL, LIGHT) + wrap) / (1.0 + wrap), 0.0);\n\
         \tDIFFUSE_LIGHT += w * ATTENUATION * LIGHT_COLOR / PI;",
    ));
    assert!(s.header.parameters.contains_key("wrap"), "a parameter");
    assert!(light_function(&s).contains("gd_light(cx, p, li, gd_l);"));
    assert!(s.code.contains("gd_p.wrap"), "{}", s.code);
    assert!(drives(&s).contains(&LIGHT_DIFFUSE));
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
}

#[test]
fn a_light_sampling_a_texture_stays_with_an_agent() {
    let (s, notes) = slang(&lit(
        "uniform sampler2D ramp;",
        "\tfloat d = max(dot(NORMAL, LIGHT), 0.0);\n\
         \tDIFFUSE_LIGHT += texture(ramp, vec2(d, 0.5)).rgb * ATTENUATION * LIGHT_COLOR;",
    ));
    let light = notes_of(&notes, NoteKind::NeedsAgent, "light");
    assert_eq!(light.len(), 1, "{notes:#?}");
    assert_eq!(light[0].at.line, 7, "at light()");
    assert!(
        light[0].message.contains("samples a texture")
            && light[0].message.contains("standard lighting"),
        "{}",
        light[0].message
    );
    // The surface is still translated, lit by the engine.
    assert!(!drives(&s).contains(&LIGHT_DIFFUSE), "{:?}", drives(&s));
    assert!(!s.code.contains("material_light"), "{}", s.code);
}

#[test]
fn varyings_and_discard_stay_with_an_agent() {
    let varying = "varying float glow;\nvoid vertex() {\n\tglow = UV.x;\n}";
    let (_, notes) = slang(&lit(
        varying,
        "\tDIFFUSE_LIGHT += glow * ATTENUATION * LIGHT_COLOR;",
    ));
    let light = notes_of(&notes, NoteKind::NeedsAgent, "light");
    assert!(
        light.len() == 1 && light[0].message.contains("varying `glow`"),
        "{notes:#?}"
    );
    let (_, notes) = slang(&lit("", "\tif (ATTENUATION < 0.1) { discard; }"));
    let light = notes_of(&notes, NoteKind::NeedsAgent, "light");
    assert!(
        light.len() == 1 && light[0].message.contains("discard"),
        "{notes:#?}"
    );
}

#[test]
fn overwriting_or_reading_the_sum_is_approximated() {
    let (s, notes) = slang(&lit(
        "",
        "\tvec3 so_far = DIFFUSE_LIGHT;\n\
         \tDIFFUSE_LIGHT = max(so_far, ATTENUATION * LIGHT_COLOR);\n\
         \tSPECULAR_LIGHT += BACKLIGHT;",
    ));
    assert!(drives(&s).contains(&LIGHT_DIFFUSE));
    let approximated = |feature: &str| notes_of(&notes, NoteKind::Approximated, feature);
    let diffuse = approximated("DIFFUSE_LIGHT");
    assert!(
        diffuse
            .iter()
            .any(|n| n.message.contains("summed (as `+=`)")),
        "{notes:#?}"
    );
    assert!(
        diffuse
            .iter()
            .any(|n| n.message.contains("this light's part")),
        "{notes:#?}"
    );
    assert_eq!(approximated("BACKLIGHT").len(), 1, "{notes:#?}");
}

#[test]
fn a_light_writing_nothing_darkens_the_lights() {
    let (s, _) = slang(&lit("", "\tfloat unused = ATTENUATION;"));
    assert_eq!(
        drives(&s)
            .iter()
            .filter(|d| d.starts_with("light."))
            .collect::<Vec<_>>(),
        vec![&LIGHT_DIFFUSE]
    );
}

#[test]
fn a_shader_without_light_is_unchanged() {
    let (s, _) = slang(&crate::support::fragment("", "ALBEDO = vec3(0.5);"));
    assert!(!s.code.contains("GdLight") && !s.code.contains("material_light"));
    assert!(!drives(&s).iter().any(|d| d.starts_with("light.")));
}
