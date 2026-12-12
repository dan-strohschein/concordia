//! Pause modes through the hierarchy (M21 21.27): the nearest `PauseMode` on an entity or its
//! ancestors decides whether it ticks while the game is paused, as Godot's inherited
//! `process_mode` does; Unreal's `bTickEvenWhenPaused` is `PauseTick::Always`. Public docs only.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_terra::{TicksOnlyWhenPaused, TicksWhenPaused, World, is_paused, set_tagged};
use serde::{Deserialize, Serialize};

use super::activity::{Tree, ancestry, links, marked, stores};

/// How an entity ticks while paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum PauseTick {
    /// Stops while paused (Godot's `PROCESS_MODE_PAUSABLE`; the default without a mode).
    #[default]
    Pausable,
    /// Ticks paused or not (Unreal's `bTickEvenWhenPaused`, Godot's `PROCESS_MODE_ALWAYS`).
    Always,
    /// Ticks only while paused (Godot's `PROCESS_MODE_WHEN_PAUSED`).
    WhenPaused,
}

/// The entity's and its subtree's pause behaviour, until a descendant sets its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
#[serde(default, deny_unknown_fields)]
pub struct PauseMode {
    /// How it ticks while paused.
    pub mode: PauseTick,
}

/// What the derivation last read: a world resource, never hashed (a cache).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Inputs {
    modes: Vec<(EntityId, PauseTick)>,
    links: Vec<(EntityId, EntityId)>,
}

/// Tags entities that tick while paused (`TicksWhenPaused`) or only then
/// (`TicksOnlyWhenPaused`) from the nearest `PauseMode`; runs inside `scene.activity`, and walks
/// the hierarchy only when the modes or the parent links changed.
pub fn derive_pause(world: &mut World) {
    if !stores::<PauseMode>(world) {
        if world.resource::<Inputs>().is_some() {
            world.remove_resource::<Inputs>();
            set_tagged::<TicksWhenPaused>(world, Vec::new());
            set_tagged::<TicksOnlyWhenPaused>(world, Vec::new());
        }
        return;
    }
    let inputs = Inputs {
        modes: modes(world),
        links: links(world),
    };
    if world.resource::<Inputs>() == Some(&inputs) {
        return;
    }
    let roots = marked::<PauseMode>(world);
    let (mut always, mut only) = (Vec::new(), Vec::new());
    for id in Tree::of(world).subtrees(roots) {
        match nearest(world, id) {
            PauseTick::Always => always.push(id),
            PauseTick::WhenPaused => only.push(id),
            PauseTick::Pausable => {}
        }
    }
    set_tagged::<TicksWhenPaused>(world, always);
    set_tagged::<TicksOnlyWhenPaused>(world, only);
    world.insert_resource(inputs);
}

/// Every entity's own mode, in id order.
fn modes(world: &World) -> Vec<(EntityId, PauseTick)> {
    let mut out: Vec<(EntityId, PauseTick)> = world
        .iter::<PauseMode>()
        .map(|(id, m)| (id, m.mode))
        .collect();
    out.sort_unstable_by_key(|(id, _)| *id);
    out
}

/// The mode of the nearest of `id` and its ancestors that has one.
fn nearest(world: &World, id: EntityId) -> PauseTick {
    ancestry(world, id)
        .find_map(|e| world.get::<PauseMode>(e).map(|m| m.mode))
        .unwrap_or_default()
}

/// The entities that don't tick now, sorted, for exclusive systems over many entities: none
/// unless paused or some entity ticks only while paused.
pub fn asleep(world: &World) -> Vec<EntityId> {
    if is_paused(world) {
        return world
            .entity_ids_sorted()
            .into_iter()
            .filter(|id| !concordia_terra::ticks_now(world, *id))
            .collect();
    }
    let mut only: Vec<EntityId> = world.entities_with::<TicksOnlyWhenPaused>().collect();
    only.sort_unstable();
    only
}
