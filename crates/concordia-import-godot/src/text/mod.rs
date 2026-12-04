//! The text layer: a lexer and recursive-descent parser for Godot 4 text resources.
//!
//! Every Godot text file (tscn, tres, `project.godot`, `.import`) is a list of sections of
//! `key = value` lines whose values are [`GodotVariant`] literals. This module reads that shared
//! shape into a [`TextDocument`]; the typed readers build on it.

mod document;
mod emit;
mod error;
mod lexer;
mod parser;
mod span;
mod variant;

pub use document::{Property, PropertyList, Section, Tag, TextDocument};
pub use emit::emit_variant;
pub use error::{ParseError, ParseErrorKind};
pub use parser::{MAX_DEPTH, parse_document, parse_variant};
pub use span::{LineCol, Span};
pub use variant::{GodotVariant, ResourceRef, TypeSpec};

/// A Godot 4 text-resource format version; it decides how `PackedByteArray` is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Format {
    /// `format=3` (Godot 4.0+): packed byte arrays inline.
    V3,
    /// `format=4` (Godot 4.3+): packed byte arrays as base64.
    V4,
}

impl Format {
    /// The format for a header's `format=` number.
    #[must_use]
    pub fn from_number(n: i64) -> Option<Self> {
        match n {
            3 => Some(Self::V3),
            4 => Some(Self::V4),
            _ => None,
        }
    }

    /// The header's `format=` number.
    #[must_use]
    pub fn number(self) -> u8 {
        match self {
            Self::V3 => 3,
            Self::V4 => 4,
        }
    }
}
