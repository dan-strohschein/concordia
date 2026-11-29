//! What can go wrong in Photon's models.

use thiserror::Error;

/// A Photon error.
#[derive(Debug, Error)]
pub enum PhotonError {
    /// An input or setting out of range.
    #[error("invalid {what}: {reason}")]
    Invalid {
        /// The input or setting.
        what: &'static str,
        /// Why.
        reason: String,
    },
}

impl PhotonError {
    pub(crate) fn invalid(what: &'static str, reason: impl Into<String>) -> Self {
        Self::Invalid {
            what,
            reason: reason.into(),
        }
    }
}
