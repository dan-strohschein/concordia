//! Cloth errors.

/// Why a garment or its data is invalid.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ClothError {
    /// A map or setting is out of range.
    #[error("{0}")]
    Invalid(String),
    /// The render or simulation mesh can't be used.
    #[error("mesh: {0}")]
    Mesh(String),
    /// The GPU solver failed (device, shader or submission).
    #[error("gpu: {0}")]
    Gpu(String),
    /// A packaged game's shaders lack a cloth kernel (ADR-0400 D3).
    #[error("{0}")]
    MissingShader(String),
}
