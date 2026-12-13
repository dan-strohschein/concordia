//! One connection's replication state: what is relevant, what was acknowledged, what is in flight.

use std::collections::BTreeMap;

use bytes::Bytes;

use super::packet::{PropValue, Record};
use crate::{
    Budget, ConnectionId, NetId, PropertyCondition, PropertyId, ReplicatedEntity,
    ReplicatedProperty,
};

/// Unacknowledged packets kept per connection; older ones are forgotten (their contents are
/// superseded by later packets anyway).
const MAX_OUTSTANDING: usize = 256;

/// Where an entity is in its life on one connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Relevant; the spawn isn't acknowledged yet (`sent` once a spawn went out).
    Spawning { sent: bool },
    /// The spawn is acknowledged; updates are deltas against the acknowledged baseline.
    Live,
    /// No longer relevant or gone; a despawn is resent until acknowledged.
    Leaving,
}

/// A property value the client acknowledged, with the packet it came in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AckedValue {
    pub(crate) sequence: u64,
    pub(crate) value: Bytes,
}

/// One entity on one connection.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tracked {
    /// Distinguishes this relevance period from earlier ones, so stale acks are ignored.
    pub(crate) generation: u64,
    pub(crate) phase: Phase,
    pub(crate) acked: BTreeMap<PropertyId, AckedValue>,
    /// Ticks since this entity was last written.
    pub(crate) starvation: u32,
}

/// What one record in a sent packet contained, for applying its ack.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SentRecord {
    pub(crate) id: NetId,
    pub(crate) generation: u64,
    pub(crate) kind: SentKind,
}

/// The kind of a sent record.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SentKind {
    Spawn(Vec<PropValue>),
    Update(Vec<PropValue>),
    Despawn,
}

/// One connection's whole replication state.
#[derive(Clone, Debug)]
pub(crate) struct ConnectionState {
    pub(crate) id: ConnectionId,
    pub(crate) budget: Budget,
    pub(crate) viewer: [f32; 3],
    pub(crate) tracked: BTreeMap<NetId, Tracked>,
    pub(crate) outstanding: BTreeMap<u64, Vec<SentRecord>>,
    pub(crate) next_sequence: u64,
    next_generation: u64,
}

impl ConnectionState {
    /// A fresh connection with nothing relevant yet.
    pub(crate) fn new(id: ConnectionId, budget: Budget, viewer: [f32; 3]) -> Self {
        Self {
            id,
            budget,
            viewer,
            tracked: BTreeMap::new(),
            outstanding: BTreeMap::new(),
            next_sequence: 0,
            next_generation: 0,
        }
    }

    /// Starts tracking `id` as newly relevant.
    pub(crate) fn begin_tracking(&mut self, id: NetId) {
        let generation = self.next_generation;
        self.next_generation += 1;
        self.tracked.insert(
            id,
            Tracked {
                generation,
                phase: Phase::Spawning { sent: false },
                acked: BTreeMap::new(),
                starvation: 0,
            },
        );
    }

    /// Marks `id` as leaving relevance; drops it outright if the client never saw a spawn.
    pub(crate) fn end_tracking(&mut self, id: NetId) {
        let Some(t) = self.tracked.get_mut(&id) else {
            return;
        };
        match t.phase {
            Phase::Spawning { sent: false } => {
                self.tracked.remove(&id);
            }
            Phase::Leaving => {}
            _ => {
                t.phase = Phase::Leaving;
                t.acked.clear();
            }
        }
    }

    /// Takes the next packet sequence number.
    pub(crate) fn take_sequence(&mut self) -> u64 {
        let s = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        s
    }

    /// Remembers what packet `sequence` contained, forgetting the oldest beyond the cap.
    pub(crate) fn remember(&mut self, sequence: u64, records: Vec<SentRecord>) {
        if records.is_empty() {
            return;
        }
        self.outstanding.insert(sequence, records);
        while self.outstanding.len() > MAX_OUTSTANDING {
            self.outstanding.pop_first();
        }
    }

