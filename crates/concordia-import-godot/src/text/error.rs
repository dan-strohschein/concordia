//! Parse errors: what went wrong and where.

use super::Span;

/// A parse or model error, with the span of the text that caused it.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{kind} ({span})")]
pub struct ParseError {
    /// What went wrong.
    pub kind: ParseErrorKind,
    /// Where.
    pub span: Span,
}

/// What went wrong while reading a Godot text file.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ParseErrorKind {
    /// A character no token starts with.
    #[error("unexpected character {0:?}")]
    UnexpectedChar(char),
    /// A string with no closing quote.
    #[error("unterminated string")]
    UnterminatedString,
    /// A backslash escape Godot does not define.
    #[error("invalid escape sequence {0:?}")]
    InvalidEscape(String),
    /// A number that does not parse or does not fit its type.
    #[error("invalid number {0:?}")]
    InvalidNumber(String),
    /// A different token than the grammar allows here.
    #[error("expected {expected}, found {found}")]
    Expected {
        /// What the grammar allows.
        expected: &'static str,
        /// What was there.
        found: String,
    },
    /// An identifier that is not a known constructor or keyword.
    #[error("unknown identifier {0:?}")]
    UnknownIdentifier(String),
    /// A constructor with the wrong number of arguments.
    #[error("{name} takes {expected} arguments, found {found}")]
    WrongArity {
        /// The constructor.
        name: &'static str,
        /// How many it takes (or a multiple of, for packed arrays).
        expected: usize,
        /// How many there were.
        found: usize,
    },
    /// Nesting deeper than the parser allows.
    #[error("values nest deeper than {0} levels")]
    TooDeep(usize),
    /// A format-4 `PackedByteArray` whose base64 does not decode.
    #[error("invalid base64 in PackedByteArray: {0}")]
    InvalidBase64(String),
    /// A file format version this crate does not read.
    #[error("unsupported format {0}; Godot 4 text formats 3 and 4 are read")]
    UnsupportedFormat(i64),
    /// A section this kind of file does not have.
    #[error("unexpected section [{0}]")]
    UnexpectedSection(String),
    /// A section is missing a required attribute.
    #[error("[{section}] needs a {attribute} attribute")]
    MissingAttribute {
        /// The section.
        section: String,
        /// The attribute.
        attribute: &'static str,
    },
    /// An attribute or setting holds the wrong kind of value.
    #[error("{name} must be {expected}, found {found}")]
    WrongType {
        /// The attribute or key.
        name: String,
        /// The expected kind.
        expected: &'static str,
        /// The kind found.
        found: &'static str,
    },
    /// The same resource id is declared twice.
    #[error("{0} is declared twice")]
    DuplicateId(String),
    /// A reference to an id that is not declared (above it, for sub-resources).
    #[error("{0} is not declared before it is used")]
    UndeclaredReference(String),
    /// A scene whose node tree is malformed.
    #[error("invalid node tree: {0}")]
    InvalidTree(String),
    /// A malformed `res://` path.
    #[error("invalid resource path {0:?}")]
    InvalidResPath(String),
    /// A malformed `uid://` reference.
    #[error("invalid uid {0:?}")]
    InvalidUid(String),
    /// A binary resource (`.res`) that can't be read.
    #[error("invalid binary resource: {0}")]
    Binary(String),
}

impl ParseError {
    /// An error of `kind` at `span`.
    #[must_use]
    pub fn new(kind: ParseErrorKind, span: Span) -> Self {
        Self { kind, span }
    }
}
