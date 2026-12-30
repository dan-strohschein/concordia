//! Pushing rigid bodies and ignoring other actors from scripts (M21 21.37): Unreal's
//! `UPrimitiveComponent::AddImpulse` / `AddAngularImpulse` / `AddForce` / `AddTorque` and
//! `IgnoreActorWhenMoving`; Godot's `apply_impulse`, `apply_central_impulse`, `apply_force`,
//! `apply_torque_impulse` and `add_collision_exception_with`. A script records a
//! `Command::Body`; the host queues it at the end of the phase in plan order ([`BodyQueue`]) and
//! the physics step applies the queue, in order, before it steps, so impulses add up and a replay
//! applies the same ones.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The most samples a collision height field has along a side (M21 21.41).
pub const HEIGHT_FIELD_MAX: u32 = 4096;

/// The most entities one body ignores.
pub const MAX_EXCEPTIONS: usize = 256;

/// A change to a body.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum BodyOp {
    /// Adds an impulse at the centre of mass (N·s) and an angular impulse (N·m·s) to a dynamic
    /// body (`AddImpulse`, `AddAngularImpulseInRadians`).
    Impulse {
        /// The body's entity.
        entity: EntityId,
        /// Linear impulse.
        linear: Vec3,
        /// Angular impulse.
        angular: Vec3,
    },
    /// Adds a force (N) and a torque (N·m) for the next physics step (`AddForce`, `AddTorque`):
    /// the step applies them as `force × dt`.
    Force {
        /// The body's entity.
        entity: EntityId,
        /// Force.
        force: Vec3,
        /// Torque.
        torque: Vec3,
    },
    /// Makes a body ignore (or stop ignoring) another entity's body in contacts
    /// (`IgnoreActorWhenMoving`): kept in the body's [`CollisionExceptions`].
    Ignore {
        /// The body's entity.
        entity: EntityId,
        /// The entity to ignore.
        other: EntityId,
        /// Ignore (or stop).
        ignore: bool,
    },
}

impl BodyOp {
    /// The body it changes.
    pub fn entity(&self) -> EntityId {
        match *self {
            Self::Impulse { entity, .. }
            | Self::Force { entity, .. }
            | Self::Ignore { entity, .. } => entity,
        }
    }

    /// Checks the arguments: finite vectors, and never ignoring itself.
    pub fn check(&self) -> Result<(), String> {
        let finite = |name: &str, v: Vec3| match v.is_finite() {
            true => Ok(()),
            false => Err(format!("{name} must be finite, got {v:?}")),
        };
        match *self {
            Self::Impulse {
                linear, angular, ..
            } => finite("impulse", linear).and(finite("angular impulse", angular)),
            Self::Force { force, torque, .. } => {
                finite("force", force).and(finite("torque", torque))
            }
            Self::Ignore { entity, other, .. } if entity == other => {
                Err(format!("a body can't ignore itself ({entity})"))
            }
            Self::Ignore { .. } => Ok(()),
        }
    }
}

/// The play world's queued body changes, in the order they were made (a resource the physics
/// step drains).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BodyQueue(pub Vec<BodyOp>);

/// Teleports a physics-driven entity to its `Transform` at the next physics step, then is removed
/// (M21 21.43; Unreal's `SetActorLocation(.., bTeleport)` / `TeleportTo`, Godot's
/// `global_position = …` on a body). Dynamic bodies and characters already teleport whenever
/// their `Transform` is changed from outside the step; this one-shot also teleports a kinematic
/// body (which otherwise sweeps to its `Transform`) and can drop the velocity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct Teleport {
    /// Zero the linear and angular velocity (Unreal's `ETeleportType::ResetPhysics`); otherwise
    /// it is kept (`TeleportPhysics`).
    pub reset_velocity: bool,
}

/// The input of built-in predicted movement (M22 22.3b): how a `CharacterMover`'s owner wants to
/// move now. Raise it on the character every tick; it says a state, not a distance, so repeating
/// it or sending more of them moves nobody faster. The newest one of a tick counts.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server, predicted), category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct MoveInput {
    /// Where to, in world axes: y is ignored, length 1 (the most that counts) is full speed.
    pub direction: Vec3,
    /// Jump, if standing on walkable ground.
    pub jump: bool,
}

