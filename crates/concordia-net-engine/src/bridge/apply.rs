//! Client side: writes the replica into the client's world (spawns, updates, despawns).

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_replication::NetId;
use concordia_replication::snapshot::{AppliedPacket, ClientEntity, ClientReplica};
use concordia_scene::builtin::{Parent, set_parent};
use concordia_terra::World;

use super::ids::enrolled;
use super::local::kept_here;
use super::origin::{failed, in_scene, put};
use super::spawns::{ClientSpawns, spawn_bare};
use super::table::{Property, PropertyTable};
use super::value::{decode_field, write_fields};
use crate::{NetEngineError, NetEntity, NetMap, NetOrigin, NetParent, NetParentLink, NetSource};

/// Client: writes what `applied` changed in `replica` into `world` (spawns, updates, despawns).
///
/// Call it after every `replica.apply`: it writes the replica's current state of the entities the
/// last packet spawned or updated (only values that differ) and despawns the ones it lost, so
/// packets applied out of order still converge. Keeps going past a bad entity; returns the first
/// error. An entity whose origin can't be found here is logged and spawned bare.
pub fn apply_to_world(
    world: &mut World,
    table: &PropertyTable,
    replica: &ClientReplica,
    _applied: &AppliedPacket,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    ClientSpawns::scope(world, |world, spawns| {
        apply_changes(world, spawns, table, replica, map)
    })
}

/// Client, after the join snapshot: puts away the scene's networked entities the server didn't
/// send (already despawned, or out of sight) and what an earlier session left behind.
pub fn settle_join(
    world: &mut World,
    table: &PropertyTable,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    let unlinked = |e: &EntityId| map.net(*e).is_none();
    let stale: BTreeSet<EntityId> = world
        .entities_with::<NetEntity>()
        .filter(unlinked)
        .collect();
    let unsent: BTreeSet<EntityId> = enrolled(world, table)
        .filter(unlinked)
        .filter(|e| !stale.contains(e) && in_scene(world, *e))
        .collect();
    ClientSpawns::scope(world, |world, spawns| {
        for entity in stale {
            spawns.lose(world, table, map, entity)?;
        }
        for entity in unsent {
            spawns.put_away(world, table, entity)?;
        }
        Ok(())
    })
}

fn apply_changes(
    world: &mut World,
    spawns: &mut ClientSpawns,
    table: &PropertyTable,
    replica: &ClientReplica,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    let mut first_error = lose_gone(world, spawns, table, replica, map).err();
    // Only what the packet touched: a local write elsewhere stays visible to the hash checks
    // (and the server's next change to it overwrites it).
    let changes = replica.last_changes();
    let touched: BTreeSet<NetId> = changes
        .spawned
        .iter()
        .chain(&changes.updated)
        .copied()
        .collect();
    for &net in &touched {
        let Some(remote) = replica.entity(net) else {
            continue;
        };
        if let Err(e) = apply_entity(world, spawns, table, (net, remote), map) {
            tracing::warn!(?net, "replicated entity not applied: {e}");
            first_error.get_or_insert(e);
        }
    }
    follow_parents(world, spawns, map, touched);
    first_error.map_or(Ok(()), Err)
}

