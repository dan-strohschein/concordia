//! Errors.

/// What can go wrong reading, mapping, scaffolding or converting.
#[derive(Debug, thiserror::Error)]
pub enum TranslateError {
    /// The GDScript parser couldn't run.
    #[error("GDScript parser: {0}")]
    Parser(String),
    /// A map table is malformed.
    #[error("map {file}: {message}")]
    Map {
        /// The table.
        file: String,
        /// What is wrong.
        message: String,
    },
    /// A file couldn't be read.
    #[error("{path}: {message}")]
    Io {
        /// The file.
        path: String,
        /// The I/O error.
        message: String,
    },
    /// A project file is malformed.
    #[error("{path}: {message}")]
    Project {
        /// The file.
        path: String,
        /// What is wrong.
        message: String,
    },
    /// The dependency graph can't answer.
    #[error("dependency graph: {0}")]
    Graph(String),
    /// A scaffold can't be written.
    #[error("scaffold: {0}")]
    Scaffold(String),
    /// Runner output or results are malformed.
    #[error("oracle: {0}")]
    Oracle(String),
    /// A Blueprint dump is malformed.
    #[error("blueprint: {0}")]
    Blueprint(String),
    /// A trace or its bindings are malformed.
    #[error("trace: {0}")]
    Trace(String),
    /// A text document is malformed.
    #[error("{what}: {message}")]
    Document {
        /// What was read.
        what: String,
        /// The reader's message.
        message: String,
    },
}

impl TranslateError {
    /// An I/O error on `path`.
    pub fn io(path: impl std::fmt::Display, e: &std::io::Error) -> Self {
        Self::Io {
            path: path.to_string(),
            message: e.to_string(),
        }
    }

    /// A document error reading `what`.
    pub fn document(what: impl Into<String>, e: impl std::fmt::Display) -> Self {
        Self::Document {
            what: what.into(),
            message: e.to_string(),
        }
    }
}
