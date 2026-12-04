//! Scaffolds that fail first: one `todo!` test per suite label, and a module skeleton.

use crate::error::TranslateError;
use crate::gdscript::Structure;

/// A Rust test file for the GDScript suite `source` named `suite`.
pub fn suite(_source: &str, suite: &str) -> Result<String, TranslateError> {
    Err(TranslateError::Scaffold(format!("not yet: {suite}")))
}

/// A Rust module skeleton for the script at `path`.
pub fn module(_s: &Structure, path: &str) -> Result<String, TranslateError> {
    Err(TranslateError::Scaffold(format!("not yet: {path}")))
}
