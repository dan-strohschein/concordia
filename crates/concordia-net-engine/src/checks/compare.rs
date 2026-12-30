//! The client's two comparisons: its replica against the server's checkpoint, and its world
//! against its replica.

use std::collections::BTreeMap;

use bytes::Bytes;
use concordia_net_wire::codec;
use concordia_replication::snapshot::{ClientEntity, ClientReplica};
use concordia_replication::{
    NetId, PropertyId, ReplicatedEntity, ReplicatedProperty, ReplicationSource,
};
use concordia_terra::World;

use super::digest;
use super::wire::{CheckEntry, Checkpoint, MismatchKind};
use crate::NetMap;
use crate::bridge::{PropertyTable, TerraSource, awaits_origin, kept_here};

/// One differing property.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Found {
    pub(super) entity: NetId,
    pub(super) property: PropertyId,
    pub(super) kind: MismatchKind,
}

/// Every checkpoint entry the replica contradicts. Values the replica has from a newer packet,
/// and entities despawned after the acknowledged packet, are skipped (they legitimately moved on).
pub(super) fn against_checkpoint(replica: &ClientReplica, checkpoint: &Checkpoint) -> Vec<Found> {
    checkpoint
        .entries
        .iter()
        .filter_map(|e| {
            check_entry(replica, e).map(|kind| Found {
                entity: e.entity,
                property: e.property,
                kind,
            })
        })
        .collect()
}

fn check_entry(replica: &ClientReplica, e: &CheckEntry) -> Option<MismatchKind> {
    let Some(entity) = replica.entity(e.entity) else {
        return (!despawned_since(replica, e)).then_some(MismatchKind::MissingEntity);
    };
    match entity.property_sequence(e.property) {
        Some(seq) if seq > e.sequence => None,
        Some(seq) if seq == e.sequence => match entity.property(e.property) {
            Some(value) => (digest(value) != e.digest).then_some(MismatchKind::Value),
            None => Some(MismatchKind::Stale),
        },
        _ => (!despawned_since(replica, e)).then_some(MismatchKind::Stale),
    }
}

/// True if the entity was despawned by a packet newer than the acknowledged one (so it, or its
/// new life after a respawn, legitimately lacks the value).
fn despawned_since(replica: &ClientReplica, e: &CheckEntry) -> bool {
    replica
        .despawned_at(e.entity)
        .is_some_and(|d| d > e.sequence)
}

/// Every replica property the world doesn't hold (read back through the property table), but for
/// the ones this client keeps itself ([`crate::bridge::LocalValues`]).
pub(super) fn against_world(
    world: &World,
    table: &PropertyTable,
    map: &NetMap,
    replica: &ClientReplica,
) -> Vec<Found> {
    let kept = |net: NetId, property: PropertyId| {
        let component = table.property(property).map(|p| p.component);
        map.entity(net)
            .zip(component)
            .is_some_and(|(entity, component)| kept_here(world, entity, component))
    };
    let source = TerraSource { world, table, map };
    let current: BTreeMap<NetId, ReplicatedEntity> =
        source.entities().into_iter().map(|e| (e.id, e)).collect();
    let mut found = Vec::new();
    for (id, entity) in replica.entities() {
        match current.get(&id) {
            Some(read) => compare_entity(id, entity, read, &mut found),
            None if awaits_origin(table, entity) => {}
            None => found.push(Found {
                entity: id,
                property: entity.properties().next().map_or(PropertyId(0), |(p, _)| p),
                kind: MismatchKind::MissingInWorld,
            }),
        }
    }
    found.retain(|f| !kept(f.entity, f.property));
    found
}

fn compare_entity(id: NetId, entity: &ClientEntity, read: &ReplicatedEntity, out: &mut Vec<Found>) {
    for (property, value) in entity.properties() {
        let kind = match read.properties.iter().find(|p| p.id == property) {
            None => Some(MismatchKind::MissingInWorld),
            Some(p) => (!holds(p, value)).then_some(MismatchKind::World),
        };
        if let Some(kind) = kind {
            out.push(Found {
                entity: id,
                property,
                kind,
            });
        }
    }
}

/// True if the world's value is the replica's (as read, or once quantized like the wire does).
fn holds(read: &ReplicatedProperty, replica: &Bytes) -> bool {
    read.value == *replica
        || codec::round_trip(&read.value, read.quantize).is_ok_and(|q| q == replica.as_ref())
}
