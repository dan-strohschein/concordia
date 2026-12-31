//! Server errors.

use std::path::PathBuf;

/// The server could not start or stopped with an error.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    /// The server's settings are unreadable or out of range.
    #[error("{path}: {message}")]
    Config {
        /// The settings file.
        path: PathBuf,
        /// What is wrong.
        message: String,
    },
    /// The package can't be played.
    #[error(transparent)]
    Game(#[from] concordia_player::PlayerError),
    /// The game's project can't be served.
    #[error(transparent)]
    Project(#[from] concordia_runtime::AppError),
    /// The log could not be set up.
    #[error(transparent)]
    Log(#[from] concordia_core::log::LogError),
    /// Playing failed.
    #[error(transparent)]
    Play(#[from] concordia_runtime::PlayError),
    /// The operating system refused something.
    #[error("{0}")]
    System(String),
}
