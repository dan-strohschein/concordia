//! Player errors.

/// The player could not start or stopped with an error.
#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    /// The game's project (its `concordia.toml`) could not be loaded or built.
    #[error(transparent)]
    Project(#[from] concordia_runtime::AppError),
    /// The per-user folder or its settings could not be read.
    #[error(transparent)]
    Save(#[from] concordia_save::SaveError),
    /// The log could not be set up.
    #[error(transparent)]
    Log(#[from] concordia_core::log::LogError),
    /// The package could not be opened or unpacked.
    #[error(transparent)]
    Package(#[from] concordia_package::PackageError),
    /// The package's asset index could not be read.
    #[error(transparent)]
    Asset(#[from] concordia_assets::AssetError),
    /// The game's native code isn't in this player, or doesn't describe itself.
    #[error("game code: {0}")]
    Code(String),
    /// Playing failed.
    #[error(transparent)]
    Play(#[from] concordia_runtime::PlayError),
}
