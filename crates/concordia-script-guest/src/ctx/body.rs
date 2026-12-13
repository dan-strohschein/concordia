//! Pushing rigid bodies and ignoring actors (M21 21.37): Unreal's `AddImpulse`, `AddImpulseAtLocation`,
//! `AddAngularImpulseInRadians`, `AddForce`, `AddForceAtLocation`, `AddTorqueInRadians` and
//! `IgnoreActorWhenMoving`; Godot's `apply_central_impulse`, `apply_impulse`,
//! `apply_torque_impulse`, `apply_central_force`, `apply_force`, `apply_torque` and
//! `add_collision_exception_with` / `remove_collision_exception_with`. The physics step applies
//! them in the order they were made, so impulses add up.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_script_protocol::{Command, Target};

use crate::physics::{Collider, RigidBody};
use concordia_script_protocol::body::BodyOp;

use super::RunCtx;

impl RunCtx<'_> {
    /// Gives `target` static collision (Godot's `StaticBody3D` with a `CollisionShape3D` made in
    /// code; Unreal's procedural mesh with complex-as-simple collision): a static `RigidBody`
    /// and `collider`. Call again with a new collider to update it; the body is rebuilt.
    pub fn set_static_collision(
        &mut self,
        target: impl Into<Target>,
        collider: &Collider,
    ) -> Result<(), String> {
        let target = target.into();
        self.insert(target, &RigidBody::fixed())?;
        self.insert(target, collider)
    }

    /// Adds an impulse (N·s) at a dynamic body's centre of mass.
    pub fn add_impulse(&mut self, body: EntityId, impulse: Vec3) -> Result<(), String> {
        self.body(BodyOp::Impulse {
            entity: body,
            linear: impulse,
            angular: Vec3::ZERO,
        })
    }

    /// Adds an impulse at `offset` from the body's origin, in world axes (Godot's `apply_impulse`):
    /// the linear impulse plus the angular impulse `offset × impulse`.
    pub fn add_impulse_at(
        &mut self,
        body: EntityId,
        impulse: Vec3,
        offset: Vec3,
    ) -> Result<(), String> {
        self.body(BodyOp::Impulse {
            entity: body,
            linear: impulse,
            angular: offset.cross(impulse),
        })
    }

    /// Adds an angular impulse (N·m·s).
    pub fn add_angular_impulse(&mut self, body: EntityId, impulse: Vec3) -> Result<(), String> {
        self.body(BodyOp::Impulse {
            entity: body,
            linear: Vec3::ZERO,
            angular: impulse,
        })
    }

    /// Adds a force (N) at the centre of mass for the next physics step.
    pub fn add_force(&mut self, body: EntityId, force: Vec3) -> Result<(), String> {
        self.body(BodyOp::Force {
            entity: body,
            force,
            torque: Vec3::ZERO,
        })
    }

    /// Adds a force at `offset` from the body's origin for the next step (Godot's `apply_force`).
    pub fn add_force_at(
        &mut self,
        body: EntityId,
        force: Vec3,
        offset: Vec3,
    ) -> Result<(), String> {
        self.body(BodyOp::Force {
            entity: body,
            force,
            torque: offset.cross(force),
        })
    }

    /// Adds a torque (N·m) for the next step.
    pub fn add_torque(&mut self, body: EntityId, torque: Vec3) -> Result<(), String> {
        self.body(BodyOp::Force {
            entity: body,
            force: Vec3::ZERO,
            torque,
        })
    }

    /// Makes `body` ignore (or stop ignoring) `other`'s body in contacts, both ways.
    pub fn ignore_when_moving(
        &mut self,
        body: EntityId,
        other: EntityId,
        ignore: bool,
    ) -> Result<(), String> {
        self.body(BodyOp::Ignore {
            entity: body,
            other,
            ignore,
        })
    }

    fn body(&mut self, op: BodyOp) -> Result<(), String> {
        op.check()?;
        self.out.commands.push(Command::Body(op));
        Ok(())
    }
}
