//! Shader code a GDScript holds in a constant (M21 21.55, gap 67): `const NAME := """shader_type
//! spatial; …"""` that a script compiles at run time with `Shader.new()` and `code = NAME`. The
//! import lowers each to a material (Unreal has no run-time shader compile: a material asset is
//! authored beside the actor), as 21.45 does for preloaded `.gdshader` files.

use std::path::Path;

use crate::res_path::ResPath;

/// One string constant holding shader code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShaderConst {
    /// The constant's name.
    pub name: String,
    /// The shader code, escapes resolved.
    pub code: String,
}

/// Every script in `files` with the shader-code constants it declares (scripts with none left
/// out).
pub(crate) fn project_shader_constants(
    root: &Path,
    files: &[ResPath],
) -> Vec<(ResPath, Vec<ShaderConst>)> {
    files
        .iter()
        .filter(|f| f.relative().ends_with(".gd"))
        .filter_map(|f| {
            let src = std::fs::read_to_string(f.to_fs(root)).ok()?;
            let found = shader_constants(&src);
            (!found.is_empty()).then(|| (f.clone(), found))
        })
        .collect()
}

/// The top-level `const` declarations in `src` whose string value is shader code (it starts
/// with `shader_type`).
pub(crate) fn shader_constants(src: &str) -> Vec<ShaderConst> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in src.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let Some(rest) = line.strip_prefix("const ") else {
            continue;
        };
        let Some((name, value_at)) = declared(rest) else {
            continue;
        };
        let value = &src[start + "const ".len() + value_at..];
        let Some(code) = string_value(value) else {
            continue;
        };
        if code.trim_start().starts_with("shader_type") {
            out.push(ShaderConst {
                name: name.to_owned(),
                code,
            });
        }
    }
    out
}

/// The name `rest` (after `const `) declares and the offset of its value, after the `=`.
fn declared(rest: &str) -> Option<(&str, usize)> {
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    let name = &rest[..end];
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let eq = rest[end..].find('=')? + end;
    let between = rest[end..eq].trim();
    let typed = between.is_empty()
        || between == ":"
        || between
            .strip_prefix(':')
            .is_some_and(|t| t.trim() == "String");
    typed.then_some((name, eq + 1))
}

/// The string literal `value` starts with (after spaces): `"…"`, `'…'`, `"""…"""` or `'''…'''`.
fn string_value(value: &str) -> Option<String> {
    let value = value.trim_start_matches([' ', '\t']);
    for quote in ["\"\"\"", "'''", "\"", "'"] {
        if let Some(body) = value.strip_prefix(quote) {
            let end = closing(body, quote)?;
            return Some(unescape(&body[..end]));
        }
    }
    None
}

/// Where the unescaped `quote` that closes `body` starts (a one-quote string ends at its line).
fn closing(body: &str, quote: &str) -> Option<usize> {
    let mut escaped = false;
    for (i, c) in body.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '\n' if quote.len() == 1 => return None,
            _ if body[i..].starts_with(quote) => return Some(i),
            _ => {}
        }
    }
    None
}

/// GDScript's string escapes resolved (`\n`, `\t`, `\r`, `\\`, `\"`, `\'`; others kept).
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(q @ ('\\' | '"' | '\'')) => out.push(q),
            Some('\n') => {}
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_multi_line_and_one_line_shader_constants() {
        let src = "extends Node3D\n\
            const A_CODE := \"\"\"\nshader_type spatial;\nvoid fragment() { ALBEDO = vec3(1.0); }\n\"\"\"\n\
            const B: String = \"shader_type canvas_item;\\nvoid fragment() {}\"\n\
            const NOT_SHADER := \"\"\"hello\"\"\"\n\
            const N := 3\n\
            func f():\n\tconst LOCAL := \"shader_type spatial;\"\n";
        let found = shader_constants(src);
        let names: Vec<&str> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["A_CODE", "B"]);
        assert!(
            found[0]
                .code
                .starts_with("\nshader_type spatial;\nvoid fragment()")
        );
        assert_eq!(
            found[1].code,
            "shader_type canvas_item;\nvoid fragment() {}"
        );
    }

    #[test]
    fn an_unclosed_string_is_skipped() {
        assert!(shader_constants("const A := \"\"\"shader_type spatial;\n").is_empty());
        assert!(shader_constants("const A := \"shader_type spatial;\nmore\"\n").is_empty());
    }
}
