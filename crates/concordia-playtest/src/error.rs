//! Why a play-test could not start or a client did not answer.

use std::path::PathBuf;

use concordia_api::{ApiError, ApiErrorKind};

/// A play-test failure.
#[derive(Debug, thiserror::Error)]
pub enum PlaytestError {
    /// No `concordia` program to run clients with.
    #[error(
        "no concordia program to start clients with. It is looked for in {looked}. In an engine checkout, build it with `cargo build --release -p concordia-cli`, or set {env} to it",
        env = crate::program::PROGRAM_ENV
    )]
    NoProgram {
        /// Where it was looked for.
        looked: String,
    },
    /// A file or process operation failed.
    #[error("{what} {path}: {source}", path = path.display())]
    Io {
        /// What was being done.
        what: &'static str,
        /// To which file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
    /// The client's process has ended or closed its pipe.
    #[error("client {0} has closed")]
    Closed(u16),
    /// The client took too long to answer.
    #[error("client {0} didn't answer in time; it may still be starting (net.playtest.status)")]
    Silent(u16),
}

impl From<PlaytestError> for ApiError {
    fn from(e: PlaytestError) -> Self {
        let kind = match e {
            PlaytestError::Io { .. } => ApiErrorKind::Internal,
            _ => ApiErrorKind::InvalidParams,
        };
        Self::new(kind, e.to_string())
    }
}
