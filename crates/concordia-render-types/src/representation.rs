//! How an entity is drawn by distance (M2 phase 2.4b.2, ADR-0076). Presentation-only.

use concordia_assets::MeshRenderer;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A [`Representation`]'s distances are out of order or not finite.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid Representation: {0}")]
pub struct RepresentationError(pub String);

/// How an entity is drawn by distance from the camera: in full, then `instanced`, then not at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", presentation, validate = Self::validate)]
#[serde(deny_unknown_fields)]
pub struct Representation {
    /// The cheaper mesh and material drawn from `instanced_from` (unskinned; it stands for every
    /// part of a character). None: drawn in full until hidden.
    #[serde(default)]
    pub instanced: Option<MeshRenderer>,
    /// Meters from the camera where the cheaper mesh takes over.
    pub instanced_from: f32,
    /// Meters from the camera where nothing is drawn (at least `instanced_from`).
    pub hidden_from: f32,
}

impl Representation {
    /// Checks the distances: finite, at least 0, `instanced_from ≤ hidden_from`.
    pub fn validate(&self) -> Result<(), RepresentationError> {
        let (a, b) = (self.instanced_from, self.hidden_from);
        if a.is_finite() && b.is_finite() && a >= 0.0 && a <= b {
            Ok(())
        } else {
            Err(RepresentationError(format!(
                "instanced_from {a} and hidden_from {b} must be finite, at least 0, and \
                 instanced_from ≤ hidden_from"
            )))
        }
    }
}
