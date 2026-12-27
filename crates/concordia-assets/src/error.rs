//! Asset errors.

use std::path::PathBuf;

/// An asset operation failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AssetError {
    /// A file could not be read or written.
    #[error("asset io: {0}")]
    Io(String),
    /// A path is absolute or leaves the project.
    #[error("asset path {0:?} must be relative and inside the project")]
    Path(String),
    /// A file a source reads beside it is absolute or climbs out of the root.
    #[error(
        "{source_path} reads {name:?}, which is not a file inside the project (absolute, or \
         climbing out of it)"
    )]
    Escapes {
        /// The source reading it.
        source_path: PathBuf,
        /// The name as the source gives it.
        name: String,
    },
    /// No importer handles the file's extension.
    #[error("no importer for {path} (extension {extension:?}); known: {known}")]
    NoImporter {
        /// The file.
        path: PathBuf,
        /// Its extension.
        extension: String,
        /// Extensions with importers.
        known: String,
    },
    /// The file's importer belongs to a project module that is off.
    #[error(
        "no importer for {path}: `.{extension}` files need the `{module}` module; enable it in \
         concordia.toml"
    )]
    ModuleOff {
        /// The file.
        path: PathBuf,
        /// The gated extension it has.
        extension: String,
        /// The module to enable, as its manifest table (`[vfx]`).
        module: String,
    },
    /// An importer rejected the source.
    #[error("importing {path}: {reason}")]
    Import {
        /// The file.
        path: PathBuf,
        /// Why.
        reason: String,
    },
    /// A sidecar is malformed.
    #[error("sidecar {path}: {reason}")]
    Sidecar {
        /// The sidecar.
        path: PathBuf,
        /// Why.
        reason: String,
    },
    /// A reference names nothing known.
    #[error("unknown asset {0}")]
    NotFound(String),
    /// A reference is malformed.
    #[error("invalid asset reference {input:?}: {reason}")]
    Reference {
        /// The text.
        input: String,
        /// Why.
        reason: String,
    },
    /// Derived data could not be decoded (the DDC entry is rebuilt on the next load).
    #[error("derived data: {0}")]
    Decode(String),
    /// A packaged game asked for an asset its package doesn't hold (M19 19.3): nothing imports
    /// at run time, so the cook must have included it.
    #[error("{0} is not in the package (the cook left it out; packaged games never import)")]
    NotPacked(String),
    /// A package could not be read (a corrupt or unreadable pack).
    #[error("package: {0}")]
    Package(String),
}

pub(crate) fn io(path: &std::path::Path, e: impl std::fmt::Display) -> AssetError {
    AssetError::Io(format!("{}: {e}", path.display()))
}

impl From<concordia_script_protocol::reference::AssetRefError> for AssetError {
    fn from(e: concordia_script_protocol::reference::AssetRefError) -> Self {
        Self::Reference {
            input: e.input,
            reason: e.reason,
        }
    }
}
