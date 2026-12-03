//! Splits an advance expression into tokens, each with its 1-based char column.

use super::{BinaryOp, ExprError, ExprErrorKind};

/// A token's kind.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    /// A parameter name.
    Ident(String),
    /// `true` or `false`.
    Bool(bool),
    /// An int literal.
    Int(i32),
    /// A finite float literal.
    Float(f32),
    /// `(`
    Open,
    /// `)`
    Close,
    /// `!`
    Bang,
    /// A binary operator (`-` is also unary negation).
    Op(BinaryOp),
    /// The end of the input.
    End,
}

impl Tok {
    /// How the token reads in an error message.
    pub(super) fn describe(&self) -> String {
        match self {
            Self::Ident(name) => format!("`{name}`"),
            Self::Bool(b) => format!("`{b}`"),
            Self::Int(i) => format!("`{i}`"),
            Self::Float(f) => format!("`{f:?}`"),
            Self::Open => "`(`".to_owned(),
            Self::Close => "`)`".to_owned(),
            Self::Bang => "`!`".to_owned(),
            Self::Op(op) => format!("`{}`", op.symbol()),
            Self::End => "the end of the expression".to_owned(),
        }
    }
}

/// A token and its 1-based char column.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Token {
    /// The token.
    pub(super) tok: Tok,
    /// 1-based column, in chars.
    pub(super) column: usize,
}

/// Tokenizes `chars`; the last token is always [`Tok::End`].
pub(super) fn tokenize(chars: &[char]) -> Result<Vec<Token>, ExprError> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let (tok, len) = if c.is_ascii_alphabetic() || c == '_' {
            word(chars, i)?
        } else if c.is_ascii_digit() {
            number(chars, i)?
        } else {
            symbol(chars, i)?
        };
        tokens.push(Token { tok, column: i + 1 });
        i += len;
    }
    tokens.push(Token {
        tok: Tok::End,
        column: chars.len() + 1,
    });
    Ok(tokens)
}

fn syntax(at: usize, message: impl Into<String>) -> ExprError {
    ExprError::new(at + 1, ExprErrorKind::Syntax, message)
}

fn run(chars: &[char], from: usize, accept: impl Fn(char) -> bool) -> usize {
    chars[from..].iter().take_while(|c| accept(**c)).count()
}

/// A name, `true` or `false` starting at `at`.
fn word(chars: &[char], at: usize) -> Result<(Tok, usize), ExprError> {
    let len = run(chars, at, |c| c.is_ascii_alphanumeric() || c == '_');
    let text: String = chars[at..at + len].iter().collect();
    let tok = match text.as_str() {
        "true" => Tok::Bool(true),
        "false" => Tok::Bool(false),
        _ if is_non_finite(&text) => {
            return Err(syntax(
                at,
                format!("`{text}`: non-finite float literals are not allowed"),
            ));
        }
        _ => Tok::Ident(text),
    };
    Ok((tok, len))
}

fn is_non_finite(word: &str) -> bool {
    ["nan", "inf", "infinity"]
        .iter()
        .any(|w| word.eq_ignore_ascii_case(w))
}

/// An int (`[0-9]+`) or float (`[0-9]+ '.' [0-9]* exp?` or `[0-9]+ exp`) literal at `at`.
fn number(chars: &[char], at: usize) -> Result<(Tok, usize), ExprError> {
    let mut len = run(chars, at, |c| c.is_ascii_digit());
    let mut float = false;
    if chars.get(at + len) == Some(&'.') {
        float = true;
        len += 1;
        len += run(chars, at + len, |c| c.is_ascii_digit());
    }
    if matches!(chars.get(at + len), Some('e' | 'E')) {
        float = true;
        len += exponent(chars, at + len).ok_or_else(|| {
            syntax(
                at,
                "malformed number: an exponent needs digits (`1e3`, `2.5e-1`)",
            )
        })?;
    }
    if chars
        .get(at + len)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
    {
        return Err(syntax(at, "malformed number"));
    }
    let text: String = chars[at..at + len].iter().collect();
    let tok = if float {
        float_literal(&text).map_err(|m| syntax(at, m))?
    } else {
        int_literal(&text).map_err(|m| syntax(at, m))?
    };
    Ok((tok, len))
}

/// The length of `e[+-]?[0-9]+` at `at`, if it is one.
fn exponent(chars: &[char], at: usize) -> Option<usize> {
    let sign = usize::from(matches!(chars.get(at + 1), Some('+' | '-')));
    let digits = run(chars, at + 1 + sign, |c| c.is_ascii_digit());
    (digits > 0).then_some(1 + sign + digits)
}

fn int_literal(text: &str) -> Result<Tok, String> {
    text.parse::<i32>().map(Tok::Int).map_err(|_| {
        format!(
            "int literal `{text}` is out of range (at most {}; write `-2147483647 - 1` for the least)",
            i32::MAX
        )
    })
}

fn float_literal(text: &str) -> Result<Tok, String> {
    match text.parse::<f32>() {
        Ok(f) if f.is_finite() => Ok(Tok::Float(f)),
        _ => Err(format!("float literal `{text}` is out of the f32 range")),
    }
}

/// An operator or parenthesis at `at`.
fn symbol(chars: &[char], at: usize) -> Result<(Tok, usize), ExprError> {
    let next = chars.get(at + 1).copied();
    let two = |tok| Ok((tok, 2));
    let one = |tok| Ok((tok, 1));
    match (chars[at], next) {
        ('(', _) => one(Tok::Open),
        (')', _) => one(Tok::Close),
        ('+', _) => one(Tok::Op(BinaryOp::Add)),
        ('-', _) => one(Tok::Op(BinaryOp::Sub)),
        ('*', _) => one(Tok::Op(BinaryOp::Mul)),
        ('/', _) => one(Tok::Op(BinaryOp::Div)),
        ('=', Some('=')) => two(Tok::Op(BinaryOp::Eq)),
        ('!', Some('=')) => two(Tok::Op(BinaryOp::Ne)),
        ('<', Some('=')) => two(Tok::Op(BinaryOp::Le)),
        ('>', Some('=')) => two(Tok::Op(BinaryOp::Ge)),
        ('&', Some('&')) => two(Tok::Op(BinaryOp::And)),
        ('|', Some('|')) => two(Tok::Op(BinaryOp::Or)),
        ('!', _) => one(Tok::Bang),
        ('<', _) => one(Tok::Op(BinaryOp::Lt)),
        ('>', _) => one(Tok::Op(BinaryOp::Gt)),
        (c, _) => Err(syntax(at, unexpected(c, next))),
    }
}

/// Why a char starts no token.
fn unexpected(c: char, next: Option<char>) -> String {
    match c {
        '=' => "assignment is not allowed; compare with `==`".to_owned(),
        '&' => "`&` is not an operator; use `&&`".to_owned(),
        '|' => "`|` is not an operator; use `||`".to_owned(),
        '.' if next.is_some_and(|n| n.is_ascii_digit()) => {
            "a float needs a digit before its point (`0.5`)".to_owned()
        }
        '.' => "members (`.`) are not allowed; name a graph parameter".to_owned(),
        '"' | '\'' => "strings are not allowed".to_owned(),
        _ => format!("unexpected `{c}`: not part of an advance expression (ADR-0280)"),
    }
}
