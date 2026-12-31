//! Project errors.

use std::path::PathBuf;

use concordia_api::ApiError;
use concordia_api::transport::connection::HostKind;
use concordia_evolve::{IdError, ManifestError, ProjectError};

/// A project could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// `concordia.toml` is unreadable or invalid.
    #[error("{path}: {message}")]
    Manifest {
        /// The manifest path.
        path: PathBuf,
        /// What is wrong.
        message: String,
    },
    /// A file the manifest names is unreadable or invalid.
    #[error("{path}: {message}")]
    File {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        message: String,
    },
    /// `CONCORDIA_BACKEND` names no backend.
    #[cfg(feature = "render")]
    #[error("{0}")]
    Backend(#[from] concordia_rhi_select::SelectError),
    /// The first-party plugins could not be linked (an engine bug).
    #[error(transparent)]
    FirstParty(#[from] FirstPartyError),
    /// The engine could not start.
    #[error("engine: {0}")]
    Engine(#[from] ApiError),
    /// A live engine for this project runs another Concordia version (ADR-0082).
    #[error(
        "{host} (pid {pid}) runs the engine for this project with Concordia {theirs}, but this is {ours}; close it or use the same version"
    )]
    VersionMismatch {
        /// The host's pid.
        pid: u32,
        /// The kind of host.
        host: HostKind,
        /// The host's version.
        theirs: String,
        /// This process's version.
        ours: String,
    },
}

/// Why the first-party plugins could not be enabled.
#[derive(Debug, thiserror::Error)]
pub enum FirstPartyError {
    /// A first-party manifest doesn't parse (an engine bug).
    #[error("first-party plugin manifest: {0}")]
    Manifest(#[from] ManifestError),
    /// A first-party plugin id is invalid (an engine bug).
    #[error("first-party plugin id: {0}")]
    Id(#[from] IdError),
    /// The project's `[plugins]` or lock edit failed.
    #[error(transparent)]
    Project(#[from] ProjectError),
    /// Writing a plugin's `evolve.toml` failed.
    #[error("{path}: {message}")]
    Write {
        /// The file.
        path: String,
        /// The I/O error.
        message: String,
    },
}

/// Windowed play stopped with an error (M19 19.1b).
#[derive(Debug, thiserror::Error)]
pub enum PlayError {
    /// An Engine API call failed (its suggestions are in the error's data).
    #[error("{}", .0.message)]
    Api(ApiError),
    /// Anything else: the window, the async runtime, a bad option.
    #[error("{0}")]
    Failed(String),
}

impl From<ApiError> for PlayError {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}
