//! The fixture corpus: every shader reads; each translates, or refuses, as expected; the reader
//! is layout-independent; translation is deterministic.

use concordia_import_godot::shader::translate::{NoteKind, Outcome};
use concordia_material_graph::StandIn;

use crate::support::{fixtures, run};

/// What each fixture becomes: `Some(matches)` (Slang; whether its stand-in matches) or `None`
/// (refused).
const EXPECTED: [(&str, Option<bool>); 14] = [
    ("brick", Some(false)),
    // canvas_item shaders translate to Ui materials since 21.59.
    ("canvas", Some(true)),
    ("dissolve", Some(false)),
    ("flat_color", Some(true)),
    ("glass", Some(true)),
    ("glow_add", Some(true)),
    ("gradient", Some(true)),
    ("heat_haze", Some(true)),
    ("instance_tint", Some(true)),
    ("palette_world", Some(false)),
    ("pulse", Some(true)),
    // light() is translated (M21 21.16); its CPU stand-in is Lambert, so approximate.
    ("toon", Some(false)),
    ("vertex_tint", Some(true)),
    ("wind_sway", Some(false)),
];

#[test]
fn every_fixture_translates_or_refuses_as_expected() {
    let all = fixtures();
    assert_eq!(all.len(), EXPECTED.len(), "every fixture is listed");
    for ((name, code), (expected, matches)) in all.iter().zip(EXPECTED) {
        assert_eq!(name, expected);
        let t = run(code);
        match (&t.outcome, matches) {
            (Outcome::Slang(s), Some(m)) => {
                assert_eq!(
                    matches!(s.stand_in, StandIn::Matches { .. }),
                    m,
                    "{name}: {:?}",
                    s.stand_in
                );
            }
            (Outcome::Untranslated(_), None) => {}
            (other, _) => panic!("{name}: {other:?}"),
        }
    }
}

#[test]
fn unsupported_features_are_named_with_their_planned_steps() {
    let planned = |name: &str| -> Vec<(NoteKind, &'static str)> {
        let code = &fixtures().into_iter().find(|(n, _)| n == name).unwrap().1;
        run(code)
            .notes
            .iter()
            .filter_map(|n| Some((n.kind, n.step?)))
            .collect()
    };
    // The toon fixture's light() is translated (M21 21.16): nothing is planned for it.
    assert!(planned("toon").is_empty(), "{:?}", planned("toon"));
    for clean in [
        "flat_color",
        "glow_add",
        "gradient",
        "pulse",
        "glass",
        "heat_haze",
        "brick",
        "vertex_tint",
        "palette_world",
    ] {
        let code = &fixtures().into_iter().find(|(n, _)| n == clean).unwrap().1;
        let t = run(code);
        assert!(t.is_complete(), "{clean}: {:#?}", t.notes);
    }
}

/// `code` with every token on its own line and comments removed (the reader only sees tokens).
fn relaid(code: &str) -> String {
    let mut out = String::new();
    for line in code.lines() {
        let line = line.split("//").next().unwrap_or("");
        if line.trim_start().starts_with('#') {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        for word in line.split_whitespace() {
            out.push_str("  ");
            out.push_str(word);
            out.push_str(" \n");
        }
    }
    out
}

#[test]
fn the_reader_is_layout_independent() {
    for (name, code) in fixtures() {
        let (a, b) = (run(&code), run(&relaid(&code)));
        match (&a.outcome, &b.outcome) {
            (Outcome::Slang(x), Outcome::Slang(y)) => {
                assert_eq!(x.code, y.code, "{name}");
                assert_eq!(x.graph, y.graph, "{name}");
            }
            (Outcome::Untranslated(x), Outcome::Untranslated(y)) => {
                assert_eq!(x.feature, y.feature, "{name}")
            }
            other => panic!("{name}: {other:?}"),
        }
        let kinds = |t: &concordia_import_godot::shader::translate::Translation| {
            let mut k: Vec<_> = t
                .notes
                .iter()
                .map(|n| (n.kind, n.feature.clone()))
                .collect();
            k.sort();
            k
        };
        assert_eq!(kinds(&a), kinds(&b), "{name}");
        assert_eq!(a.render_modes, b.render_modes, "{name}");
    }
}

#[test]
fn translation_is_deterministic() {
    for (name, code) in fixtures() {
        let first = run(&code);
        for _ in 0..3 {
            assert_eq!(run(&code), first, "{name}");
        }
    }
}

#[test]
fn includes_and_macros_are_expanded() {
    let code = "shader_type spatial;\n#include \"res://common.gdshaderinc\"\n#define SCALE 2.0\n\
                #define TWICE(x) ((x) * SCALE)\nvoid fragment() {\n#ifdef TINTED\nALBEDO = tint();\n\
                #else\nALBEDO = vec3(1.0);\n#endif\nROUGHNESS = TWICE(0.25);\n}\n";
    let (s, _) = crate::support::slang(code);
    assert!(
        s.code.contains("tint(gd_cx, gd_p, gd_vy)"),
        "the include's function is called:\n{}",
        s.code
    );
    assert!(s.code.contains("(0.25 * 2.0)"), "{}", s.code);
    let t = run("shader_type spatial;\n#include \"res://missing.gdshaderinc\"\n");
    let Outcome::Untranslated(u) = t.outcome else {
        panic!("{:?}", t.outcome)
    };
    assert_eq!((u.feature.as_str(), u.at.line), ("include", 2), "{u:?}");
    assert!(u.message.contains("missing.gdshaderinc"), "{u:?}");
}
