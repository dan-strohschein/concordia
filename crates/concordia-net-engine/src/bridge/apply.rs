//! Client side: writes the replica into the client's world (spawns, updates, despawns).

use std::collections::BTreeMap;

use bytes::Bytes;
use concordia_core::id::{EntityId, Uuid, name_based};
use concordia_replication::NetId;
use concordia_replication::snapshot::{AppliedPacket, ClientEntity, ClientReplica};
use concordia_terra::World;

use super::table::{Property, PropertyTable};
use super::value::write_fields;
use crate::{NetEngineError, NetEntity, NetMap};

/// The namespace of client entity ids: one name-based id per network id.
const CLIENT_IDS: Uuid = Uuid::from_u128(0x6e65_745f_656e_7469_7479_5f69_645f_7632);

/// Client: writes what `applied` changed in `replica` into `world` (spawns, updates, despawns).
///
/// Call it after every `replica.apply`: it writes the replica's current state of the entities the
/// last packet spawned or updated (only values that differ) and despawns the ones it lost, so
/// packets applied out of order still converge. Keeps going past a bad entity; returns the first
/// error.
pub fn apply_to_world(
    world: &mut World,
    table: &PropertyTable,
    replica: &ClientReplica,
    _applied: &AppliedPacket,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    let mut first_error = despawn_gone(world, replica, map).err();
    // Only what the packet touched: a local write elsewhere stays visible to the hash checks
    // (and the server's next change to it overwrites it).
    let changes = replica.last_changes();
    let touched: std::collections::BTreeSet<NetId> = changes
        .spawned
        .iter()
        .chain(&changes.updated)
        .copied()
        .collect();
    for net in touched {
        let Some(remote) = replica.entity(net) else {
            continue;
        };
        if let Err(e) = apply_entity(world, table, net, remote, map) {
            tracing::warn!(?net, "replicated entity not applied: {e}");
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Despawns linked entities the replica no longer has.
fn despawn_gone(
    world: &mut World,
    replica: &ClientReplica,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    let gone: Vec<NetId> = map
        .iter()
        .filter(|(net, _)| replica.entity(*net).is_none())
        .map(|(net, _)| net)
        .collect();
    for net in gone {
        if let Some(entity) = map.remove_net(net)
            && world.contains(entity)
        {
            world
                .despawn(entity)
                .map_err(|e| NetEngineError::World(format!("despawn {entity}: {e}")))?;
        }
    }
    Ok(())
}

fn apply_entity(
    world: &mut World,
    table: &PropertyTable,
    net: NetId,
    remote: &ClientEntity,
    map: &mut NetMap,
) -> Result<(), NetEngineError> {
    let entity = match map.entity(net) {
        Some(e) if world.contains(e) => e,
        _ => spawn(world, net, map)?,
    };
    for (component, values) in group(table, remote)? {
        let entry = &table.components()[component];
        write_fields(world, entity, entry, &values)?;
    }
    Ok(())
}

/// Creates (or relinks) the local entity for `net`, tagged with its `NetEntity`.
fn spawn(world: &mut World, net: NetId, map: &mut NetMap) -> Result<EntityId, NetEngineError> {
    let entity: EntityId = name_based(CLIENT_IDS, &net.0.to_le_bytes())
        .map_err(|e| NetEngineError::World(format!("entity id for {net:?}: {e}")))?;
    if !world.contains(entity) {
        world
            .spawn_with_id(entity)
            .map_err(|e| NetEngineError::World(format!("spawn {entity}: {e}")))?;
    }
    world
        .insert(entity, NetEntity { id: net.0 })
        .map_err(|e| NetEngineError::World(format!("tag {entity}: {e}")))?;
    map.insert(net, entity);
    Ok(entity)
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
