//! Characters: syncing, and one character's move, saved state and write-back. The step and a
//! client's prediction (M22 22.3-pre-b, ADR-0462) run the same code.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_scene::builtin::Transform;
use concordia_script_protocol::body::Teleport;
use concordia_terra::World;
use jolt_sys as j;

use super::{PhysicsRuntime, SyncFor, in_physics, raw_groups, teleport};
use crate::components::{
    CharacterController, CharacterLaunch, CharacterMotion, CharacterState, GroundState,
};
use crate::error::PhysicsError;
use crate::jolt::{CharacterContacts, JoltCharacter};

/// What one character's next move depends on besides its components
/// ([`PhysicsRuntime::save_character`]); it fits only the play session it was saved in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedCharacter {
    entity: EntityId,
    state: Vec<u8>,
}

impl SavedCharacter {
    /// The character it was saved from.
    pub fn entity(&self) -> EntityId {
        self.entity
    }
}

impl PhysicsRuntime {
    /// Moves one character by `dt` seconds as the step does: takes its `CharacterLaunch` and
    /// `Teleport`, moves it by its `CharacterMotion`, and writes its `Transform` and
    /// `CharacterState`. A `Transform` changed since its last move teleports it there first.
    /// Dynamic bodies it pushes gain velocity but don't move until a step.
    pub fn move_character(
        &mut self,
        world: &mut World,
        entity: EntityId,
        dt: f32,
    ) -> Result<(), PhysicsError> {
        if !(dt.is_finite() && dt > 0.0) {
            return Err(PhysicsError::Invalid(format!(
                "a move needs a positive number of seconds, got {dt}"
            )));
        }
        let (at, controller) = wanted(world, entity).ok_or_else(|| no_character(entity))?;
        let teleport = world.get::<Teleport>(entity).copied();
        self.sync_character(entity, at, &controller, teleport)
            .map_err(PhysicsError::Invalid)?;
        self.take_character_requests(world, entity);
        self.advance_character(world, entity, dt);
        self.write_character(world, entity);
        self.carry_attached(world);
        Ok(())
    }

    /// One character's simulation state, to [restore](Self::restore_character) later: position,
    /// velocity, ground and contacts, and whether it is rising from a launch. Its components
    /// aren't in it; keep them beside it.
    pub fn save_character(&self, entity: EntityId) -> Result<SavedCharacter, PhysicsError> {
        let character = self
            .characters
            .get(&entity)
            .ok_or_else(|| no_character(entity))?;
        Ok(SavedCharacter {
            entity,
            state: character.save(),
        })
    }

    /// Puts a character back to a [saved](Self::save_character) state. Restore its components
    /// too: a `Transform` that disagrees teleports it at its next move.
    pub fn restore_character(&mut self, saved: &SavedCharacter) -> Result<(), PhysicsError> {
        let character = self
            .characters
            .get_mut(&saved.entity)
            .ok_or_else(|| no_character(saved.entity))?;
        match character.restore(&saved.state) {
            true => Ok(()),
            false => Err(PhysicsError::Restore),
        }
    }

    /// Puts a character where its `Transform` and `CharacterState` say another simulation of it
    /// is (the server's, M22 22.3a): position, velocity and ground. Its next move goes on from there.
    pub fn correct_character(
        &mut self,
        world: &World,
        entity: EntityId,
    ) -> Result<(), PhysicsError> {
        let (at, controller) = wanted(world, entity).ok_or_else(|| no_character(entity))?;
        let state = world
            .get::<CharacterState>(entity)
            .copied()
            .unwrap_or_default();
        self.sync_character(entity, at, &controller, None)
            .map_err(PhysicsError::Invalid)?;
        let character = self
            .characters
            .get_mut(&entity)
            .ok_or_else(|| no_character(entity))?;
        match character.correct(&mut self.jolt, at, state.velocity, state.on_floor) {
            true => Ok(()),
            false => Err(PhysicsError::Invalid(format!(
                "{entity} can't move on from {at} at {}",
                state.velocity
            ))),
        }
    }

    /// Creates, teleports and removes characters to match the world.
    pub(super) fn sync_characters(
        &mut self,
        world: &World,
        sync: SyncFor,
    ) -> Vec<(EntityId, String)> {
        let wanted: BTreeMap<EntityId, (Vec3, CharacterController)> = world
            .sorted_with::<CharacterController>()
            .into_iter()
            .filter_map(|id| Some((id, wanted(world, id)?)))
            .collect();
        self.characters.retain(|id, _| wanted.contains_key(id));
        self.character_users.retain(|id, _| wanted.contains_key(id));
        let mut rejected = Vec::new();
        for (entity, (at, controller)) in wanted {
            let teleport = sync.teleport(world, entity);
            if let Err(reason) = self.sync_character(entity, at, &controller, teleport) {
                rejected.push((entity, reason));
            }
        }
        rejected
    }

