//! Ownership (M21 21.45, ADR-0480): an entity that goes with another without being its child,
//! as an Unreal actor's components are destroyed with it. The Godot importer lifts physics
//! bodies out of their parents (engine bodies are roots) and marks each as owned by the parent
//! it left, so despawning that parent (or the prefab instance holding it) takes the body too.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_terra::{SystemCtx, World};
use serde::{Deserialize, Serialize};

use super::activity::Tree;

/// Name of the system that despawns entities whose owner is gone.
pub const OWNED: &str = "scene.owned";

/// Despawned with the entity it names (and with that entity's subtree), though not its child.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core")]
#[serde(transparent)]
pub struct OwnedBy(pub EntityId);

/// What goes when `ids` are despawned without their children: every entity they own, with its
/// own subtree and what that owns, sorted, `ids` left out.
pub fn owned_by(world: &World, ids: &[EntityId]) -> Vec<EntityId> {
    if !world.stores(OwnedBy::type_info().name) {
        return Vec::new();
    }
    let owned: Vec<EntityId> = world
        .iter::<OwnedBy>()
        .filter(|(_, o)| ids.contains(&o.0))
        .map(|(id, _)| id)
        .collect();
    let mut out = Tree::with_owned(world).subtrees(owned);
    out.retain(|id| !ids.contains(id));
    out
}

/// Entities whose owner no longer exists, with their subtrees, sorted.
pub fn orphaned(world: &World) -> Vec<EntityId> {
    if !world.stores(OwnedBy::type_info().name) {
        return Vec::new();
    }
    let lost: Vec<EntityId> = world
        .iter::<OwnedBy>()
        .filter(|(_, o)| !world.contains(o.0))
        .map(|(id, _)| id)
        .collect();
    if lost.is_empty() {
        return lost;
    }
    Tree::with_owned(world).subtrees(lost)
}

/// Despawns [`orphaned`] entities; returns how many went.
pub fn despawn_orphaned(world: &mut World) -> usize {
    let lost = orphaned(world);
    for &id in &lost {
        debug_assert!(world.contains(id), "subtrees list live entities");
        let _ = world.despawn(id);
    }
    lost.len()
}

/// The `scene.owned` system (first in `PrePhysics`): whatever despawned an owner (a script, a
/// network update, a level unload), what it owned goes before the tick simulates it.
pub fn despawn_owned(world: &mut World, _: &SystemCtx<'_>) {
    despawn_orphaned(world);
}
