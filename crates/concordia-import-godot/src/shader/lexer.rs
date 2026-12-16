//! Godot shading language tokens: identifiers, numbers and punctuation, each at its file and line.
//! Comments are blanked before lexing (`strip_comments`), keeping line breaks so lines stay true.

use super::error::{At, ShaderProblem};

/// A token's kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// An identifier or keyword.
    Ident(String),
    /// A floating-point literal (its value).
    Float(f64),
    /// An integer literal (its value; `unsigned` for a `u` suffix).
    Int {
        /// The value.
        value: i64,
        /// Written with a `u` suffix.
        unsigned: bool,
    },
    /// A string literal (only `#include` uses them).
    Str(String),
    /// Punctuation or an operator.
    Punct(&'static str),
}

/// A token and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// What it is.
    pub tok: Tok,
    /// Where it starts.
    pub at: At,
}

impl Token {
    /// Whether it is punctuation `p`.
    pub fn is(&self, p: &str) -> bool {
        matches!(&self.tok, Tok::Punct(q) if *q == p)
    }

    /// The identifier's text.
    pub fn ident(&self) -> Option<&str> {
        match &self.tok {
            Tok::Ident(s) => Some(s),
            _ => None,
        }
    }
}

/// Operators, longest first so the lexer takes the longest match.
const PUNCT: [&str; 46] = [
    "<<=", ">>=", "++", "--", "<=", ">=", "==", "!=", "&&", "||", "^^", "+=", "-=", "*=", "/=",
    "%=", "&=", "|=", "^=", "<<", ">>", "+", "-", "*", "/", "%", "<", ">", "=", "!", "~", "&", "|",
    "^", "?", ":", ";", ",", ".", "(", ")", "[", "]", "{", "}", "#",
];

/// `code` with `//` and `/* */` comments replaced by spaces (line breaks kept).
pub fn strip_comments(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('/', Some('/')) => {
                while chars.peek().is_some_and(|&c| c != '\n') {
                    chars.next();
                }
                out.push(' ');
            }
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                    }
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            ('"', _) => {
                out.push('"');
                for c in chars.by_ref() {
                    out.push(c);
                    if c == '"' || c == '\n' {
                        break;
                    }
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// The tokens of one line (comments already stripped); `file` and `line` place them.
pub fn lex_line(text: &str, file: u16, line: u32) -> Result<Vec<Token>, ShaderProblem> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let at = At {
            file,
            line,
            col: u32::try_from(i + 1).unwrap_or(u32::MAX),
        };
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let (tok, len) = if c.is_ascii_alphabetic() || c == b'_' {
            ident(&text[i..])
        } else if c.is_ascii_digit()
            || (c == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            number(&text[i..]).map_err(|m| ShaderProblem::new(at, m))?
        } else if c == b'"' {
            string(&text[i..]).map_err(|m| ShaderProblem::new(at, m))?
        } else {
            let p = PUNCT
                .iter()
                .find(|p| text[i..].starts_with(**p))
                .ok_or_else(|| {
                    let ch = text[i..].chars().next().unwrap_or('?');
                    ShaderProblem::new(at, format!("unexpected character `{ch}`"))
                })?;
            (Tok::Punct(p), p.len())
        };
        out.push(Token { tok, at });
        i += len.max(1);
    }
    Ok(out)
}

fn ident(text: &str) -> (Tok, usize) {
    let len = text
        .bytes()
        .position(|b| !(b.is_ascii_alphanumeric() || b == b'_'))
        .unwrap_or(text.len());
    (Tok::Ident(text[..len].to_owned()), len)
}

/// A number: hexadecimal or decimal integers (optionally `u`), floats with a fraction, an exponent
/// or an `f` suffix.
fn number(text: &str) -> Result<(Tok, usize), String> {
    let bytes = text.as_bytes();
    if text.starts_with("0x") || text.starts_with("0X") {
        let digits = text[2..].bytes().take_while(u8::is_ascii_hexdigit).count();
        let value = i64::from_str_radix(&text[2..2 + digits], 16)
            .map_err(|e| format!("bad hexadecimal literal: {e}"))?;
        let unsigned = bytes
            .get(2 + digits)
            .is_some_and(|b| *b == b'u' || *b == b'U');
        return Ok((
            Tok::Int { value, unsigned },
            2 + digits + usize::from(unsigned),
        ));
    }
    let mut len = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    let mut float = false;
    if bytes.get(len) == Some(&b'.') {
        float = true;
        len += 1;
        len += bytes[len..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
    }
    if matches!(bytes.get(len), Some(b'e' | b'E')) {
        let mut j = len + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let digits = bytes[j.min(bytes.len())..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits > 0 {
            float = true;
            len = j + digits;
        }
    }
    let body = &text[..len];
    match bytes.get(len) {
        Some(b'f' | b'F') => {
            let value = body
                .parse()
                .map_err(|e| format!("bad float literal: {e}"))?;
            Ok((Tok::Float(value), len + 1))
        }
        Some(b'u' | b'U') if !float => {
            let value = body
                .parse()
                .map_err(|e| format!("bad integer literal: {e}"))?;
            Ok((
                Tok::Int {
                    value,
                    unsigned: true,
                },
                len + 1,
            ))
        }
        _ if float => {
            let value = body
                .parse()
                .map_err(|e| format!("bad float literal: {e}"))?;
            Ok((Tok::Float(value), len))
        }
        _ => {
            let value = body
                .parse()
                .map_err(|e| format!("bad integer literal: {e}"))?;
            Ok((
                Tok::Int {
                    value,
                    unsigned: false,
                },
                len,
            ))
        }
    }
}

fn string(text: &str) -> Result<(Tok, usize), String> {
    let rest = &text[1..];
    let end = rest
        .find('"')
        .ok_or_else(|| "unterminated string".to_owned())?;
    Ok((Tok::Str(rest[..end].to_owned()), end + 2))
}
