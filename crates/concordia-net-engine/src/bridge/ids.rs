//! Server side: which entities are networked, and their network ids.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_replication::NetId;
use concordia_scene::SpawnOrigins;
use concordia_terra::World;

use super::origin;
use super::table::PropertyTable;
use crate::{NetEngineError, NetEntity, NetMap, NetReplicated};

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

/// Server: gives every networked entity a `NetEntity` id, its origin and its parent link, and drops
/// the ids of despawned ones. An entity is networked by any component with replicated fields but
/// `Transform`, or by `NetReplicated`.
pub fn assign_net_ids(
    world: &mut World,
    table: &PropertyTable,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    drop_dead(world, map);
    SpawnOrigins::forget_dead(world);
    let mut counter = world
        .resource::<NetIdCounter>()
        .copied()
        .unwrap_or_default();
    let (linked, clashes) = link_existing(world, map, &mut counter);
    let result = assign_fresh(world, table, map, &mut counter, clashes);
    world.insert_resource(counter);
    for entity in linked.into_iter().chain(result?) {
        origin::tag_origin(world, entity)?;
    }
    origin::tag_parents(world, map)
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

/// Links entities that already carry a `NetEntity` (loaded or cloned); returns the newly linked
/// ones, then those whose id is taken by another entity, which need a fresh one.
fn link_existing(
    world: &World,
    map: &mut NetMap,
    counter: &mut NetIdCounter,
) -> (Vec<EntityId>, Vec<EntityId>) {
    let mut tagged: Vec<(EntityId, u32)> =
        world.iter::<NetEntity>().map(|(e, n)| (e, n.id)).collect();
    tagged.sort_unstable();
    let (mut linked, mut clashes) = (Vec::new(), Vec::new());
    for (entity, id) in tagged {
        let net = NetId(id);
        match map.entity(net) {
            Some(owner) if owner == entity => {}
            Some(_) => clashes.push(entity),
            None if map.net(entity).is_some() => clashes.push(entity),
            None => {
                map.insert(net, entity);
                linked.push(entity);
            }
        }
        counter.skip_past(id);
    }
    (linked, clashes)
}

/// Whether `entity` is networked by what it holds.
pub(super) fn enrols(world: &World, table: &PropertyTable, entity: EntityId) -> bool {
    world
        .component_names(entity)
        .is_some_and(|held| enrolling(table).any(|name| held.contains(&name)))
}

/// Every entity networked by what it holds (one may come more than once).
pub(super) fn enrolled<'a>(
    world: &'a World,
    table: &'a PropertyTable,
) -> impl Iterator<Item = EntityId> + 'a {
    enrolling(table).flat_map(|name| world.entities_named(name))
}

/// The components that network an entity: the table's, and the `NetReplicated` marker.
fn enrolling(table: &PropertyTable) -> impl Iterator<Item = &'static str> + '_ {
    table
        .enrolling_names()
        .chain([NetReplicated::type_info().name])
}

/// Gives `clashes` and every networked entity without a `NetEntity` a new id, in id order;
/// returns them.
fn assign_fresh(
    world: &mut World,
    table: &PropertyTable,
    map: &mut NetMap,
    counter: &mut NetIdCounter,
    clashes: Vec<EntityId>,
) -> Result<Vec<EntityId>, NetEngineError> {
    let mut fresh: Vec<EntityId> = enrolled(world, table)
        .filter(|&e| world.get::<NetEntity>(e).is_none())
        .chain(clashes)
        .collect();
    fresh.sort_unstable();
    fresh.dedup();
    for &entity in &fresh {
        let id = counter.take()?;
        if let Some(old) = map.remove_entity(entity) {
            tracing::debug!(%entity, ?old, "network id clash; reassigned");
        }
        world
            .insert(entity, NetEntity { id })
            .map_err(|e| NetEngineError::World(format!("tag {entity} with NetEntity: {e}")))?;
        map.insert(NetId(id), entity);
    }
    Ok(fresh)
}
