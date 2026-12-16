//! Reading a Slang material's text without compiling it: its header block, its code without
//! comments (same offsets), positions, tokens and function bodies.

use std::ops::Range;

/// How a Slang material's header block starts (a block comment).
pub const HEADER_START: &str = "/* concordia:material";

/// How it ends.
pub const HEADER_END: &str = "*/";

/// The header block's RON text and the 1-based line it starts on (`None`: there is none).
pub fn header_block(code: &str) -> Option<(&str, u32)> {
    let start = code.find(HEADER_START)? + HEADER_START.len();
    let len = code[start..].find(HEADER_END)?;
    Some((&code[start..start + len], position(code, start).0))
}

/// The 1-based line and column of byte `offset` of `code`.
pub(crate) fn position(code: &str, offset: usize) -> (u32, u32) {
    let before = &code[..floor_char(code, offset)];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (to_u32(line), to_u32(col))
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// `offset` moved back to a char boundary of `text` (and into it).
fn floor_char(text: &str, offset: usize) -> usize {
    let mut at = offset.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// `code` with comments and string contents blanked to spaces (newlines kept), so searches
/// don't match them and offsets stay the same.
pub(crate) fn blank_comments(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut chars = code.chars().peekable();
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('/', Some('/')) => {
                out.push(' ');
                while let Some(&n) = chars.peek().filter(|n| **n != '\n') {
                    out.push(blank(n));
                    chars.next();
                }
            }
            ('/', Some('*')) => {
                out.push(' ');
                let mut last = ' ';
                for n in chars.by_ref() {
                    out.push(blank(n));
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
            }
            ('"', _) => {
                out.push('"');
                let mut escaped = false;
                for n in chars.by_ref() {
                    if n == '"' && !escaped {
                        out.push('"');
                        break;
                    }
                    escaped = n == '\\' && !escaped;
                    out.push(blank(n));
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Whether `c` can be part of an identifier.
fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte offsets of whole-word occurrences of `word` in `text`.
pub(crate) fn tokens<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word)
        .map(|(at, _)| at)
        .filter(move |&at| {
            !text[..at].chars().next_back().is_some_and(ident)
                && !text[at + word.len()..].chars().next().is_some_and(ident)
        })
}

/// The definition of function `name` in `text` (comments blanked): its name's offset and its
/// body, braces included. A call (no body after the parameters) is not a definition.
pub(crate) fn function(text: &str, name: &str) -> Option<(usize, Range<usize>)> {
    tokens(text, name).find_map(|at| body_after(text, at + name.len()).map(|body| (at, body)))
}

/// The body following a function name ending at `from`: optional generics, parameters, `{...}`.
fn body_after(text: &str, from: usize) -> Option<Range<usize>> {
    let mut at = skip_space(text, from);
    if text[at..].starts_with('<') {
        at = skip_space(text, matching(text, at, '<', '>')? + 1);
    }
    if !text[at..].starts_with('(') {
        return None;
    }
    at = skip_space(text, matching(text, at, '(', ')')? + 1);
    match text[at..].starts_with('{') {
        true => matching(text, at, '{', '}').map(|end| at..end + 1),
        false => None,
    }
}

fn skip_space(text: &str, from: usize) -> usize {
    from + text[from..].len() - text[from..].trim_start().len()
}

/// The offset of the `close` matching the `open` at `at`.
fn matching(text: &str, at: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in text[at..].char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(at + i);
            }
        }
    }
    None
}
