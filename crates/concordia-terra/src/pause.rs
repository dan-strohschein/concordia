//! Game pause (M21 21.27): while [`GamePause`] is set, simulation processors (every phase but
//! `Presentation`) skip each entity not tagged to tick while paused, a whole archetype at a time,
//! as Unreal's paused world skips actors without `bTickEvenWhenPaused`. The tags are derived from
//! the authored pause mode and the hierarchy by `concordia-scene` (Godot's `process_mode`).
//! Concepts from Unreal's and Godot's public docs only.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::processor::Phase;
use crate::world::World;

/// Whether the game is paused (Unreal's `SetGamePaused`, Godot's `SceneTree.paused`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GamePause {
    /// Paused: only entities that tick while paused are simulated.
    pub paused: bool,
}

/// Derived: the entity ticks even while paused (`bTickEvenWhenPaused`, `PROCESS_MODE_ALWAYS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core")]
#[serde(deny_unknown_fields)]
pub struct TicksWhenPaused {}

/// Derived: the entity ticks only while paused (Godot's `PROCESS_MODE_WHEN_PAUSED`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core")]
#[serde(deny_unknown_fields)]
pub struct TicksOnlyWhenPaused {}

/// Derived: the entity's ticks are off, paused or not, while it stays visible and its physics
/// bodies and sounds carry on (M21 21.48; Unreal's `SetActorTickEnabled(false)`, Godot's
/// `PROCESS_MODE_DISABLED`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core")]
#[serde(deny_unknown_fields)]
pub struct TicksNever {}

/// Whether `world`'s game is paused.
pub fn is_paused(world: &World) -> bool {
    world.resource::<GamePause>().is_some_and(|p| p.paused)
}

/// Whether entity `id` ticks now (for exclusive systems, which see every entity).
pub fn ticks_now(world: &World, id: EntityId) -> bool {
    ticks(
        is_paused(world),
        world.get::<TicksWhenPaused>(id).is_some(),
        world.get::<TicksOnlyWhenPaused>(id).is_some(),
    ) && world.get::<TicksNever>(id).is_none()
}

/// Whether an entity with these tags (and no `TicksNever`) ticks while the game is (or isn't)
/// `paused`.
pub(crate) fn ticks(paused: bool, always: bool, only_paused: bool) -> bool {
    always || (only_paused == paused)
}

/// Whether pausing applies to processors in `phase` (presentation keeps running).
pub(crate) fn pausable(phase: Phase) -> bool {
    phase != Phase::Presentation
}
