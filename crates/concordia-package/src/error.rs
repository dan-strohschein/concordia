//! Packaging errors.

use std::path::PathBuf;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A shader variant the game needs that isn't in its package.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
pub struct MissingVariant {
    /// The variant: its file, entry, stage, target, defines and generated modules.
    pub variant: String,
    /// Why it is missing: the compiler's message.
    pub reason: String,
}

/// A packaging step failed; each variant names what it was working on.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    /// A file could not be read or written.
    #[error("{path}: {message}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        message: String,
    },
    /// An entry name is empty, absolute, climbs (`..`) or holds a NUL.
    #[error("bad pack entry name {0:?}: names are relative, `/`-separated, with no `..` or NUL")]
    BadName(String),
    /// A pack isn't one this build reads.
    #[error("{path}: not a Concordia pack ({reason})")]
    Format {
        /// The pack.
        path: PathBuf,
        /// What was wrong.
        reason: String,
    },
    /// An entry's bytes don't hash to the content address the index records.
    #[error("{pack}: entry {name:?} is corrupt (its bytes don't match its blake3 hash)")]
    Corrupt {
        /// The pack.
        pack: PathBuf,
        /// The entry.
        name: String,
    },
    /// `package.ron` is malformed or inconsistent.
    #[error("package.ron: {0}")]
    Manifest(String),
    /// The project couldn't be cooked.
    #[error("cook: {0}")]
    Cook(String),
    /// Shader variants the game needs don't compile.
    #[error("{} of the game's shader variants don't compile; the first is {}", .0.len(), first(.0))]
    MissingVariants(Vec<MissingVariant>),
    /// There is no player to ship, or it isn't the one asked for.
    #[error("player: {0}")]
    Player(String),
    /// The game's code couldn't be built, packed or read.
    #[error("game code: {0}")]
    Code(String),
    /// The third-party notices are incomplete or can't be made; it names each crate or library.
    #[error("third-party notices: {0}")]
    Notices(String),
    /// A platform bundle couldn't be laid out, signed or archived.
    #[error("bundle: {0}")]
    Bundle(String),
    /// An asset step of the cook failed.
    #[error("cook: {context}: {source}")]
    Asset {
        /// What the cook was doing.
        context: String,
        /// The asset error.
        source: concordia_assets::AssetError,
    },
}

/// The first missing variant and why, for the error's one line.
fn first(missing: &[MissingVariant]) -> String {
    missing
        .first()
        .map(|m| format!("{}: {}", m.variant, m.reason))
        .unwrap_or_default()
}

/// An [`PackageError::Io`] for `path`.
pub(crate) fn io(path: &std::path::Path, e: impl std::fmt::Display) -> PackageError {
    PackageError::Io {
        path: path.to_path_buf(),
        message: e.to_string(),
    }
}
