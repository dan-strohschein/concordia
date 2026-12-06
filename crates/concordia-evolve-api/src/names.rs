//! Name rules shared by every extension point.

use crate::RegisterError;

fn invalid(what: &'static str, name: &str, reason: &str) -> RegisterError {
    RegisterError::Invalid {
        what,
        name: name.to_owned(),
        reason: reason.to_owned(),
    }
}

/// `name` is `<plugin-id>.<Item>`, the item one `[A-Za-z_][A-Za-z0-9_]*` segment (decision D6).
pub(crate) fn namespaced(what: &'static str, name: &str, id: &str) -> Result<(), RegisterError> {
    let expected = format!("{id}.");
    let Some(item) = name.strip_prefix(&expected) else {
        return Err(RegisterError::Namespace {
            what,
            name: name.to_owned(),
            expected,
        });
    };
    if !is_identifier(item) {
        return Err(invalid(
            what,
            name,
            "the part after the plugin id must be one segment of letters, digits and '_'",
        ));
    }
    Ok(())
}

/// A method verb: `[a-z][a-z0-9_]*`.
pub(crate) fn verb(verb: &str) -> Result<(), RegisterError> {
    let mut chars = verb.chars();
    let starts = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    if !starts || !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(invalid(
            "method",
            verb,
            "a verb is a lowercase letter, then lowercase letters, digits or '_'",
        ));
    }
    Ok(())
}

/// An ordering reference: a namespaced processor name (`<namespace>.<name>`).
pub(crate) fn ordering(system: &str, other: &str) -> Result<(), RegisterError> {
    let ok = other.contains('.')
        && other.split('.').all(|s| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
        });
    if !ok {
        return Err(invalid(
            "system",
            system,
            &format!("after/before {other:?} must name a namespaced system, e.g. acme.demo.move"),
        ));
    }
    Ok(())
}

/// A lowercase slug: `[a-z0-9][a-z0-9._-]*` (importer, gen provider and Studio file names).
pub(crate) fn slug(what: &'static str, name: &str) -> Result<(), RegisterError> {
    let mut chars = name.chars();
    let starts = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c);
    if !starts || !chars.all(rest) {
        return Err(invalid(
            what,
            name,
            "the name must be lowercase letters, digits, '.', '_' or '-', starting with a letter or digit",
        ));
    }
    Ok(())
}

/// File extensions: at least one, each lowercase `[a-z0-9]+` without the dot.
pub(crate) fn extensions(
    what: &'static str,
    name: &str,
    exts: &[String],
) -> Result<(), RegisterError> {
    if exts.is_empty() {
        return Err(invalid(what, name, "extensions is empty"));
    }
    let bad = exts.iter().find(|e| {
        e.is_empty()
            || !e
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    });
    match bad {
        Some(e) => Err(invalid(
            what,
            name,
            &format!("extension {e:?} must be lowercase letters and digits, without the dot"),
        )),
        None => Ok(()),
    }
}

/// A JSON Schema MCP accepts for tool input or output: an object with `"type": "object"`.
pub(crate) fn object_schema(
    what: &'static str,
    name: &str,
    field: &str,
    schema: &serde_json::Value,
) -> Result<(), RegisterError> {
    if schema.get("type").and_then(serde_json::Value::as_str) != Some("object") {
        return Err(invalid(
            what,
            name,
            &format!("{field} must be a JSON Schema with \"type\": \"object\""),
        ));
    }
    Ok(())
}

/// Non-blank text.
pub(crate) fn non_empty(
    what: &'static str,
    name: &str,
    field: &str,
    text: &str,
) -> Result<(), RegisterError> {
    if text.trim().is_empty() {
        return Err(invalid(what, name, &format!("{field} is empty")));
    }
    Ok(())
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn namespaced_items_are_one_identifier_after_the_id() {
        for ok in ["acme.demo.Spin", "acme.demo._x", "acme.demo.a1_B"] {
            assert!(namespaced("component", ok, "acme.demo").is_ok(), "{ok}");
        }
        for bad in [
            "acme.demo.",
            "acme.demo.1x",
            "acme.demo.a.b",
            "acme.demo.a-b",
            "acme.demo.a b",
        ] {
            let err = namespaced("component", bad, "acme.demo").unwrap_err();
            assert!(
                matches!(err, RegisterError::Invalid { .. }),
                "{bad}: {err:?}"
            );
        }
        let err = namespaced("system", "acme.demox.Spin", "acme.demo").unwrap_err();
        assert!(matches!(err, RegisterError::Namespace { .. }), "{err:?}");
    }

    #[test]
    fn verbs_are_lowercase_identifiers() {
        for ok in ["a", "greet", "a1_b"] {
            assert!(verb(ok).is_ok(), "{ok}");
        }
        for bad in ["", "1a", "_a", "A", "aB", "a-b", "a.b", "a b"] {
            assert!(verb(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ordering_names_a_namespaced_system() {
        for ok in ["acme.demo.move", "core.physics-step", "a.b_c"] {
            assert!(ordering("acme.demo.s", ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "move",
            "acme..move",
            ".move",
            "acme.",
            "acme.mo ve",
            "acme.m/v",
        ] {
            let err = ordering("acme.demo.s", bad).unwrap_err();
            assert!(err.to_string().contains("namespaced"), "{bad:?}: {err}");
        }
    }

    #[test]
    fn slugs_are_lowercase_with_dots_dashes_and_underscores() {
        for ok in ["a", "0x", "acme.demo.obj", "spin-up", "a_b"] {
            assert!(slug("importer", ok).is_ok(), "{ok}");
        }
        for bad in ["", "-a", ".a", "_a", "Abc", "aB", "a b", "a/b"] {
            assert!(slug("importer", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn extensions_are_lowercase_alphanumerics_without_the_dot() {
        let exts = |list: &[&str]| list.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>();
        assert!(extensions("importer", "x", &exts(&["obj", "mp3", "7z"])).is_ok());
        let err = extensions("importer", "x", &[]).unwrap_err();
        assert!(err.to_string().contains("extensions is empty"), "{err}");
        for bad in ["", ".obj", "OBJ", "o-bj", "o_bj", "o bj"] {
            let err = extensions("importer", "x", &exts(&["png", bad])).unwrap_err();
            assert!(
                err.to_string().contains(&format!("{bad:?}")),
                "{bad:?}: {err}"
            );
        }
    }

    #[test]
    fn object_schemas_need_type_object() {
        assert!(object_schema("method", "m", "params_schema", &json!({"type": "object"})).is_ok());
        for bad in [
            json!({}),
            json!({"type": "array"}),
            json!({"type": ["object"]}),
            json!("object"),
            json!(null),
        ] {
            let err = object_schema("method", "m", "params_schema", &bad).unwrap_err();
            assert!(err.to_string().contains("params_schema"), "{bad}: {err}");
        }
    }

    #[test]
    fn blank_text_is_empty() {
        assert!(non_empty("method", "m", "description", "x").is_ok());
        for bad in ["", " ", "\t\n "] {
            let err = non_empty("method", "m", "description", bad).unwrap_err();
            assert!(err.to_string().contains("description is empty"), "{bad:?}");
        }
    }
}