/// Despawns or puts away linked entities the replica no longer has.
fn lose_gone(
    world: &mut World,
    spawns: &mut ClientSpawns,
    table: &PropertyTable,
    replica: &ClientReplica,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    let gone: Vec<(NetId, EntityId)> = map
        .iter()
        .filter(|(net, _)| replica.entity(*net).is_none())
        .collect();
    for (net, _) in &gone {
        map.remove_net(*net);
        spawns.orphans.remove(net);
    }
    let mut first_error = None;
    for (_, entity) in gone {
        if let Err(e) = spawns.lose(world, table, map, entity) {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn apply_entity(
    world: &mut World,
    spawns: &mut ClientSpawns,
    table: &PropertyTable,
    (net, remote): (NetId, &ClientEntity),
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    let entity = match map.entity(net) {
        Some(e) if world.contains(e) => e,
        _ if awaits_origin(table, remote) => return Ok(()),
        _ => link(world, spawns, table, (net, remote), map)?,
    };
    for (component, values) in group(table, remote)? {
        let entry = &table.components()[component];
        if kept_here(world, entity, entry.info.name) {
            continue;
        }
        write_fields(world, entity, entry, &values)?;
    }
    Ok(())
}

/// Finds or creates the local entity for `net`, tagged with its `NetEntity`.
fn link(
    world: &mut World,
    spawns: &mut ClientSpawns,
    table: &PropertyTable,
    (net, remote): (NetId, &ClientEntity),
    map: &mut NetMap,
) -> Result<EntityId, NetEngineError> {
    let claimed = match origin(table, remote) {
        None => None,
        Some(source) => source
            .map_err(|e| e.to_string())
            .and_then(|s| spawns.claim(world, table, map, net, &s))
            .inspect_err(|e| {
                tracing::error!(target: "concordia::net", ?net, "origin not found, spawned bare: {e}");
            })
            .ok(),
    };
    let entity = match claimed {
        Some(entity) => entity,
        None => spawn_bare(world, net)?,
    };
    put(world, entity, NetEntity { id: net.0 })?;
    map.insert(net, entity);
    Ok(entity)
}

/// Where the server says `remote` came from, if it says (and has said yet).
fn origin(
    table: &PropertyTable,
    remote: &ClientEntity,
) -> Option<Result<NetSource, NetEngineError>> {
    let property = origin_property(table)?;
    let bytes = remote.property(property.id)?;
    Some(decode_field(property, bytes).and_then(|json| {
        serde_json::from_value(json)
            .map_err(|e| NetEngineError::World(format!("malformed origin: {e}")))
    }))
}

/// Whether `remote` has an origin that a tight budget left out of its spawn; it follows shortly.
pub(crate) fn awaits_origin(table: &PropertyTable, remote: &ClientEntity) -> bool {
    let has_one = || {
        table
            .archetype_names(remote.archetype())
            .is_ok_and(|names| names.contains(&NetOrigin::type_info().name))
    };
    origin_property(table).is_some_and(|p| remote.property(p.id).is_none()) && has_one()
}

fn origin_property(table: &PropertyTable) -> Option<&Property> {
    let name = NetOrigin::type_info().name;
    table.properties().iter().find(|p| p.component == name)
}

/// Gives the `touched` entities, and those still waiting for one, the parent the server names.
fn follow_parents(
    world: &mut World,
    spawns: &mut ClientSpawns,
    map: &NetMap,
    mut touched: BTreeSet<NetId>,
) {
    touched.append(&mut spawns.orphans);
    // A packet may swap a parent and its child, which refuses the first link until the second is
    // undone: go round again while that helps.
    loop {
        let refused: BTreeSet<NetId> = touched
            .iter()
            .copied()
            .filter(|net| !follow_one(world, spawns, map, *net))
            .collect();
        if refused.is_empty() {
            return;
        }
        if refused.len() == touched.len() {
            tracing::warn!(target: "concordia::net", ?refused, "parents refused: they would make a cycle");
            return;
        }
        touched = refused;
    }
}

/// Gives `net` its parent, or notes that the parent isn't here yet; false if it was refused.
fn follow_one(world: &mut World, spawns: &mut ClientSpawns, map: &NetMap, net: NetId) -> bool {
    let Some(child) = map.entity(net) else {
        return true;
    };
    let Some(link) = world.get::<NetParent>(child).map(|p| p.link) else {
        return true;
    };
    match follow_parent(world, map, child, link) {
        Ok(found) => {
            if !found {
                spawns.orphans.insert(net);
            }
            true
        }
        Err(_) => false,
    }
}

/// Parents `child` as `link` says; false if that parent isn't here (yet).
fn follow_parent(
    world: &mut World,
    map: &NetMap,
    child: EntityId,
    link: NetParentLink,
) -> Result<bool, NetEngineError> {
    let parent = match link {
        NetParentLink::Local => return Ok(true),
        NetParentLink::Root => {
            let removed = world.remove::<Parent>(child);
            return removed.map(|_| true).map_err(|e| failed(child, &e));
        }
        NetParentLink::Networked(id) => map.entity(NetId(id)),
        NetParentLink::Scene(id) => Some(id).filter(|id| in_scene(world, *id)),
    };
    let Some(parent) = parent.filter(|p| world.contains(*p)) else {
        return Ok(false);
    };
    if world.get::<Parent>(child).map(|p| p.0) != Some(parent) {
        set_parent(world, child, parent).map_err(|e| failed(child, &e))?;
    }
    Ok(true)
}

/// The entity's components (from its archetype and its received properties), each with its
/// received values.
fn group(
    table: &PropertyTable,
    remote: &ClientEntity,
) -> Result<BTreeMap<usize, Vec<(Property, Bytes)>>, NetEngineError> {
    let mut out: BTreeMap<usize, Vec<(Property, Bytes)>> = table
        .decode_archetype(remote.archetype())?
        .into_iter()
        .map(|c| (c, Vec::new()))
        .collect();
    for (id, value) in remote.properties() {
        let property = *table.property(id).ok_or_else(|| unknown(id))?;
        let component = table.component_of(&property).ok_or_else(|| unknown(id))?;
        out.entry(component)
            .or_default()
            .push((property, value.clone()));
    }
    Ok(out)
}

fn unknown(id: concordia_replication::PropertyId) -> NetEngineError {
    NetEngineError::World(format!(
        "unknown property {id:?} (do the server and client register the same types?)"
    ))
}
