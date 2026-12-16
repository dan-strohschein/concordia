//! The client side: applies packets in any order and produces acknowledgements.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;

use super::packet::{self, Packet, PropValue, Record};
use concordia_net_wire::Quantize;

use crate::{NetId, PropertyId, ReplicationError, RuleTable};

/// Packets this many sequences older than the newest applied are stale: ignored and not
/// acknowledged (the server has long superseded them). Despawn tombstones older than the window
/// are forgotten, so they stay bounded.
pub const STALE_WINDOW: u64 = 1024;

/// One replicated entity as the client sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct ClientEntity {
    archetype: String,
    properties: BTreeMap<PropertyId, Stamped>,
    /// The newest spawn packet applied for this life.
    spawned_at: u64,
}

/// A property value with the packet it came from (`None`: the server cleared it).
#[derive(Clone, Debug, PartialEq)]
struct Stamped {
    sequence: u64,
    value: Option<Bytes>,
}

impl ClientEntity {
    /// The prefab or type name the server spawned it as.
    pub fn archetype(&self) -> &str {
        &self.archetype
    }

    /// One property's value, if received.
    pub fn property(&self, id: PropertyId) -> Option<&Bytes> {
        self.properties.get(&id).and_then(|s| s.value.as_ref())
    }

    /// The packet that last set or cleared property `id`, if any did.
    pub fn property_sequence(&self, id: PropertyId) -> Option<u64> {
        self.properties.get(&id).map(|s| s.sequence)
    }

    /// Every received property, in id order.
    pub fn properties(&self) -> impl Iterator<Item = (PropertyId, &Bytes)> {
        self.properties
            .iter()
            .filter_map(|(id, s)| s.value.as_ref().map(|v| (*id, v)))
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

/// The entities one applied packet touched, each list in ascending id order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PacketChanges {
    /// Entities that (re)appeared or whose spawn was applied again.
    pub spawned: Vec<NetId>,
    /// Entities whose properties an update changed or cleared.
    pub updated: Vec<NetId>,
    /// Entities a despawn removed.
    pub despawned: Vec<NetId>,
}

/// The client's replicated world, built from packets that may arrive late, twice or not at all.
#[derive(Clone, Debug, Default)]
pub struct ClientReplica {
    entities: BTreeMap<NetId, ClientEntity>,
    /// The newest despawn packet seen per entity, so late spawns and updates are ignored.
    despawned_at: BTreeMap<NetId, u64>,
    /// The same tombstones by sequence, for forgetting those older than the stale window.
    tombstones: BTreeSet<(u64, NetId)>,
    newest: Option<AppliedPacket>,
    acks: Vec<u64>,
    rules: RuleTable,
    changes: PacketChanges,
}

impl ClientReplica {
    /// An empty replica.
    pub fn new() -> Self {
        Self::default()
    }

    /// Unpacks values by `rules` (`PropertyId` to quantize rule), which must be the server's
    /// (`Replicator::with_rules`); errors on an invalid or repeated rule.
    pub fn with_rules(
        mut self,
        rules: impl IntoIterator<Item = (PropertyId, Quantize)>,
    ) -> Result<Self, ReplicationError> {
        self.rules = RuleTable::new(rules)?;
        Ok(self)
    }

    /// Decodes and applies a packet; a malformed one changes nothing and errors. A stale one
    /// (older than [`STALE_WINDOW`] behind the newest) is ignored and not acknowledged.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<AppliedPacket, ReplicationError> {
        let packet = packet::decode(bytes, &self.rules)?;
        let applied = AppliedPacket {
            sequence: packet.sequence,
            tick: packet.tick,
        };
        self.changes = PacketChanges::default();
        if self.is_stale(applied.sequence) {
            return Ok(applied);
        }
        self.apply_records(packet);
        self.note_newest(applied);
        self.forget_old_tombstones();
        self.acks.push(applied.sequence);
        Ok(applied)
    }

    /// What the last applied packet spawned, updated and despawned (empty for a stale one).
    pub fn last_changes(&self) -> &PacketChanges {
        &self.changes
    }

    /// The newest despawn packet applied for `id`, while its tombstone is held.
    pub fn despawned_at(&self, id: NetId) -> Option<u64> {
        self.despawned_at.get(&id).copied()
    }

    /// How many despawn tombstones are held (bounded by the stale window).
    pub fn tombstones(&self) -> usize {
        self.despawned_at.len()
    }

    fn is_stale(&self, sequence: u64) -> bool {
        self.newest
            .is_some_and(|n| sequence.saturating_add(STALE_WINDOW) < n.sequence)
    }

    fn forget_old_tombstones(&mut self) {
        let Some(newest) = self.newest else {
            return;
        };
        let horizon = newest.sequence.saturating_sub(STALE_WINDOW);
        while let Some(&(seq, id)) = self.tombstones.first() {
            if seq >= horizon {
                break;
            }
            self.tombstones.pop_first();
            if self.despawned_at.get(&id) == Some(&seq) {
                self.despawned_at.remove(&id);
            }
        }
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
                Record::Update { id, props, cleared } => {
                    self.apply_update(seq, id, props, &cleared)
                }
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
        note(&mut self.changes.spawned, id);
    }

    fn apply_update(&mut self, seq: u64, id: NetId, props: Vec<PropValue>, cleared: &[PropertyId]) {
        if !self.is_after_despawn(seq, id) {
            return;
        }
        if let Some(entity) = self.entities.get_mut(&id) {
            let changed = merge(entity, seq, props) | clear(entity, seq, cleared);
            if changed {
                note(&mut self.changes.updated, id);
            }
        }
    }

    fn apply_despawn(&mut self, seq: u64, id: NetId) {
        let newest = self.despawned_at.entry(id).or_insert(seq);
        if *newest < seq {
            self.tombstones.remove(&(*newest, id));
            *newest = seq;
        }
        self.tombstones.insert((*newest, id));
        let respawned_later = self.entities.get(&id).is_some_and(|e| e.spawned_at > seq);
        if !respawned_later && self.entities.remove(&id).is_some() {
            note(&mut self.changes.despawned, id);
        }
    }
}

/// Adds `id` to a sorted change list once.
fn note(list: &mut Vec<NetId>, id: NetId) {
    if let Err(at) = list.binary_search(&id) {
        list.insert(at, id);
    }
}

/// Applies each property unless a newer packet already set it; true if any applied.
fn merge(entity: &mut ClientEntity, seq: u64, props: Vec<PropValue>) -> bool {
    let mut changed = false;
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
                    value: Some(p.value),
                },
            );
            changed = true;
        }
    }
    changed
}

/// Drops each cleared property unless a newer packet set it again; true if any dropped.
fn clear(entity: &mut ClientEntity, seq: u64, cleared: &[PropertyId]) -> bool {
    let mut changed = false;
    for id in cleared {
        let newer = entity.properties.get(id).is_none_or(|s| s.sequence < seq);
        if newer {
            entity.properties.insert(
                *id,
                Stamped {
                    sequence: seq,
                    value: None,
                },
            );
            changed = true;
        }
    }
    changed
}
