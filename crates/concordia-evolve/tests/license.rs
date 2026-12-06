//! Plugin licences against the engine's permissive policy (M6 6.1, ADR-0022).

use concordia_evolve::{ALLOWED_LICENSES, LicenseExpr, LicenseVerdict, PluginId, check_license};

fn expr(text: &str) -> LicenseExpr {
    text.parse().unwrap()
}

fn id() -> PluginId {
    PluginId::new("acme.hello").unwrap()
}

#[test]
fn non_permissive_plugin_license_is_rejected_unless_overridden() {
    for permissive in [
        "MIT",
        "MIT OR Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "(MIT OR Apache-2.0) AND Zlib",
        "MIT OR GPL-3.0-only",
        "BSD-3-Clause AND (ISC OR GPL-2.0-or-later)",
    ] {
        assert_eq!(
            check_license(&id(), &expr(permissive), None).unwrap(),
            LicenseVerdict::Permissive,
            "{permissive}"
        );
    }

    for copyleft in [
        "GPL-3.0-only",
        "MIT AND GPL-3.0-only",
        "LGPL-2.1-or-later WITH Classpath-exception-2.0",
        "(MIT OR Apache-2.0) AND AGPL-3.0-only",
    ] {
        let err = check_license(&id(), &expr(copyleft), None).unwrap_err();
        let message = err.to_string();
        for needle in ["acme.hello", copyleft, "license_override"] {
            assert!(message.contains(needle), "{needle}: {message}");
        }
        let verdict = check_license(&id(), &expr(copyleft), Some("internal tool only")).unwrap();
        assert_eq!(
            verdict,
            LicenseVerdict::Overridden {
                reason: "internal tool only".into()
            }
        );
        assert!(
            check_license(&id(), &expr(copyleft), Some("  ")).is_err(),
            "a blank reason is no reason"
        );
    }

    for broken in ["", "MIT OR", "(MIT", "MIT AND AND Zlib", "MIT WITH", "MIT)"] {
        let err = broken.parse::<LicenseExpr>().unwrap_err();
        assert!(err.to_string().contains("SPDX"), "{broken:?}: {err}");
    }
    assert_eq!(
        expr("(MIT  OR Apache-2.0)").to_string(),
        "(MIT  OR Apache-2.0)"
    );
}

#[test]
fn license_allow_list_matches_deny_toml() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../deny.toml");
    let text = std::fs::read_to_string(path).unwrap();
    let deny: toml::Table = toml::from_str(&text).unwrap();
    let allow: Vec<&str> = deny["licenses"]["allow"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(ALLOWED_LICENSES, allow.as_slice());
}

#[test]
fn keywords_in_identifier_position_are_syntax_errors() {
    use concordia_evolve::LicenseError;
    for keyword in ["AND", "OR", "WITH"] {
        for text in [
            keyword.to_owned(),
            format!("({keyword})"),
            format!("MIT OR {keyword}"),
            format!("MIT AND {keyword}"),
            format!("MIT WITH {keyword}"),
            format!("{keyword} OR MIT"),
        ] {
            let err = text.parse::<LicenseExpr>().unwrap_err();
            assert!(
                matches!(err, LicenseError::Parse { .. }),
                "{text:?}: {err:?}"
            );
        }
    }
}