/// The entities whose bodies this body never touches (Unreal's `MoveIgnoreActors`, Godot's
/// collision exceptions), in either direction. Sorted and unique.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CollisionExceptions {
    /// The ignored entities.
    pub ignore: Vec<EntityId>,
}

impl CollisionExceptions {
    /// Adds or removes `other`; returns whether it changed.
    pub fn set(&mut self, other: EntityId, ignore: bool) -> Result<bool, String> {
        match (self.ignore.binary_search(&other), ignore) {
            (Ok(_), true) | (Err(_), false) => Ok(false),
            (Err(at), true) if self.ignore.len() < MAX_EXCEPTIONS => {
                self.ignore.insert(at, other);
                Ok(true)
            }
            (Err(_), true) => Err(format!("a body ignores at most {MAX_EXCEPTIONS} entities")),
            (Ok(at), false) => {
                self.ignore.remove(at);
                Ok(true)
            }
        }
    }

    /// Whether `other` is ignored.
    pub fn ignores(&self, other: EntityId) -> bool {
        self.ignore.binary_search(&other).is_ok()
    }

    /// Checks the list: at most [`MAX_EXCEPTIONS`], sorted and unique.
    pub fn check(&self) -> Result<(), String> {
        if self.ignore.len() > MAX_EXCEPTIONS {
            return Err(format!("ignore: at most {MAX_EXCEPTIONS} entities"));
        }
        match self.ignore.windows(2).all(|w| w[0] < w[1]) {
            true => Ok(()),
            false => Err("ignore: entities must be sorted and unique".into()),
        }
    }
}

/// Signal: the physics step put this dynamic body to sleep or woke it (M21 21.91, ADR-0526;
/// Unreal's `OnComponentSleep` / `OnComponentWake`, Godot's `sleeping_state_changed`). Raised
/// only on a change the simulation made; delivered the tick after the step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Physics")]
#[serde(deny_unknown_fields)]
pub struct SleepChanged {
    /// It is asleep now (Godot's `sleeping`).
    pub sleeping: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The n-th of four ascending ids.
    fn id(n: usize) -> EntityId {
        use concordia_core::id::{DeterministicIdGen, IdSource};
        let mut source = DeterministicIdGen::new(7);
        let mut ids: Vec<EntityId> = (0..4).map(|_| source.next_id().unwrap()).collect();
        ids.sort();
        ids[n]
    }

    #[test]
    fn checks_refuse_bad_values() {
        let nan = Vec3::new(f32::NAN, 0.0, 0.0);
        let e = id(1);
        assert!(
            BodyOp::Impulse {
                entity: e,
                linear: nan,
                angular: Vec3::ZERO
            }
            .check()
            .is_err()
        );
        assert!(
            BodyOp::Force {
                entity: e,
                force: Vec3::X,
                torque: nan
            }
            .check()
            .is_err()
        );
        assert!(
            BodyOp::Ignore {
                entity: e,
                other: e,
                ignore: true
            }
            .check()
            .is_err()
        );
        assert!(
            BodyOp::Ignore {
                entity: e,
                other: id(2),
                ignore: true
            }
            .check()
            .is_ok()
        );
    }

    #[test]
    fn exceptions_stay_sorted_and_unique() {
        let mut x = CollisionExceptions::default();
        assert_eq!(x.set(id(3), true), Ok(true));
        assert_eq!(x.set(id(1), true), Ok(true));
        assert_eq!(x.set(id(3), true), Ok(false));
        assert_eq!(x.ignore, vec![id(1), id(3)]);
        assert!(x.ignores(id(3)) && x.check().is_ok());
        assert_eq!(x.set(id(1), false), Ok(true));
        assert_eq!(x.set(id(1), false), Ok(false));
        assert_eq!(x.ignore, vec![id(3)]);
        let unsorted = CollisionExceptions {
            ignore: vec![id(3), id(1)],
        };
        assert!(unsorted.check().is_err());
    }
}
