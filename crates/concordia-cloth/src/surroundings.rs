//! What acts on a cloth from outside during one step (M8 8.9): the shapes it collides with, the
//! wind, pushes from force fields, and where it is seen from (simulation LOD). Sources fill it
//! through two small traits, so the solver knows nothing of Jolt or of 8.4's fields.

use concordia_core::math::Vec3;

use crate::{ClothError, Primitive};

/// Everything outside the cloth that acts on it this step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Surroundings {
    /// What it collides with, in world space (body proxies and nearby world shapes).
    pub colliders: Vec<Primitive>,
    /// The wind.
    pub wind: Wind,
    /// Pushes per vertex (empty: none; otherwise exactly one per vertex).
    pub pushes: Vec<Push>,
    /// Where the garment is seen from, for simulation LOD (none: always simulated).
    pub viewer: Option<Vec3>,
}

/// Moving air: each free vertex's velocity relaxes toward `velocity` at `drag` per second.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wind {
    /// The air's velocity (m/s).
    pub velocity: Vec3,
    /// How quickly cloth takes up the air's velocity (per second, 0 or more; 0: no wind).
    pub drag: f32,
}

/// A push on one vertex this step.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Push {
    /// A force (N), acting through every substep.
    pub force: Vec3,
    /// An impulse (N·s), applied once at the start of the step.
    pub impulse: Vec3,
}

/// Something cloth collides with, asked for what lies in a box each step.
pub trait ColliderSource {
    /// The primitives near the box from `min` to `max`, in a fixed order.
    fn colliders_near(&self, min: Vec3, max: Vec3) -> Result<Vec<Primitive>, ClothError>;
}

/// Something that pushes cloth, such as a force field.
pub trait ForceSource {
    /// The push on a vertex at world point `p`.
    fn push_at(&self, p: Vec3) -> Push;
}

/// The summed push of every source on each of `positions`.
pub fn pushes(sources: &[&dyn ForceSource], positions: &[Vec3]) -> Vec<Push> {
    positions
        .iter()
        .map(|&p| {
            sources.iter().fold(Push::default(), |sum, source| {
                let push = source.push_at(p);
                Push {
                    force: sum.force + push.force,
                    impulse: sum.impulse + push.impulse,
                }
            })
        })
        .collect()
}

impl Surroundings {
    /// Checks the wind, the viewer, and that there is no push or one per vertex of `vertices`.
    pub fn validate(&self, vertices: usize) -> Result<(), ClothError> {
        let bad = |what: String| Err(ClothError::Invalid(format!("surroundings: {what}")));
        let w = self.wind;
        if !(w.velocity.is_finite() && w.drag.is_finite() && w.drag >= 0.0) {
            return bad(format!(
                "the wind needs a finite velocity and a drag of 0 or more, got {w:?}"
            ));
        }
        if self.viewer.is_some_and(|v| !v.is_finite()) {
            return bad("the viewer must be finite".into());
        }
        if !self.pushes.is_empty() && self.pushes.len() != vertices {
            return bad(format!(
                "{} pushes for {vertices} vertices",
                self.pushes.len()
            ));
        }
        if let Some(v) = self
            .pushes
            .iter()
            .position(|p| !(p.force.is_finite() && p.impulse.is_finite()))
        {
            return bad(format!("vertex {v}'s push is not finite"));
        }
        Ok(())
    }

    /// How much of the gap to the wind's velocity a substep of `h` seconds closes (0 to 1).
    pub(crate) fn wind_blend(&self, h: f32) -> f32 {
        (self.wind.drag * h).min(1.0)
    }
}
