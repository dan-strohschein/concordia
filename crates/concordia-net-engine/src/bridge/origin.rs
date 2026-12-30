//! Server side: where each networked entity came from and what it is parented to, in terms a
//! client shares; and the scene entities both sides hold.

use std::collections::BTreeSet;
use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_scene::SpawnOrigins;
use concordia_scene::builtin::Parent;
use concordia_terra::{Component, EcsError, Level, World};

use crate::{NetEngineError, NetMap, NetOrigin, NetParent, NetParentLink, NetSource};

/// The entities a play world began with (a world resource, never hashed): the scene's and its
/// spawners', which have the same ids on every side that loaded the scene.
#[derive(Debug, Clone)]
struct SceneEntities(Arc<BTreeSet<EntityId>>);

/// Notes which entities `world` begins with, once: call it before the first tick changes anything.
pub fn note_scene(world: &mut World) {
    if world.resource::<SceneEntities>().is_none() {
        let entities = world.entity_ids_sorted().into_iter().collect();
        world.insert_resource(SceneEntities(Arc::new(entities)));
    }
}

/// Whether `id` is an entity of the loaded scene, or of a scene streamed into it.
pub(super) fn in_scene(world: &World, id: EntityId) -> bool {
    let first = world.resource::<SceneEntities>();
    let level = world.resource::<Level>();
    first.is_some_and(|s| s.0.contains(&id))
        || level.is_some_and(|l| l.streamed.iter().any(|s| s.entities.contains(&id)))
}

/// Sets `entity`'s `NetOrigin` (none for one spawned component by component).
pub(super) fn tag_origin(world: &mut World, entity: EntityId) -> Result<(), NetEngineError> {
    match source_of(world, entity) {
        Some(from) => put(world, entity, NetOrigin { from }),
        None => world
            .remove::<NetOrigin>(entity)
            .map(drop)
            .map_err(|e| failed(entity, &e)),
    }
}

fn source_of(world: &World, entity: EntityId) -> Option<NetSource> {
    if in_scene(world, entity) {
        return Some(NetSource::Scene(entity));
    }
    let origin = world.resource::<SpawnOrigins>()?.get(entity)?;
    Some(NetSource::Spawned(origin.clone()))
}

/// Brings every networked entity's `NetParent` up to date with its `Parent`.
pub(super) fn tag_parents(world: &mut World, map: &NetMap) -> Result<(), NetEngineError> {
    for (_, entity) in map.iter() {
        let now = world.get::<NetParent>(entity).map(|p| p.link);
        let link = link_of(world, map, entity);
        if let Some(link) = link
            && now != Some(link)
        {
            put(world, entity, NetParent { link })?;
        }
    }
    Ok(())
}

/// `entity`'s parent as clients know it; `None` if no client could think it has one.
fn link_of(world: &World, map: &NetMap, entity: EntityId) -> Option<NetParentLink> {
    let Some(&Parent(parent)) = world.get::<Parent>(entity) else {
        let had = world.get::<NetParent>(entity).is_some();
        let may_have = had || world.get::<NetOrigin>(entity).is_some();
        return may_have.then_some(NetParentLink::Root);
    };
    Some(match map.net(parent) {
        Some(net) => NetParentLink::Networked(net.0),
        None if in_scene(world, parent) => NetParentLink::Scene(parent),
        None => NetParentLink::Local,
    })
}

/// Inserts `component` on `entity`.
pub(super) fn put<C: Component>(
    world: &mut World,
    entity: EntityId,
    component: C,
) -> Result<(), NetEngineError> {
    world
        .insert(entity, component)
        .map(drop)
        .map_err(|e| failed(entity, &e))
}

/// An entity edit that failed.
pub(super) fn failed(entity: EntityId, e: &EcsError) -> NetEngineError {
    NetEngineError::World(format!("{entity}: {e}"))
}
