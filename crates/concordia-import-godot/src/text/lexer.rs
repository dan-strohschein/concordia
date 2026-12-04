//! The lexer: tokens for values and tags, plus the line-level key reader.

use super::{ParseError, ParseErrorKind, Span};

/// One token of a Godot text value or tag.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Comma,
    Colon,
    Equal,
    /// An identifier, or `-inf`.
    Ident(String),
    /// A number's text; the parser decides int or float.
    Number(String),
    /// A string, escapes decoded.
    Str(String),
    /// `&"..."`.
    StringName(String),
    /// `@"..."`, a legacy node path literal.
    NodePathLit(String),
    Eof,
}

impl Token {
    /// A short description for error messages.
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::LBracket => "'['".into(),
            Self::RBracket => "']'".into(),
            Self::LBrace => "'{'".into(),
            Self::RBrace => "'}'".into(),
            Self::LParen => "'('".into(),
            Self::RParen => "')'".into(),
            Self::Comma => "','".into(),
            Self::Colon => "':'".into(),
            Self::Equal => "'='".into(),
            Self::Ident(s) => format!("identifier {s:?}"),
            Self::Number(s) => format!("number {s}"),
            Self::Str(_) => "a string".into(),
            Self::StringName(_) => "a StringName".into(),
            Self::NodePathLit(_) => "a node path".into(),
            Self::Eof => "end of input".into(),
        }
    }
}

/// What starts the next line-level item of a document.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LineItem {
    /// `key =`, with the key's span.
    Key(String, Span),
    /// A `[` that opens a section tag.
    Section(Span),
    Eof,
}

