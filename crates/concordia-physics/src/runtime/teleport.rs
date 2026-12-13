//! Teleports (M21 21.43; Unreal's `SetActorLocation(.., bTeleport)` / `TeleportTo`, Godot's
//! `global_position = …` on a body). The step writes dynamic bodies' and characters' `Transform`
//! from Jolt, so a `Transform` that differs from Jolt's pose at the next step was changed from
//! outside (the Engine API, a script) and moves the body there at once. Velocity is kept
//! (`ETeleportType::TeleportPhysics`) unless a [`Teleport`] asks to reset it; a kinematic body
//! sweeps to its `Transform` unless a [`Teleport`] is present.

use concordia_core::math::Vec3;
use concordia_scene::builtin::Transform;
use concordia_script_protocol::body::Teleport;

use super::{PhysicsRuntime, Source};
use crate::components::BodyKind;
use crate::jolt::{BodyId, JoltCharacter};

impl PhysicsRuntime {
    /// Keeps an existing body on its entity's `Transform`: teleports a dynamic body moved from
    /// outside the step, and teleports or sweeps a kinematic one.
    pub(super) fn follow(
        &mut self,
        id: BodyId,
        source: &Source,
        t: &Transform,
        teleport: Option<Teleport>,
        dt: Option<f32>,
    ) {
        let Some(dt) = dt else {
            return;
        };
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
}

/// Teleports a character whose `Transform` was moved from outside the step (or that carries a
/// [`Teleport`]).
pub(super) fn character(character: &mut JoltCharacter, at: Vec3, teleport: Option<Teleport>) {
    if character.position() != at || teleport.is_some() {
        character.teleport(at, teleport.is_some_and(|t| t.reset_velocity));
    }
}
