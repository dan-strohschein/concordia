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
    assert!(light_function(&s).contains("gd_light(cx, p, li, gd_light_vy, gd_l);"));
    assert!(s.code.contains("gd_p.wrap"), "{}", s.code);
    assert!(drives(&s).contains(&LIGHT_DIFFUSE));
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
}

/// M21 21.85: a texture light() samples at a varying UV reads the level the pixel's footprint
/// picks: the pixel entry leaves the varying's derivatives, the sample takes them, unreported.
#[test]
fn a_light_sampling_at_a_varying_takes_the_pixels_derivatives() {
    let code = "shader_type spatial;\nuniform sampler2D wet;\nvarying vec2 surface_uv;\n\
        void vertex() {\n\tsurface_uv = UV;\n}\n\
        void fragment() {\n\tALBEDO = vec3(0.5);\n}\n\
        void light() {\n\tDIFFUSE_LIGHT += texture(wet, surface_uv).rgb * ATTENUATION;\n\
        \tSPECULAR_LIGHT += texture(wet, surface_uv.yx).r * LIGHT_COLOR;\n}\n";
    let (s, notes) = slang(code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
    assert!(
        notes_of(&notes, NoteKind::Approximated, "texture").is_empty(),
        "{notes:#?}"
    );
    for want in [
        "static GdVarying gd_light_dx;",
        "gd_light_dx.surface_uv = ddx(gd_vy.surface_uv);",
        "gd_light_dy.surface_uv = ddy(gd_vy.surface_uv);",
        "gd_light_dx.surface_uv, gd_light_dy.surface_uv)",
        "gd_light_dx.surface_uv.yx, gd_light_dy.surface_uv.yx)",
    ] {
        assert!(s.code.contains(want), "{want}:\n{}", s.code);
    }
}

/// M21 21.66: a texture read in light() (or in a function it calls) reads the full-size level,
/// as the light stage has no derivatives; the light function is kept.
#[test]
fn a_light_sampling_a_texture_reads_the_full_size_level() {
    let (s, notes) = slang(&lit(
        "uniform sampler2D ramp;",
        "\tfloat d = max(dot(NORMAL, LIGHT), 0.0);\n\
         \tDIFFUSE_LIGHT += texture(ramp, vec2(d, 0.5)).rgb * ATTENUATION * LIGHT_COLOR;",
    ));
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
    assert!(drives(&s).contains(&LIGHT_DIFFUSE), "{:?}", drives(&s));
    assert!(s.code.contains("gd_cx.d.sample_level("), "{}", s.code);
    let level = notes_of(&notes, NoteKind::Approximated, "texture");
    assert!(
        level.len() == 1 && level[0].message.contains("full-size level"),
        "{notes:#?}"
    );
    // Through a function: sampled as usual in fragment(), at the level while light() runs.
    let code = "shader_type spatial;\nuniform sampler2D ramp;\n\
        float tone(float d) {\n\treturn texture(ramp, vec2(d, 0.5)).r;\n}\n\
        void fragment() {\n\tALBEDO = vec3(tone(UV.x));\n}\n\
        void light() {\n\tDIFFUSE_LIGHT += tone(dot(NORMAL, LIGHT)) * ATTENUATION * LIGHT_COLOR;\n}\n";
    let (s, notes) = slang(code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
    assert!(
        s.code.contains("static bool gd_light_pass = false;"),
        "{}",
        s.code
    );
    assert!(
        s.code.contains("(gd_light_pass ? gd_cx.d.sample_level(")
            && s.code.contains(": gd_cx.d.sample("),
        "{}",
        s.code
    );
    let f = light_function(&s);
    let on = f
        .find("gd_light_pass = true;")
        .expect("set while light() runs");
    let call = f.find("gd_light(cx, p, li").unwrap();
    let off = f.find("gd_light_pass = false;").expect("cleared after");
    assert!(on < call && call < off, "{f}");
}

/// A derivative in light() still can't run per light.
#[test]
fn a_light_taking_a_derivative_stays_with_an_agent() {
    let (s, notes) = slang(&lit(
        "",
        "\tDIFFUSE_LIGHT += fwidth(dot(NORMAL, LIGHT)) * ATTENUATION * LIGHT_COLOR;",
    ));
    let light = notes_of(&notes, NoteKind::NeedsAgent, "light");
    assert_eq!(light.len(), 1, "{notes:#?}");
    assert_eq!(light[0].at.line, 7, "at light()");
    assert!(
        light[0].message.contains("derivative") && light[0].message.contains("standard lighting"),
        "{}",
        light[0].message
    );
    assert!(!drives(&s).contains(&LIGHT_DIFFUSE), "{:?}", drives(&s));
    assert!(!s.code.contains("material_light"), "{}", s.code);
}

/// M21 21.66: light() reads the varyings vertex() and fragment() left at the pixel; discard
/// still stays with an agent.
#[test]
fn light_reads_varyings_and_discard_stays_with_an_agent() {
    let code = "shader_type spatial;\nvarying float glow;\nvarying vec3 gain;\n\
        void vertex() {\n\tglow = UV.x;\n}\n\
        void fragment() {\n\tALBEDO = vec3(0.8);\n\tgain = ALBEDO * 0.5;\n}\n\
        void light() {\n\tDIFFUSE_LIGHT += gain * glow * ATTENUATION * LIGHT_COLOR;\n}\n";
    let (s, notes) = slang(code);
    assert!(
        notes_of(&notes, NoteKind::NeedsAgent, "light").is_empty(),
        "{notes:#?}"
    );
    assert!(drives(&s).contains(&LIGHT_DIFFUSE), "{:?}", drives(&s));
    assert!(
        s.code.contains("static GdVarying gd_light_vy;"),
        "{}",
        s.code
    );
    let pixel = &s.code[s.code.find("void material_pixel<").unwrap()..];
    let (vertex, fragment, kept) = (
        pixel
            .find("gd_vertex(cx, p, gd_v, gd_vy);")
            .expect("vertex() runs"),
        pixel
            .find("gd_fragment(cx, p, gd_v, gd_vy, gd_f);")
            .unwrap(),
        pixel.find("gd_light_vy = gd_vy;").expect("varyings kept"),
    );
    assert!(vertex < fragment && fragment < kept, "{pixel}");
    assert!(
        light_function(&s).contains("gd_light(cx, p, li, gd_light_vy, gd_l);"),
        "{}",
        s.code
    );
    assert!(
        s.code.contains("gd_vy.glow") && s.code.contains("gd_vy.gain"),
        "{}",
        s.code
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