    /// Applies the acknowledgement of packet `sequence`, if it is still remembered.
    pub(crate) fn apply_ack(&mut self, sequence: u64) {
        let Some(records) = self.outstanding.remove(&sequence) else {
            return;
        };
        for record in records {
            self.apply_record_ack(sequence, record);
        }
    }

    fn apply_record_ack(&mut self, sequence: u64, record: SentRecord) {
        let Some(t) = self.tracked.get_mut(&record.id) else {
            return;
        };
        if t.generation != record.generation {
            return;
        }
        match record.kind {
            SentKind::Spawn(props) => {
                if matches!(t.phase, Phase::Spawning { .. }) {
                    t.phase = Phase::Live;
                }
                merge_acked(&mut t.acked, sequence, props);
            }
            SentKind::Update(props) => merge_acked(&mut t.acked, sequence, props),
            SentKind::Despawn => {
                if t.phase == Phase::Leaving {
                    self.tracked.remove(&record.id);
                }
            }
        }
    }
}

fn merge_acked(acked: &mut BTreeMap<PropertyId, AckedValue>, sequence: u64, props: Vec<PropValue>) {
    for p in props {
        let newer = acked.get(&p.id).is_none_or(|a| a.sequence < sequence);
        if newer {
            acked.insert(
                p.id,
                AckedValue {
                    sequence,
                    value: p.value,
                },
            );
        }
    }
}

/// True if `connection` may receive `property` of an entity owned by `owner`.
pub(crate) fn visible_to(
    property: &ReplicatedProperty,
    connection: ConnectionId,
    owner: Option<ConnectionId>,
) -> bool {
    let is_owner = owner == Some(connection);
    match property.condition {
        PropertyCondition::All | PropertyCondition::InitialOnly => true,
        PropertyCondition::OwnerOnly => is_owner,
        PropertyCondition::SkipOwner => !is_owner,
    }
}

/// The record `tracked` needs this tick, if any.
pub(crate) fn pending_record(
    id: NetId,
    tracked: &Tracked,
    connection: ConnectionId,
    entity: Option<&ReplicatedEntity>,
) -> Option<Record> {
    match (tracked.phase, entity) {
        (Phase::Leaving, _) => Some(Record::Despawn { id }),
        (_, None) => None,
        (Phase::Spawning { .. }, Some(e)) => Some(spawn_record(connection, e)),
        (Phase::Live, Some(e)) => update_record(tracked, connection, e),
    }
}

fn spawn_record(connection: ConnectionId, e: &ReplicatedEntity) -> Record {
    let props = e
        .properties
        .iter()
        .filter(|p| visible_to(p, connection, e.owner))
        .map(to_prop_value)
        .collect();
    Record::Spawn {
        id: e.id,
        archetype: e.archetype.clone(),
        props,
    }
}

/// Changed properties since the acknowledged baseline. Initial-only ones are sent only until
/// the client has them once (normally in the spawn itself).
fn update_record(
    tracked: &Tracked,
    connection: ConnectionId,
    e: &ReplicatedEntity,
) -> Option<Record> {
    let props: Vec<PropValue> = e
        .properties
        .iter()
        .filter(|p| visible_to(p, connection, e.owner))
        .filter(|p| needs_sending(tracked, p))
        .map(to_prop_value)
        .collect();
    (!props.is_empty()).then_some(Record::Update { id: e.id, props })
}

fn needs_sending(tracked: &Tracked, p: &ReplicatedProperty) -> bool {
    match tracked.acked.get(&p.id) {
        None => true,
        Some(_) if p.condition == PropertyCondition::InitialOnly => false,
        Some(a) => a.value != p.value,
    }
}

fn to_prop_value(p: &ReplicatedProperty) -> PropValue {
    PropValue {
        id: p.id,
        value: p.value.clone(),
    }
}
