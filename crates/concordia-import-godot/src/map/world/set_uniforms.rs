//! The shader uniform names a project sets anywhere (M21 21.82): a material's, a scene's or an
//! animation track's `shader_parameter/<name>`, and every name a script holds in a string literal
//! (`set_shader_parameter(&"name", …)`, a `const` it passes later, a dictionary key). A uniform
//! outside the set keeps its default, so a branch it switches off can be compiled out.

use std::collections::BTreeSet;
use std::path::Path;

use crate::res_path::ResPath;

/// The key prefix of a material's uniform values.
const PREFIX: &str = "shader_parameter/";

/// The files a set uniform can be named in.
const SOURCES: [&str; 5] = [".gd", ".tscn", ".tres", ".scn", ".res"];

/// Every uniform name the project's scripts, scenes and resources may set.
pub(crate) fn project(root: &Path, files: &[ResPath]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for f in files {
        let rel = f.relative();
        if !SOURCES.iter().any(|ext| rel.ends_with(ext)) {
            continue;
        }
        let Ok(bytes) = std::fs::read(f.to_fs(root)) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        out.extend(parameter_keys(&text));
        if rel.ends_with(".gd") {
            out.extend(script_names(&text));
        }
    }
    out
}

/// The names after every `shader_parameter/` in `text`.
pub(crate) fn parameter_keys(text: &str) -> impl Iterator<Item = String> + '_ {
    text.match_indices(PREFIX)
        .filter_map(|(at, _)| ident_prefix(&text[at + PREFIX.len()..]))
}

/// The names a script's string literals hold (comments skipped): each literal that is a name,
/// or a `shader_parameter/` key.
pub(crate) fn script_names(src: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in src.lines() {
        let mut chars = line.char_indices();
        while let Some((start, c)) = chars.next() {
            match c {
                '#' => break,
                '"' | '\'' => {
                    let body = start + 1;
                    let end = chars
                        .by_ref()
                        .scan(false, |escaped, (i, ch)| {
                            let close = ch == c && !*escaped;
                            *escaped = ch == '\\' && !*escaped;
                            Some((i, close))
                        })
                        .find(|(_, close)| *close)
                        .map_or(line.len(), |(i, _)| i);
                    let lit = &line[body..end];
                    let name = lit.strip_prefix(PREFIX).unwrap_or(lit);
                    if ident_prefix(name).is_some_and(|n| n.len() == name.len()) {
                        out.insert(name.to_owned());
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The identifier `text` starts with, if any.
fn ident_prefix(text: &str) -> Option<String> {
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    let name = &text[..end];
    (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_literals_and_keys_are_names() {
        let src = "const FADE := &\"fade\" # don't \"skip\"\n\
                   func _ready():\n\
                   \tmat.set_shader_parameter(\"glow\", 1.0)\n\
                   \tmat.set(\"shader_parameter/rise\", 2)\n\
                   \tprint(\"two words\", 'it\\'s')\n";
        let names = script_names(src);
        let want: BTreeSet<String> = ["fade", "glow", "rise"].map(String::from).into();
        assert_eq!(names, want);
    }

    #[test]
    fn resource_keys_are_names() {
        let text = "shader_parameter/displacement = 0.1\n\
                    tracks/0/path = NodePath(\"Mesh:material_override:shader_parameter/tint\")\n";
        let names: Vec<String> = parameter_keys(text).collect();
        assert_eq!(names, ["displacement", "tint"]);
    }
}
