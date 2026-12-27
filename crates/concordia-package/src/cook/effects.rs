//! Constant effect descriptions in scripts (M19 19.5, D16): the `.vfx.ron` text a script passes
//! to `create_effect`. The cook lowers each to the artifact the effect importer writes, so its
//! assets ship and its kernels are compiled. Text put together at run time can't be found here.

use concordia_assets::EffectBuilder;
use concordia_sparx::ScriptEffectBuilder;

/// The keys an effect's body may start with.
const FIRST_KEYS: [&str; 3] = ["version", "params", "emitters"];

/// Every effect described in `text`: its artifact, or why the description doesn't read. Works on
/// raw text of any language: a description is found by its shape, in raw strings as written and
/// in quoted ones with their escapes resolved.
pub(super) fn described_effects(text: &str) -> Vec<Result<Vec<u8>, String>> {
    let mut out = Vec::new();
    if !text.contains("emitters") {
        return out;
    }
    let mut at = 0;
    while let Some(open) = text[at..].find('(').map(|i| at + i) {
        at = open + 1;
        if !starts_body(&text[at..]) {
            continue;
        }
        let Some(body) = balanced(&text[open..]) else {
            continue;
        };
        if body.contains("emitters") {
            out.push(lower(body));
            at = open + body.len();
        }
    }
    out
}

/// Whether `rest`, after a `(`, starts with one of an effect's keys and a colon.
fn starts_body(rest: &str) -> bool {
    let rest = skip_blank(rest);
    FIRST_KEYS.iter().any(|key| {
        rest.strip_prefix(key)
            .is_some_and(|r| r.trim_start().starts_with(':'))
    })
}

/// `text` without the white space, escaped line breaks and line comments it starts with.
fn skip_blank(mut text: &str) -> &str {
    loop {
        let trimmed = text.trim_start();
        let next = if trimmed.starts_with("//") {
            &trimmed[line_end(trimmed)..]
        } else {
            ["\\n", "\\t", "\\\n"]
                .iter()
                .find_map(|e| trimmed.strip_prefix(e))
                .unwrap_or(trimmed)
        };
        if next.len() == text.len() {
            return text;
        }
        text = next;
    }
}

/// Where `text`'s first line ends: at a line break or an escaped one.
fn line_end(text: &str) -> usize {
    [text.find('\n'), text.find("\\n")]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(text.len())
}

/// The parenthesized text `text` starts with, reading strings and line comments whole.
fn balanced(text: &str) -> Option<&str> {
    let mut depth = 0usize;
    let mut quoted = false;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        match c {
            '"' => quoted = !quoted,
            '/' if !quoted && text[at..].starts_with("//") => {
                at += line_end(&text[at..]);
                continue;
            }
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[..=at]);
                }
            }
            _ => {}
        }
        at += c.len_utf8();
    }
    None
}

/// `body` as an effect artifact: as written, or with a quoted string's escapes resolved.
fn lower(body: &str) -> Result<Vec<u8>, String> {
    let written = ScriptEffectBuilder.build(body);
    match written {
        Err(_) if body.contains('\\') => ScriptEffectBuilder.build(&unescape(body)),
        other => other,
    }
}

/// A quoted string's common escapes resolved; an escaped line break drops the next line's indent.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\n') => while chars.next_if(|c| c.is_whitespace()).is_some() {},
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUFF: &str = include_str!("../../../concordia-sparx/tests/fixtures/puff.vfx.ron");

    fn found(source: &str) -> Vec<Result<Vec<u8>, String>> {
        described_effects(source)
    }

    #[test]
    fn raw_quoted_and_triple_quoted_constants_are_lowered() {
        let expected = ScriptEffectBuilder.build(PUFF).unwrap();
        for source in [
            format!("const FX: &str = r#\"{PUFF}\"#;"),
            format!("const FX: &str = {PUFF:?};"),
            format!("const FX := \"\"\"{PUFF}\"\"\"\n"),
            format!("// it's a \"stray quote\nconst FX: &str = r#\"{PUFF}\"#;"),
        ] {
            assert_eq!(found(&source), [Ok(expected.clone())], "{source}");
        }
    }

    #[test]
    fn a_description_with_holes_is_reported_and_other_text_is_not() {
        let holes = PUFF.replace("256", "{capacity}");
        let source = format!("let fx = format!(r#\"{holes}\"#);");
        let found = found(&source);
        assert_eq!(found.len(), 1);
        assert!(found[0].is_err());
        assert!(described_effects("fn emitters(version: u32) { f(\"x\") }").is_empty());
    }
}
