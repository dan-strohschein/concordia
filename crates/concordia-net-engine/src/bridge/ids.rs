//! Server side: network ids for every entity with a replicated component.

use concordia_core::id::EntityId;
use concordia_replication::NetId;
use concordia_terra::World;

use super::table::PropertyTable;
use crate::{NetEngineError, NetEntity, NetMap};

/// The next network id to hand out (a world resource): monotonic, never reused in a session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetIdCounter {
    next: u32,
}

impl NetIdCounter {
    /// The id the next new entity gets.
    pub fn peek(&self) -> u32 {
        self.next
    }

    /// Hands out the next id.
    fn take(&mut self) -> Result<u32, NetEngineError> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or_else(|| {
            NetEngineError::World("network ids are exhausted for this session".into())
        })?;
        Ok(id)
    }

    /// Never hands out `id` or anything below it again.
    fn skip_past(&mut self, id: u32) {
        self.next = self.next.max(id.saturating_add(1));
    }
}

/// Server: gives every entity with a replicated component a `NetEntity` id (and drops the ids of
/// despawned ones).
pub fn assign_net_ids(
    world: &mut World,
    table: &PropertyTable,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    drop_dead(world, map);
    let mut counter = world
        .resource::<NetIdCounter>()
        .copied()
        .unwrap_or_default();
    let fresh = link_existing(world, map, &mut counter);
    let result = assign_fresh(world, table, map, &mut counter, fresh);
    world.insert_resource(counter);
    result
}

/// Unlinks entities that no longer exist.
fn drop_dead(world: &World, map: &mut NetMap) {
    let dead: Vec<NetId> = map
        .iter()
        .filter(|(_, e)| !world.contains(*e))
        .map(|(n, _)| n)
        .collect();
    for net in dead {
        map.remove_net(net);
    }
}

/// Links entities that already carry a `NetEntity` (loaded or cloned); returns those whose id is
/// taken by another entity, which need a fresh one.
fn link_existing(world: &World, map: &mut NetMap, counter: &mut NetIdCounter) -> Vec<EntityId> {
    let mut tagged: Vec<(EntityId, u32)> =
        world.iter::<NetEntity>().map(|(e, n)| (e, n.id)).collect();
    tagged.sort_unstable();
    let mut clashes = Vec::new();
    for (entity, id) in tagged {
        let net = NetId(id);
        match map.entity(net) {
            Some(owner) if owner == entity => {}
            Some(_) => clashes.push(entity),
            None if map.net(entity).is_some() => clashes.push(entity),
            None => map.insert(net, entity),
        }
        counter.skip_past(id);
    }
    clashes
}

/// Gives `clashes` and every replicated entity without a `NetEntity` a new id, in id order.
fn assign_fresh(
    world: &mut World,
    table: &PropertyTable,
    map: &mut NetMap,
    counter: &mut NetIdCounter,
    clashes: Vec<EntityId>,
) -> Result<(), NetEngineError> {
    let mut fresh: Vec<EntityId> = table
        .component_names()
        .flat_map(|name| world.entities_named(name))
        .filter(|&e| world.get::<NetEntity>(e).is_none())
        .chain(clashes)
        .collect();
    fresh.sort_unstable();
    fresh.dedup();
    for entity in fresh {
        let id = counter.take()?;
        if let Some(old) = map.remove_entity(entity) {
            tracing::debug!(%entity, ?old, "network id clash; reassigned");
        }
        world
            .insert(entity, NetEntity { id })
            .map_err(|e| NetEngineError::World(format!("tag {entity} with NetEntity: {e}")))?;
        map.insert(NetId(id), entity);
    }
    Ok(())
}
