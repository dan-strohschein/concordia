//! The client side: applies packets in any order and produces acknowledgements.

use std::collections::BTreeMap;

use bytes::Bytes;

use super::packet::{self, Packet, PropValue, Record};
use crate::{NetId, PropertyId, ReplicationError};

/// One replicated entity as the client sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientEntity {
    archetype: String,
    properties: BTreeMap<PropertyId, Stamped>,
    /// The newest spawn packet applied for this life.
    spawned_at: u64,
}

/// A property value with the packet it came from.
#[derive(Clone, Debug, PartialEq)]
struct Stamped {
    sequence: u64,
    value: Bytes,
}

impl ClientEntity {
    /// The prefab or type name the server spawned it as.
    pub fn archetype(&self) -> &str {
        &self.archetype
    }

    /// One property's value, if received.
    pub fn property(&self, id: PropertyId) -> Option<&Bytes> {
        self.properties.get(&id).map(|s| &s.value)
    }

    /// Every received property, in id order.
    pub fn properties(&self) -> impl Iterator<Item = (PropertyId, &Bytes)> {
        self.properties.iter().map(|(id, s)| (*id, &s.value))
    }
}

/// What an applied packet was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppliedPacket {
    /// Its sequence number (acknowledge it).
    pub sequence: u64,
    /// The server tick it was built on.
    pub tick: u64,
}

/// The client's replicated world, built from packets that may arrive late, twice or not at all.
#[derive(Clone, Debug, Default)]
pub struct ClientReplica {
    entities: BTreeMap<NetId, ClientEntity>,
    /// The newest despawn packet seen per entity, so late spawns and updates are ignored.
    despawned_at: BTreeMap<NetId, u64>,
    newest: Option<AppliedPacket>,
    acks: Vec<u64>,
}

impl ClientReplica {
    /// An empty replica.
    pub fn new() -> Self {
        Self::default()
    }

    /// Decodes and applies a packet; a malformed one changes nothing and errors.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<AppliedPacket, ReplicationError> {
        let packet = packet::decode(bytes)?;
        let applied = AppliedPacket {
            sequence: packet.sequence,
            tick: packet.tick,
        };
        self.apply_records(packet);
        self.note_newest(applied);
        self.acks.push(applied.sequence);
        Ok(applied)
    }

    /// The sequence numbers to acknowledge since the last call, in arrival order.
    pub fn take_acks(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.acks)
    }

    /// One entity, if present.
    pub fn entity(&self, id: NetId) -> Option<&ClientEntity> {
        self.entities.get(&id)
    }

    /// Every present entity, in id order.
    pub fn entities(&self) -> impl Iterator<Item = (NetId, &ClientEntity)> {
        self.entities.iter().map(|(id, e)| (*id, e))
    }

    /// How many entities are present.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// True if no entity is present.
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    /// The newest packet applied (highest sequence), if any.
    pub fn newest(&self) -> Option<AppliedPacket> {
        self.newest
    }

    fn note_newest(&mut self, applied: AppliedPacket) {
        if self.newest.is_none_or(|n| n.sequence < applied.sequence) {
            self.newest = Some(applied);
        }
    }

    fn apply_records(&mut self, packet: Packet) {
        let seq = packet.sequence;
        for record in packet.records {
            match record {
                Record::Spawn {
                    id,
                    archetype,
                    props,
                } => self.apply_spawn(seq, id, archetype, props),
                Record::Update { id, props } => self.apply_update(seq, id, props),
                Record::Despawn { id } => self.apply_despawn(seq, id),
            }
        }
    }

    fn is_after_despawn(&self, seq: u64, id: NetId) -> bool {
        self.despawned_at.get(&id).is_none_or(|&d| seq > d)
    }

    fn apply_spawn(&mut self, seq: u64, id: NetId, archetype: String, props: Vec<PropValue>) {
        if !self.is_after_despawn(seq, id) {
            return;
        }
        let entity = self.entities.entry(id).or_insert_with(|| ClientEntity {
            archetype: archetype.clone(),
            properties: BTreeMap::new(),
            spawned_at: seq,
        });
        if seq >= entity.spawned_at {
            entity.spawned_at = seq;
            entity.archetype = archetype;
        }
        merge(entity, seq, props);
    }

    fn apply_update(&mut self, seq: u64, id: NetId, props: Vec<PropValue>) {
        if !self.is_after_despawn(seq, id) {
            return;
        }
        if let Some(entity) = self.entities.get_mut(&id) {
            merge(entity, seq, props);
        }
    }

    fn apply_despawn(&mut self, seq: u64, id: NetId) {
        let newest = self.despawned_at.entry(id).or_insert(seq);
        *newest = (*newest).max(seq);
        let respawned_later = self.entities.get(&id).is_some_and(|e| e.spawned_at > seq);
        if !respawned_later {
            self.entities.remove(&id);
        }
    }
}

/// Applies each property unless a newer packet already set it.
fn merge(entity: &mut ClientEntity, seq: u64, props: Vec<PropValue>) {
    for p in props {
        let newer = entity
            .properties
            .get(&p.id)
            .is_none_or(|s| s.sequence < seq);
        if newer {
            entity.properties.insert(
                p.id,
                Stamped {
                    sequence: seq,
                    value: p.value,
                },
            );
        }
    }
}
