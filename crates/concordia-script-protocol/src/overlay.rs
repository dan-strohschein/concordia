//! `MaterialOverlay` (M21 21.39, ADR-0454): a second material drawn over an entity's mesh, on
//! top of its own (Unreal 5.1's Overlay Material, Godot's `GeometryInstance3D.material_overlay`).
//! Shared with the guest SDK so scripts put one on and take it off (hit flashes, status effects).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::reference::AssetRef;

/// Draws the entity's mesh a second time with `material`, over the first draw (a blended
/// material shows the mesh through it). It casts no shadow and takes no decals; the entity's
/// `MaterialParams` feed it as they feed the mesh's own material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering")]
#[serde(deny_unknown_fields)]
pub struct MaterialOverlay {
    /// The overlay material.
    pub material: AssetRef,
}

impl MaterialOverlay {
    /// Overlays `material`.
    pub fn new(material: AssetRef) -> Self {
        Self { material }
    }
}
