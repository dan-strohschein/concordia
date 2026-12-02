//! `RigWorld` over the play session's physics queries (R11).

use concordia_core::math::{Ray, Vec3};
use concordia_physics::{LayerMask, PhysicsQueries};

use super::{Hit, RigWorld};

/// Ray casts through `PhysicsQueries` (bodies as of the last physics step), on chosen layers.
#[derive(Debug, Clone)]
pub struct PhysicsRigWorld {
    queries: PhysicsQueries,
    layers: LayerMask,
}

impl PhysicsRigWorld {
    /// Casts against every layer.
    pub fn new(queries: PhysicsQueries) -> Self {
        Self {
            queries,
            layers: LayerMask::ALL,
        }
    }

    /// Casts against `layers` only.
    pub fn with_layers(mut self, layers: LayerMask) -> Self {
        self.layers = layers;
        self
    }
}

impl RigWorld for PhysicsRigWorld {
    fn raycast(&self, from: Vec3, dir: Vec3, max_distance: f32) -> Option<Hit> {
        let ray = Ray::new(from, dir).ok()?;
        let hit = self.queries.raycast(&ray, max_distance, self.layers)?;
        Some(Hit {
            position: hit.point,
            normal: hit.normal,
            distance: hit.distance,
        })
    }
}