    /// Creates `entity`'s character, or teleports it if it isn't `at` where it should be.
    pub(super) fn sync_character(
        &mut self,
        entity: EntityId,
        at: Vec3,
        controller: &CharacterController,
        teleport: Option<Teleport>,
    ) -> Result<(), String> {
        if let Some(character) = self.characters.get_mut(&entity) {
            teleport::character(character, at, teleport);
            return Ok(());
        }
        let character = self
            .create_character(entity, at, controller)
            .ok_or_else(|| format!("invalid character controller {controller:?}"))?;
        self.characters.insert(entity, character);
        Ok(())
    }

    /// A Jolt character whose inner body (seen only by sensors) reports contacts as `entity`.
    fn create_character(
        &mut self,
        entity: EntityId,
        at: Vec3,
        c: &CharacterController,
    ) -> Option<JoltCharacter> {
        let desc = j::CjCharacterDesc {
            height: c.height,
            radius: c.radius,
            max_slope_radians: c.max_slope_deg.to_radians(),
            step_height: c.step_height,
            position: at.to_array(),
            layer: c.layer.index()?,
            user: self.next_user,
            groups: raw_groups(c.groups),
        };
        let character = self.jolt.character(&desc)?;
        self.users.insert(self.next_user, entity);
        self.character_users.insert(entity, self.next_user);
        self.next_user += 1;
        Some(character)
    }

    /// Takes `entity`'s one-shot `CharacterLaunch` (kept for its next move) and `Teleport`.
    pub(super) fn take_character_requests(&mut self, world: &mut World, entity: EntityId) {
        if let Some(launch) = world.get::<CharacterLaunch>(entity).copied() {
            if self.characters.contains_key(&entity)
                && launch.speed.is_finite()
                && launch.speed > 0.0
            {
                self.launches.insert(entity, launch.speed);
            }
            let _ = world.remove::<CharacterLaunch>(entity);
        }
        if world.get::<Teleport>(entity).is_some() {
            let _ = world.remove::<Teleport>(entity);
        }
    }

    /// Moves every character, in entity order.
    pub(super) fn move_characters(&mut self, world: &World, dt: f32) {
        let entities: Vec<EntityId> = self.characters.keys().copied().collect();
        for entity in entities {
            self.advance_character(world, entity, dt);
        }
    }

    /// One character's move in Jolt, by its motion and its taken launch.
    fn advance_character(&mut self, world: &World, entity: EntityId, dt: f32) {
        let launch = self.launches.remove(&entity).unwrap_or(0.0);
        let Some(character) = self.characters.get_mut(&entity) else {
            return;
        };
        let motion = world
            .get::<CharacterMotion>(entity)
            .copied()
            .unwrap_or_default();
        self.jolt
            .move_character(character, motion.velocity, launch, dt);
    }

    /// Writes a character's `Transform` and `CharacterState` from Jolt.
    pub(super) fn write_character(&self, world: &mut World, entity: EntityId) {
        let Some(character) = self.characters.get(&entity) else {
            return;
        };
        let offset = world
            .get::<CharacterController>(entity)
            .map_or(Vec3::ZERO, |c| c.offset);
        if let Some(t) = world.get_mut::<Transform>(entity) {
            t.translation = character.position() - t.rotation * offset;
        }
        let state = self.character_state(character.contacts());
        match world.get_mut::<CharacterState>(entity) {
            Some(s) => *s = state,
            None => {
                let _ = world.insert(entity, state);
            }
        }
    }

    /// The shim's contact state as a [`CharacterState`].
    fn character_state(&self, c: CharacterContacts) -> CharacterState {
        let ground = match c.ground {
            j::CjGround_CJ_GROUND_ON_GROUND => GroundState::OnGround,
            j::CjGround_CJ_GROUND_ON_STEEP => GroundState::OnSteepGround,
            j::CjGround_CJ_GROUND_NOT_SUPPORTED => GroundState::NotSupported,
            _ => GroundState::InAir,
        };
        let floor = (ground != GroundState::InAir)
            .then(|| self.users.get(&c.ground_user).copied())
            .flatten();
        CharacterState {
            ground,
            on_floor: ground == GroundState::OnGround,
            floor_normal: c.ground_normal,
            floor,
            on_wall: c.wall_normal.is_some(),
            wall_normal: c.wall_normal.unwrap_or(Vec3::ZERO),
            on_ceiling: c.on_ceiling,
            velocity: c.velocity,
        }
    }
}

/// Where `id`'s character's feet belong and its controller, if it should have a character.
fn wanted(world: &World, id: EntityId) -> Option<(Vec3, CharacterController)> {
    if !in_physics(world, id) {
        return None;
    }
    let t = world.get::<Transform>(id)?;
    let c = world.get::<CharacterController>(id)?;
    Some((t.translation + t.rotation * c.offset, c.clone()))
}

fn no_character(entity: EntityId) -> PhysicsError {
    PhysicsError::Invalid(format!("{entity} has no character in the physics world"))
}