/// A cursor over the source text.
#[derive(Debug, Clone)]
pub(crate) struct Lexer<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek_char()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn error_here(&self, kind: ParseErrorKind, start: usize) -> ParseError {
        ParseError::new(kind, Span::new(start, self.pos))
    }

    /// Skips whitespace and `;` or `#` comments.
    pub(crate) fn skip_trivia(&mut self) {
        while let Some(c) = self.peek_char() {
            if c.is_whitespace() {
                self.bump();
            } else if c == ';' || c == '#' {
                while self.peek_char().is_some_and(|c| c != '\n') {
                    self.bump();
                }
            } else {
                break;
            }
        }
    }

    /// The next token and its span.
    pub(crate) fn next_token(&mut self) -> Result<(Token, Span), ParseError> {
        self.skip_trivia();
        let start = self.pos;
        let Some(c) = self.bump() else {
            return Ok((Token::Eof, Span::new(start, start)));
        };
        let token = match c {
            '[' => Token::LBracket,
            ']' => Token::RBracket,
            '{' => Token::LBrace,
            '}' => Token::RBrace,
            '(' => Token::LParen,
            ')' => Token::RParen,
            ',' => Token::Comma,
            ':' => Token::Colon,
            '=' => Token::Equal,
            '"' => Token::Str(self.string_body(start)?),
            '&' | '@' => self.prefixed_string(c, start)?,
            '-' | '+' if self.peek_char().is_some_and(char::is_alphabetic) => {
                let ident = self.ident_tail(start);
                Token::Ident(ident)
            }
            c if c.is_ascii_digit() || matches!(c, '-' | '+' | '.') => self.number(start)?,
            c if c.is_alphabetic() || c == '_' => Token::Ident(self.ident_tail(start)),
            other => return Err(self.error_here(ParseErrorKind::UnexpectedChar(other), start)),
        };
        Ok((token, Span::new(start, self.pos)))
    }

    fn prefixed_string(&mut self, prefix: char, start: usize) -> Result<Token, ParseError> {
        if self.peek_char() != Some('"') {
            return Err(self.error_here(ParseErrorKind::UnexpectedChar(prefix), start));
        }
        self.bump();
        let body = self.string_body(start)?;
        Ok(if prefix == '&' {
            Token::StringName(body)
        } else {
            Token::NodePathLit(body)
        })
    }

    fn ident_tail(&mut self, start: usize) -> String {
        while self
            .peek_char()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            self.bump();
        }
        self.src[start..self.pos].to_owned()
    }

    fn number(&mut self, start: usize) -> Result<Token, ParseError> {
        let mut prev = self.src[start..self.pos].chars().next_back();
        while let Some(c) = self.peek_char() {
            let sign_after_exp = matches!(c, '+' | '-') && matches!(prev, Some('e' | 'E'));
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || sign_after_exp {
                self.bump();
                prev = Some(c);
            } else {
                break;
            }
        }
        let text = &self.src[start..self.pos];
        if text.chars().any(|c| c.is_ascii_digit()) {
            Ok(Token::Number(text.to_owned()))
        } else {
            Err(self.error_here(ParseErrorKind::InvalidNumber(text.to_owned()), start))
        }
    }

    /// Reads a string body after its opening quote, decoding escapes.
    fn string_body(&mut self, start: usize) -> Result<String, ParseError> {
        let mut out = String::new();
        loop {
            let Some(c) = self.bump() else {
                return Err(self.error_here(ParseErrorKind::UnterminatedString, start));
            };
            match c {
                '"' => return Ok(out),
                '\\' => out.push(self.escape()?),
                c => out.push(c),
            }
        }
    }

    fn escape(&mut self) -> Result<char, ParseError> {
        let at = self.pos - 1;
        let Some(c) = self.bump() else {
            return Err(self.error_here(ParseErrorKind::UnterminatedString, at));
        };
        Ok(match c {
            'b' => '\u{8}',
            't' => '\t',
            'n' => '\n',
            'f' => '\u{c}',
            'r' => '\r',
            '\\' | '"' | '\'' => c,
            'u' => self.unicode_escape(at, 4)?,
            'U' => self.unicode_escape(at, 6)?,
            other => {
                return Err(
                    self.error_here(ParseErrorKind::InvalidEscape(format!("\\{other}")), at)
                );
            }
        })
    }

    fn hex_digits(&mut self, at: usize, count: usize) -> Result<u32, ParseError> {
        let mut value = 0u32;
        for _ in 0..count {
            let digit = self.bump().and_then(|c| c.to_digit(16));
            let Some(d) = digit else {
                let text = self.src[at..self.pos].to_owned();
                return Err(self.error_here(ParseErrorKind::InvalidEscape(text), at));
            };
            value = value * 16 + d;
        }
        Ok(value)
    }

    fn unicode_escape(&mut self, at: usize, count: usize) -> Result<char, ParseError> {
        let mut code = self.hex_digits(at, count)?;
        if (0xD800..0xDC00).contains(&code) && self.src[self.pos..].starts_with("\\u") {
            self.pos += 2;
            let low = self.hex_digits(at, 4)?;
            if (0xDC00..0xE000).contains(&low) {
                code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
            }
        }
        char::from_u32(code).ok_or_else(|| {
            let text = self.src[at..self.pos].to_owned();
            self.error_here(ParseErrorKind::InvalidEscape(text), at)
        })
    }

    /// The next line-level item: a `key =`, a section `[`, or the end.
    pub(crate) fn line_item(&mut self) -> Result<LineItem, ParseError> {
        self.skip_trivia();
        let start = self.pos;
        match self.peek_char() {
            None => Ok(LineItem::Eof),
            Some('[') => {
                self.bump();
                Ok(LineItem::Section(Span::new(start, self.pos)))
            }
            Some('"') => {
                self.bump();
                let key = self.string_body(start)?;
                let span = Span::new(start, self.pos);
                self.expect_equal()?;
                Ok(LineItem::Key(key, span))
            }
            Some(_) => self.bare_key(start),
        }
    }

    fn bare_key(&mut self, start: usize) -> Result<LineItem, ParseError> {
        while let Some(c) = self.peek_char() {
            if c == '=' || c == '\n' {
                break;
            }
            self.bump();
        }
        let key = self.src[start..self.pos].trim_end();
        let span = Span::new(start, start + key.len());
        if key.is_empty() || self.peek_char() != Some('=') {
            let found = self
                .peek_char()
                .map_or("end of input".into(), |c| format!("{c:?}"));
            return Err(ParseError::new(
                ParseErrorKind::Expected {
                    expected: "'=' after a key",
                    found,
                },
                Span::new(start, self.pos),
            ));
        }
        let key = key.to_owned();
        self.bump();
        Ok(LineItem::Key(key, span))
    }

    fn expect_equal(&mut self) -> Result<(), ParseError> {
        let (token, span) = self.next_token()?;
        if token == Token::Equal {
            Ok(())
        } else {
            Err(ParseError::new(
                ParseErrorKind::Expected {
                    expected: "'='",
                    found: token.describe(),
                },
                span,
            ))
        }
    }

    /// The raw name of a section tag, read up to whitespace or `]`.
    pub(crate) fn tag_name(&mut self) -> Result<(String, Span), ParseError> {
        let start = self.pos;
        while self
            .peek_char()
            .is_some_and(|c| !c.is_whitespace() && c != ']')
        {
            self.bump();
        }
        if self.pos == start {
            let found = self
                .peek_char()
                .map_or("end of input".into(), |c| format!("{c:?}"));
            return Err(ParseError::new(
                ParseErrorKind::Expected {
                    expected: "a section name",
                    found,
                },
                Span::new(start, self.pos),
            ));
        }
        Ok((
            self.src[start..self.pos].to_owned(),
            Span::new(start, self.pos),
        ))
    }

    /// True when the next significant character is `c`.
    pub(crate) fn next_is(&mut self, c: char) -> bool {
        self.skip_trivia();
        self.peek_char() == Some(c)
    }
}
