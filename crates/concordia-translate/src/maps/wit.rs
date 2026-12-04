//! The names a WIT world declares (interfaces' functions, records' fields, enums' and variants'
//! cases), for checking map targets. A small line reader, not a WIT parser: the world is ours.

use std::collections::BTreeSet;

use crate::error::TranslateError;

/// Dotted names in a WIT package: `host.log`, `tick-context.dt`, `command.despawn`,
/// `phase.physics`, `gameplay.run`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WitWorld {
    names: BTreeSet<String>,
}

impl WitWorld {
    /// Reads `text`; unbalanced braces are an error.
    pub fn parse(text: &str) -> Result<Self, TranslateError> {
        let mut names = BTreeSet::new();
        let mut stack: Vec<String> = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = raw.split("//").next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            if let Some(name) = opened(line) {
                names.insert(name.clone());
                stack.push(name);
                continue;
            }
            if line.starts_with('}') {
                stack.pop().ok_or_else(|| wit_error(n, "unmatched }"))?;
                continue;
            }
            if let (Some(scope), Some(member)) = (stack.last(), member(line)) {
                names.insert(format!("{scope}.{member}"));
            }
        }
        if let Some(open) = stack.last() {
            return Err(wit_error(
                text.lines().count(),
                &format!("{open} is never closed"),
            ));
        }
        Ok(Self { names })
    }

    /// Whether the world declares `name`.
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }
}

fn wit_error(line: usize, message: &str) -> TranslateError {
    TranslateError::Map {
        file: "world.wit".into(),
        message: format!("line {}: {message}", line + 1),
    }
}

/// The block a line opens (`record tick-context {` → `tick-context`).
fn opened(line: &str) -> Option<String> {
    let body = line.strip_suffix('{')?.trim();
    let mut words = body.split_whitespace();
    let keyword = words.next()?;
    let name = words.next()?;
    matches!(
        keyword,
        "interface" | "world" | "record" | "enum" | "variant" | "flags" | "resource"
    )
    .then(|| name.trim_start_matches('%').to_owned())
}

/// A member's name: `log: func(..)`, `dt: f32,`, `despawn(target),`, `physics,`,
/// `export run: func(..)`.
fn member(line: &str) -> Option<String> {
    let line = line
        .strip_prefix("export ")
        .or_else(|| line.strip_prefix("import "))
        .unwrap_or(line);
    if line.starts_with("use ") || line.starts_with("package ") {
        return None;
    }
    let end = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '%'))
        .unwrap_or(line.len());
    let name = line[..end].trim_start_matches('%');
    (!name.is_empty()).then(|| name.to_owned())
}
