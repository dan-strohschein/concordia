//! `physics.mover`: built-in predicted character movement (M22 22.3b, ADR-0462). It turns the
//! owner's [`MoveInput`]s into `CharacterMotion` and `CharacterLaunch`. The physics step moves the
//! character on the server and standalone; a client never steps, so there this system moves it, in
//! the prediction pass. So exactly one of them moves a character in a tick.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_terra::{NetRunRole, System, SystemCtx, World, is_paused, system};

use crate::components::{CharacterLaunch, CharacterMotion, CharacterMover, CharacterState};
use crate::{MoveInput, PhysicsCharacters};

/// The mover's name.
pub const MOVER: &str = "physics.mover";

/// Seconds an input counts for when no newer one comes: enough to bridge a lost moment, and a
/// player who dropped out soon stands still.
pub const INPUT_SECONDS: f32 = 0.25;

/// What the mover, and the character move it makes on a client, write.
const WRITES: &[&str] = &[
    "Transform",
    "CharacterState",
    "CharacterMotion",
    "CharacterLaunch",
    "CharacterMover",
];

/// The mover over `characters`; it runs right before the physics step.
pub(crate) fn mover_system(characters: PhysicsCharacters) -> impl System {
    system(MOVER, move |world: &mut World, ctx: &SystemCtx<'_>| {
        if is_paused(world) {
            return;
        }
        for entity in movers(world, ctx.role) {
            steer(world, entity, ctx.dt);
            if ctx.role == NetRunRole::Client
                && let Err(e) = characters.move_character(world, entity, ctx.dt)
            {
                tracing::debug!(target: "concordia::physics", %entity, error = %e, "predicted character not moved");
            }
        }
    })
    .predicted(WRITES)
    .only_with::<CharacterMover>()
}

/// The entities to steer, in id order: on a client, only the predicted ones.
fn movers(world: &World, role: NetRunRole) -> Vec<EntityId> {
    let mut movers: Vec<EntityId> = world
        .entities_with::<CharacterMover>()
        .filter(|e| {
            role != NetRunRole::Client || world.get::<concordia_terra::Predicted>(*e).is_some()
        })
        .collect();
    movers.sort_unstable();
    movers
}

/// Sets how `entity` moves next from this tick's inputs. Without any it goes on as before for
/// [`INPUT_SECONDS`], then stands still; one never steered by inputs is left alone.
fn steer(world: &mut World, entity: EntityId, dt: f32) {
    let Some(mut mover) = world.get::<CharacterMover>(entity).copied() else {
        return;
    };
    match input_of(world, entity) {
        Some(input) => {
            mover.input_left = INPUT_SECONDS;
            set_motion(world, entity, wanted_velocity(&mover, input.direction));
            if input.jump && may_jump(world, entity, &mover) {
                let launch = CharacterLaunch {
                    speed: mover.jump_speed,
                };
                let _ = world.insert(entity, launch);
            }
        }
        None if mover.input_left > 0.0 => {
            mover.input_left = (mover.input_left - dt).max(0.0);
            if mover.input_left == 0.0 {
                set_motion(world, entity, Vec3::ZERO);
            }
        }
        None => return,
    }
    if let Some(now) = world.get_mut::<CharacterMover>(entity) {
        *now = mover;
    }
}

/// This tick's inputs on `entity` as one: the newest direction, and a jump if any asks for it.
/// One whose direction isn't finite doesn't count.
fn input_of(world: &World, entity: EntityId) -> Option<MoveInput> {
    let inputs = world.signals::<MoveInput>().iter();
    inputs
        .filter(|(id, input)| *id == entity && input.direction.is_finite())
        .map(|(_, input)| *input)
        .reduce(|before, now| MoveInput {
            jump: before.jump || now.jump,
            ..now
        })
}

/// The horizontal velocity `direction` asks for, never faster than `max_speed`.
fn wanted_velocity(mover: &CharacterMover, direction: Vec3) -> Vec3 {
    let flat = Vec3::new(direction.x, 0.0, direction.z);
    flat.clamp_length_max(1.0) * speed(mover.max_speed)
}

/// A speed setting, or 0 if it makes no sense.
fn speed(setting: f32) -> f32 {
    match setting.is_finite() && setting > 0.0 {
        true => setting,
        false => 0.0,
    }
}

fn may_jump(world: &World, entity: EntityId, mover: &CharacterMover) -> bool {
    let standing = world
        .get::<CharacterState>(entity)
        .is_some_and(|s| s.on_floor);
    standing && speed(mover.jump_speed) > 0.0
}

fn set_motion(world: &mut World, entity: EntityId, velocity: Vec3) {
    match world.get_mut::<CharacterMotion>(entity) {
        Some(motion) => motion.velocity = velocity,
        None => {
            let _ = world.insert(entity, CharacterMotion { velocity });
        }
    }
}
