//! What a rig may ask of the world around it (12.4b, R11): ray casts for `GroundProbe`.
//!
//! A frame without a world gets no hits. The `physics` feature adds [`PhysicsRigWorld`], an
//! adapter over the play session's `concordia_physics::PhysicsQueries`.

use concordia_core::math::Vec3;

#[cfg(feature = "physics")]
mod physics;

#[cfg(feature = "physics")]
pub use physics::PhysicsRigWorld;

/// Where a ray hit, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// The point hit.
    pub position: Vec3,
    /// The surface normal there (unit length).
    pub normal: Vec3,
    /// How far along the ray, in metres.
    pub distance: f32,
}

/// The world a rig probes: ray casts in world space. Implementations must not allocate.
pub trait RigWorld: Send + Sync {
    /// The nearest hit along `dir` (unit length) from `from` within `max_distance` metres.
    fn raycast(&self, from: Vec3, dir: Vec3, max_distance: f32) -> Option<Hit>;
}
