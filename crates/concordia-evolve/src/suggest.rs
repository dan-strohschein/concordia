//! Turns `toml` deserialisation errors into located problems, with "did you mean" for unknown keys.

use concordia_core::suggest::did_you_mean;

/// A TOML document problem: an unknown key or variant, or any other error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Problem {
    /// An unknown key (or enum value), with the nearest valid one.
    Unknown {
        /// The unknown name.
        field: String,
        /// 1-based line, when known.
        line: Option<usize>,
        /// The nearest valid name.
        suggestion: Option<String>,
        /// Every valid name.
        expected: Vec<String>,
    },
    /// Anything else (a missing field, a bad value, bad syntax).
    Other {
        /// 1-based line, when known.
        line: Option<usize>,
        /// The offending source line, trimmed (it names the key).
        context: Option<String>,
        /// What is wrong.
        message: String,
    },
}

/// Classifies `err`, raised while reading `text`.
pub(crate) fn classify(err: &toml::de::Error, text: &str) -> Problem {
    let line = err.span().map(|span| line_of(text, span.start));
    let message = err.message().trim().to_owned();
    match unknown_name(&message) {
        Some((field, expected)) => Problem::Unknown {
            suggestion: did_you_mean(&field, expected.iter().map(String::as_str))
                .first()
                .map(|s| (*s).to_owned()),
            field,
            line,
            expected,
        },
        None => Problem::Other {
            context: line
                .and_then(|l| text.lines().nth(l - 1))
                .map(|s| s.trim().to_owned()),
            line,
            message,
        },
    }
}

/// `serde`'s "unknown field `x`, expected one of `a`, `b`" (or "unknown variant").
fn unknown_name(message: &str) -> Option<(String, Vec<String>)> {
    let rest = message
        .strip_prefix("unknown field `")
        .or_else(|| message.strip_prefix("unknown variant `"))?;
    let (field, rest) = rest.split_once('`')?;
    let expected = rest
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    Some((field.to_owned(), expected))
}

fn line_of(text: &str, offset: usize) -> usize {
    let end = offset.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

/// ` (did you mean `x`?)`, or nothing.
pub(crate) fn hint(suggestion: &Option<String>) -> String {
    suggestion
        .as_ref()
        .map(|s| format!(" (did you mean `{s}`?)"))
        .unwrap_or_default()
}

/// ` line N`, or nothing.
pub(crate) fn at_line(line: &Option<usize>) -> String {
    line.map(|l| format!(" line {l}")).unwrap_or_default()
}

/// ` (`key = value`)`, or nothing.
pub(crate) fn in_context(context: &Option<String>) -> String {
    context
        .as_ref()
        .filter(|c| !c.is_empty())
        .map(|c| format!(" (`{c}`)"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_unknown_field_messages_are_recognised() {
        let (field, expected) =
            unknown_name("unknown field `nmae`, expected one of `name`, `id`").unwrap();
        assert_eq!(field, "nmae");
        assert_eq!(expected, ["name", "id"]);
        let (field, expected) =
            unknown_name("unknown variant `tools`, expected `tool` or `editor`").unwrap();
        assert_eq!(field, "tools");
        assert_eq!(expected, ["tool", "editor"]);
        assert_eq!(
            unknown_name("unknown field `x`, there are no fields")
                .unwrap()
                .1
                .len(),
            0
        );
        assert!(unknown_name("missing field `id`").is_none());
    }

    #[test]
    fn toml_reports_unknown_fields_in_serdes_words() {
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct Doc {
            name: String,
        }
        let text = "name = \"a\"\nnmae = \"b\"\n";
        let err = toml::from_str::<Doc>(text).unwrap_err();
        match classify(&err, text) {
            Problem::Unknown {
                field,
                line,
                suggestion,
                ..
            } => {
                assert_eq!(field, "nmae");
                assert_eq!(line, Some(2));
                assert_eq!(suggestion.as_deref(), Some("name"));
            }
            other => panic!("{other:?}"),
        }
    }
}
