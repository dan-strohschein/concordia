//! Why a transient asset command was refused (nothing changed).

use concordia_core::transient::{TransientId, TransientKind};

/// A refused transient asset command; the registry is unchanged.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TransientError {
    /// The id names no live transient asset.
    #[error("{0} is not a live transient asset (never made in this play session, or released)")]
    Unknown(TransientId),
    /// The reference does not name a transient asset at all.
    #[error("{0} is not a transient reference (transient:<mesh|material|texture|effect>/<n>)")]
    NotTransient(String),
    /// The id names an asset of another kind.
    #[error("{id} is a {found}, not a {expected}")]
    WrongKind {
        /// The id.
        id: TransientId,
        /// The kind the command needs.
        expected: TransientKind,
        /// Its kind.
        found: TransientKind,
    },
    /// The mesh data is invalid (`field` names the stream or range).
    #[error("mesh {field}: {reason}")]
    Mesh {
        /// The stream or range at fault, e.g. `positions[3]` or `first_vertex`.
        field: String,
        /// Why.
        reason: String,
    },
    /// The texture data is invalid.
    #[error("texture {field}: {reason}")]
    Texture {
        /// The size, region or mip at fault.
        field: String,
        /// Why.
        reason: String,
    },
    /// The material instance is invalid (its parent, a parameter or the resolved material).
    #[error("material {field}: {reason}")]
    Material {
        /// The parameter or `parent`.
        field: String,
        /// Why.
        reason: String,
    },
    /// The effect is invalid (M21 21.50).
    #[error("effect: {0}")]
    Effect(String),
    /// A script run's name for a new asset can't be used.
    #[error("{0} can't name a new transient asset: {1}")]
    BadName(TransientId, String),
    /// The session has made too many transient assets.
    #[error("the play session ran out of transient ids")]
    Exhausted,
}

impl TransientError {
    /// A mesh error at `field`.
    pub(crate) fn mesh(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Mesh {
            field: field.into(),
            reason: reason.into(),
        }
    }

    /// A texture error at `field`.
    pub(crate) fn texture(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Texture {
            field: field.into(),
            reason: reason.into(),
        }
    }

    /// An effect error.
    pub(crate) fn effect(reason: impl Into<String>) -> Self {
        Self::Effect(reason.into())
    }

    /// A material error at `field`.
    pub(crate) fn material(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self::Material {
            field: field.into(),
            reason: reason.into(),
        }
    }
}
