//! What a garment draws (M8 8.10a): `ClothRenderer`, the presentation-only component cloth keeps
//! each tick, and the static `ClothBinding` it carries. Simulation never reads either.

use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{AssetError, Embedding, MeshRenderer};

/// A simulation mesh and a render mesh's place on it: what never changes for a garment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClothBinding {
    key: String,
    triangles: Vec<u32>,
    vertices: u32,
    embedding: Embedding,
}

impl ClothBinding {
    /// A binding named `key` (the garment's derived-data key) of a simulation mesh of `vertices`
    /// vertices and `triangles`, with the render mesh on it by `embedding`.
    pub fn new(
        key: String,
        triangles: Vec<u32>,
        vertices: u32,
        embedding: Embedding,
    ) -> Result<Self, AssetError> {
        let bad = |what: String| Err(AssetError::Decode(format!("cloth binding: {what}")));
        if key.is_empty() {
            return bad("needs a key".into());
        }
        if triangles.is_empty() || !triangles.len().is_multiple_of(3) {
            return bad("needs a whole number of triangles".into());
        }
        if let Some(i) = triangles.iter().find(|&&i| i >= vertices) {
            return bad(format!("vertex {i} of {vertices}"));
        }
        let count = (triangles.len() / 3) as u32;
        if let Some(v) = embedding.0.iter().position(|e| {
            e.triangle >= count
                || !(e.weights.iter().all(|w| w.is_finite()) && e.offset.is_finite())
        }) {
            return bad(format!(
                "render vertex {v} is not on one of the {count} triangles"
            ));
        }
        Ok(Self {
            key,
            triangles,
            vertices,
            embedding,
        })
    }

    /// Its name (the same data has the same name).
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The simulation mesh's triangles.
    pub fn triangles(&self) -> &[u32] {
        &self.triangles
    }

    /// The simulation mesh's vertex count.
    pub fn vertices(&self) -> u32 {
        self.vertices
    }

    /// Where each render vertex sits.
    pub fn embedding(&self) -> &Embedding {
        &self.embedding
    }
}

/// Draws a garment's render mesh where its cloth is, instead of the entity's skinned
/// `MeshRenderer` (M8 8.10a). Kept by `[cloth]` in play; presentation-only, never hashed.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", presentation, default)]
#[serde(deny_unknown_fields)]
pub struct ClothRenderer {
    /// The garment's render mesh and its material.
    pub mesh: MeshRenderer,
    /// The entity whose space `positions` are in (the wearer whose pose the garment follows).
    pub space: Option<EntityId>,
    /// The simulation vertices this tick.
    pub positions: Vec<Vec3>,
    /// The simulation mesh and the render mesh's place on it (shared, not serialized).
    #[serde(skip)]
    pub binding: Arc<ClothBinding>,
}

impl ClothRenderer {
    /// It can be drawn: a binding and one position per simulation vertex, all finite.
    pub fn drawable(&self) -> bool {
        !self.binding.triangles.is_empty()
            && self.positions.len() == self.binding.vertices as usize
            && self.positions.iter().all(|p| p.is_finite())
    }
}
