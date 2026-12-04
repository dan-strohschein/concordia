//! Unreal importer errors.

/// Why a bundle can't be read.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum UnrealError {
    /// A file can't be read.
    #[error("cannot read {path}: {reason}")]
    Io {
        /// The file.
        path: String,
        /// Why.
        reason: String,
    },
    /// A file is not the JSON it should be.
    #[error("{path} is not valid JSON: {reason}")]
    Json {
        /// The bundle-relative file.
        path: String,
        /// Why.
        reason: String,
    },
    /// A file breaks the bundle's JSON Schema.
    #[error("{path} breaks the ixbundle schema:\n{problems}")]
    Schema {
        /// The bundle-relative file.
        path: String,
        /// Each violation with its JSON Pointer.
        problems: String,
    },
    /// The manifest disagrees with the files.
    #[error("bundle.json: {0}")]
    Manifest(String),
    /// A level document can't be loaded as interchange.
    #[error("level {path}: {reason}")]
    Level {
        /// The bundle-relative file.
        path: String,
        /// Why.
        reason: String,
    },
}

impl From<UnrealError> for concordia_interchange::IxError {
    fn from(e: UnrealError) -> Self {
        let path = match &e {
            UnrealError::Io { path, .. }
            | UnrealError::Json { path, .. }
            | UnrealError::Schema { path, .. }
            | UnrealError::Level { path, .. } => path.clone(),
            UnrealError::Manifest(_) => "bundle.json".to_owned(),
        };
        Self::Source {
            path,
            reason: e.to_string(),
        }
    }
}
