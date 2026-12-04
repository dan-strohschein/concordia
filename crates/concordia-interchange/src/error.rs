//! Interchange errors.

/// Why a document can't be read, normalized, lowered or applied.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum IxError {
    /// `schema_version` is not `major.minor`.
    #[error("schema_version {0:?} is not `major.minor`, e.g. \"1.0\"")]
    BadVersion(String),
    /// The major version is not one this engine reads.
    #[error("interchange schema_version {found} is not supported; this engine reads {supported}")]
    UnsupportedVersion {
        /// The document's version.
        found: String,
        /// What is supported.
        supported: String,
    },
    /// The text is not a valid document.
    #[error("not a valid interchange document: {0}")]
    Parse(String),
    /// The document breaks a rule its types can't express.
    #[error("invalid interchange document at {at}: {problem}")]
    Invalid {
        /// Where (a JSON Pointer or source id).
        at: String,
        /// What is wrong.
        problem: String,
    },
    /// The declared coordinate system is unusable.
    #[error("coordinate system: {0}")]
    CoordinateSystem(String),
    /// An option is unusable.
    #[error("import option {option}: {problem}")]
    Option {
        /// The option.
        option: &'static str,
        /// What is wrong.
        problem: String,
    },
    /// Writing an output file's text failed.
    #[error("cannot write output: {0}")]
    Write(String),
    /// Reading a source file failed.
    #[error("cannot read source file {path}: {reason}")]
    Source {
        /// The file.
        path: String,
        /// Why.
        reason: String,
    },
}
