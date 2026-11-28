//! `.garment.ron`: the garment, the source of truth (the simulation mesh is derived data).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{ClothError, Maps, TetherMode};

/// A garment's file extension.
pub const EXTENSION: &str = ".garment.ron";

/// How a render mesh is worn as cloth: written by `cloth.create`, tuned by painting its maps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Garment {
    /// The skinned render mesh ("asset:<id>#mesh/…").
    pub source: String,
    /// How coarse the simulation mesh is.
    pub simulation: SimSpec,
    /// Per-vertex maps over the simulation mesh.
    pub maps: Maps,
    /// How tethers measure distance to their anchor.
    pub tethers: TetherMode,
    /// How it is solved (8.8; defaults when absent).
    #[serde(default)]
    pub solver: crate::SolverSettings,
}

/// The simulation mesh: the render mesh welded, then simplified.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SimSpec {
    /// Target triangle count (at least 1).
    pub triangles: u32,
    /// The most the surface may move, relative to the mesh's extent (0 to 1).
    pub max_error: f32,
}

impl Garment {
    /// Checks the settings and that every map fits a simulation mesh of `vertices`.
    pub fn validate(&self, vertices: usize) -> Result<(), ClothError> {
        if self.simulation.triangles == 0 {
            return Err(ClothError::Invalid(
                "simulation.triangles must be at least 1".into(),
            ));
        }
        let e = self.simulation.max_error;
        if !(e.is_finite() && (0.0..=1.0).contains(&e)) {
            return Err(ClothError::Invalid(
                "simulation.max_error must be from 0 to 1".into(),
            ));
        }
        self.solver.validate()?;
        self.maps.check(vertices)
    }
}
