//! What can go wrong building or reading a distance field.

use thiserror::Error;

/// A distance-field error.
#[derive(Debug, Error)]
pub enum SdfError {
    /// A setting or input out of range.
    #[error("invalid {what}: {reason}")]
    Invalid {
        /// The setting or input.
        what: &'static str,
        /// Why.
        reason: String,
    },
    /// Encoded bytes that aren't a field (or another version's).
    #[error("not a distance field: {0}")]
    Decode(String),
    /// The derived-data cache failed.
    #[error("the derived-data cache: {0}")]
    Cache(String),
}

impl SdfError {
    pub(crate) fn invalid(what: &'static str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            what,
            reason: reason.into(),
        }
    }
}
