//! Why a save or settings operation failed.

use std::path::PathBuf;

/// A save store error; every one names what failed.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// A bad slot name, game id, payload or setting.
    #[error("{0}")]
    Invalid(String),
    /// The file system refused.
    #[error("{path}: {source}")]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
    /// A save or settings file that doesn't read.
    #[error("{path}: {message}")]
    Corrupt {
        /// The file.
        path: PathBuf,
        /// Why.
        message: String,
    },
    /// The platform's per-user folder can't be found (its environment variable is unset).
    #[error("no per-user folder: {0}")]
    NoUserFolder(String),
}

impl SaveError {
    /// An I/O error on `path`.
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
