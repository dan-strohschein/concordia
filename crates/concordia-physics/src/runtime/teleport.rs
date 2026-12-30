//! Teleports (M21 21.43; Unreal's `SetActorLocation(.., bTeleport)` / `TeleportTo`, Godot's
//! `global_position = …` on a body). The step writes dynamic bodies' and characters' `Transform`
//! from Jolt, so a `Transform` that differs from Jolt's pose at the next step was changed from
//! outside (the Engine API, a script) and moves the body there at once. Velocity is kept
//! (`ETeleportType::TeleportPhysics`) unless a [`Teleport`] asks to reset it; a kinematic body
//! sweeps to its `Transform` unless a [`Teleport`] is present.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_scene::builtin::{Parent, Transform, Velocity};
use concordia_script_protocol::body::Teleport;
use concordia_terra::World;

use super::{PhysicsRuntime, Source, SyncFor, world_pose};
use crate::components::BodyKind;
use crate::jolt::{BodyId, JoltCharacter};

impl PhysicsRuntime {
    /// Keeps an existing body on its entity's `Transform`: teleports a dynamic body moved from
    /// outside the step, and teleports or sweeps a kinematic one.
    pub(super) fn follow(
        &mut self,
        world: &World,
        entity: EntityId,
        id: BodyId,
        source: &Source,
        t: &Transform,
        sync: SyncFor,
    ) {
        let dt = match sync {
            SyncFor::Snapshot => return,
            SyncFor::Follow(dt) => {
                let velocity = world.get::<Velocity>(entity).copied().unwrap_or_default();
                return self.follow_replica(id, source.body.kind, t, velocity, dt);
            }
            SyncFor::Step(dt) => dt,
        };
        let teleport = sync.teleport(world, entity);
        match source.body.kind {
            BodyKind::Dynamic => {
                let moved = self
                    .jolt
                    .state(id)
                    .is_some_and(|s| s.position != t.translation || s.rotation != t.rotation);
                if moved || teleport.is_some() {
                    let reset = teleport.is_some_and(|t| t.reset_velocity);
                    self.jolt.teleport(id, t.translation, t.rotation, reset);
                }
            }
            // A teleported kinematic body stands still at its target until it is moved again.
            BodyKind::Kinematic if teleport.is_some() => {
                self.jolt.teleport(id, t.translation, t.rotation, true);
            }
            BodyKind::Kinematic => self.jolt.move_kinematic(id, t.translation, t.rotation, dt),
            BodyKind::Static => {}
        }
    }

    /// Puts a body at its replicated pose without a step (M22 22.3-pre-b), with the velocity the
    /// server's body has there: a dynamic one's `Velocity`, a kinematic one's sweep to the pose.
    fn follow_replica(
        &mut self,
        id: BodyId,
        kind: BodyKind,
        t: &Transform,
        velocity: Velocity,
        dt: f32,
    ) {
        let Some(now) = self.jolt.state(id) else {
            return;
        };
        let moved = now.position != t.translation || now.rotation != t.rotation;
        let moving = now.linear != Vec3::ZERO || now.angular != Vec3::ZERO;
        if kind == BodyKind::Kinematic && (moved || moving) {
            self.jolt.move_kinematic(id, t.translation, t.rotation, dt);
        }
        if kind != BodyKind::Static && moved {
            self.jolt.teleport(id, t.translation, t.rotation, false);
            self.unsettled += 1;
        }
        if kind == BodyKind::Dynamic
            && (now.linear != velocity.linear || now.angular != velocity.angular)
        {
            self.jolt
                .set_velocity(id, velocity.linear, velocity.angular);
        }
    }

    /// Puts static and kinematic bodies under a parent where the step's write-back left their
    /// parent (M21 21.97): a child of a dynamic body or a character is in place on the same step,
    /// as Unreal's attached components and Godot's `sync_to_physics` bodies are. Velocity is kept.
    pub(super) fn carry_attached(&mut self, world: &World) {
        let carried: Vec<(BodyId, Transform)> = self
            .bodies
            .iter()
            .filter(|(entity, t)| {
                t.source.body.kind != BodyKind::Dynamic && world.get::<Parent>(**entity).is_some()
            })
            .filter_map(|(entity, t)| Some((t.id, world_pose(world, *entity)?)))
            .filter(|(id, pose)| {
                self.jolt.state(*id).is_some_and(|s| {
                    s.position.distance_squared(pose.translation) > 1e-12
                        || s.rotation.dot(pose.rotation).abs() < 1.0 - 1e-7
                })
            })
            .collect();
        for (id, pose) in carried {
            self.jolt
                .teleport(id, pose.translation, pose.rotation, false);
        }
    }
}

/// Teleports a character whose `Transform` was moved from outside the step (or that carries a
/// [`Teleport`]).
pub(super) fn character(character: &mut JoltCharacter, at: Vec3, teleport: Option<Teleport>) {
    if character.position() != at || teleport.is_some() {
        character.teleport(at, teleport.is_some_and(|t| t.reset_velocity));
    }
}
