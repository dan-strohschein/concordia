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
