//! What an importer extension returns, on both sides of the plugin boundary.

/// One file an importer produced.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImportedArtifact {
    /// Sub-path (`""` is the main asset).
    pub path: String,
    /// Asset kind name, e.g. `texture`.
    pub kind: String,
    /// The artifact's bytes.
    pub bytes: Vec<u8>,
}

/// An import's result.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct ImportedAsset {
    /// The artifacts.
    pub artifacts: Vec<ImportedArtifact>,
    /// What the import decided, one line each.
    pub notes: Vec<String>,
}
