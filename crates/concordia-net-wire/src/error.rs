//! Wire errors.

/// A wire encoding or decoding error; decoding never panics on any input.
#[derive(Debug, thiserror::Error)]
pub enum WireError {
    /// The input ended before the value did.
    #[error("unexpected end of input: needed {needed} more bits")]
    Truncated {
        /// Bits still needed.
        needed: usize,
    },
    /// A value is outside what its encoding allows.
    #[error("invalid value: {0}")]
    Invalid(String),
    /// The peer's build differs from ours.
    #[error("build mismatch: {0}")]
    BuildMismatch(String),
    /// An error from `concordia-reflect`'s wire codec.
    #[error("reflect wire: {0}")]
    Reflect(String),
    /// A delta was made against a different baseline than the one it is applied to.
    #[error("baseline mismatch: {0}")]
    BaselineMismatch(String),
}

impl From<concordia_reflect::wire::WireError> for WireError {
    fn from(e: concordia_reflect::wire::WireError) -> Self {
        Self::Reflect(e.to_string())
    }
}
