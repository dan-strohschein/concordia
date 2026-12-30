//! One connection's replication state: what is relevant, what was acknowledged, what is in flight.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;

use super::capture::Captured;
use super::explain::LastTick;
use super::packet::{PropValue, Record};
use crate::{Budget, ConnectionId, NetId, PropertyCondition, PropertyId, ReplicatedProperty};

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

/// The value the client was last sent for a property.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SentValue {
    pub(crate) value: Bytes,
    /// The first packet of the unbroken run of packets that carried this value.
    pub(crate) since: u64,
    /// The last packet that carried it.
    pub(crate) last: u64,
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
    /// Properties the client may hold, with what it was last sent for each.
    pub(crate) on_client: BTreeMap<PropertyId, SentValue>,
    /// The packet that last told the client to drop each property.
    pub(crate) cleared_at: BTreeMap<PropertyId, u64>,
    /// The last diff found nothing to send (a dormant, settled entity is skipped outright).
    pub(crate) settled: bool,
}

impl Tracked {
    /// True for a live entity whose last diff was empty.
    pub(crate) fn is_settled(&self) -> bool {
        self.phase == Phase::Live && self.settled
    }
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
    Update {
        props: Vec<PropValue>,
        cleared: Vec<PropertyId>,
    },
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
    /// What the last built packet sent, held back and skipped, for `Replicator::explain`.
    pub(crate) last: LastTick,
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
            last: LastTick::default(),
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
                on_client: BTreeMap::new(),
                cleared_at: BTreeMap::new(),
                settled: false,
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
                t.on_client.clear();
                t.cleared_at.clear();
                t.settled = false;
            }
        }
    }

    /// Takes the next packet sequence number.
    pub(crate) fn take_sequence(&mut self) -> u64 {
        let s = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        s
    }

    /// Notes what a sent record told the client: which properties it now may hold or must drop.
    /// A dropped property's baseline is forgotten at once, so a property that comes back is
    /// always sent again.
    pub(crate) fn note_record_sent(&mut self, sequence: u64, record: &Record) {
        let Some(t) = self.tracked.get_mut(&record.id()) else {
            return;
        };
        match record {
            Record::Spawn { props, .. } => note_values(t, sequence, props),
            Record::Update { props, cleared, .. } => {
                note_values(t, sequence, props);
                for c in cleared {
                    t.cleared_at.insert(*c, sequence);
                    t.acked.remove(c);
                }
            }
            Record::Despawn { .. } => {}
        }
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
                merge_acked(t, sequence, props);
            }
            SentKind::Update { props, cleared } => {
                merge_acked(t, sequence, props);
                for c in cleared {
                    if t.on_client.get(&c).is_some_and(|s| s.last < sequence) {
                        t.on_client.remove(&c);
                    }
                }
            }
            SentKind::Despawn => {
                if t.phase == Phase::Leaving {
                    self.tracked.remove(&record.id);
                }
            }
        }
    }
}

fn note_values(t: &mut Tracked, sequence: u64, props: &[PropValue]) {
    for p in props {
        let since = match t.on_client.get(&p.id) {
            Some(sent) if sent.value == p.value => sent.since,
            _ => sequence,
        };
        t.on_client.insert(
            p.id,
            SentValue {
                value: p.value.clone(),
                since,
                last: sequence,
            },
        );
    }
}

/// Takes acknowledged values as the baseline, unless a newer value or a later clear supersedes.
fn merge_acked(t: &mut Tracked, sequence: u64, props: Vec<PropValue>) {
    for p in props {
        let cleared_later = t.cleared_at.get(&p.id).is_some_and(|&c| c > sequence);
        let newer = t.acked.get(&p.id).is_none_or(|a| a.sequence < sequence);
        if newer && !cleared_later {
            t.acked.insert(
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
    entity: Option<&Captured>,
) -> Option<Record> {
    match (tracked.phase, entity) {
        (Phase::Leaving, _) => Some(Record::Despawn { id }),
        (_, None) => None,
        (Phase::Spawning { .. }, Some(e)) => Some(spawn_record(connection, e)),
        (Phase::Live, Some(e)) => update_record(tracked, connection, e),
    }
}

fn spawn_record(connection: ConnectionId, e: &Captured) -> Record {
    let props = visible(connection, e).map(to_prop_value).collect();
    Record::Spawn {
        id: e.entity.id,
        archetype: e.entity.archetype.clone(),
        props,
    }
}

/// Changed properties since the acknowledged baseline, plus those the client holds but may no
/// longer see. Initial-only ones are sent only until the client has them once.
fn update_record(tracked: &Tracked, connection: ConnectionId, e: &Captured) -> Option<Record> {
    let shown: BTreeSet<PropertyId> = visible(connection, e).map(|(p, _)| p.id).collect();
    let props: Vec<PropValue> = visible(connection, e)
        .filter(|(p, _)| needs_sending(tracked, p))
        .map(to_prop_value)
        .collect();
    let cleared: Vec<PropertyId> = tracked
        .on_client
        .keys()
        .filter(|id| !shown.contains(id))
        .copied()
        .collect();
    (!props.is_empty() || !cleared.is_empty()).then_some(Record::Update {
        id: e.entity.id,
        props,
        cleared,
    })
}

/// The properties `connection` may receive, each with the bytes it travels as.
fn visible<'a>(
    connection: ConnectionId,
    e: &'a Captured,
) -> impl Iterator<Item = (&'a ReplicatedProperty, &'a (Bytes, bool))> + 'a {
    let owner = e.entity.owner;
    e.entity
        .properties
        .iter()
        .zip(&e.wire)
        .filter(move |(p, _)| visible_to(p, connection, owner))
}

/// True until the client acknowledges a packet carrying the current value. One that changed and
/// changed back is sent again: the client may have taken the value in between.
fn needs_sending(tracked: &Tracked, p: &ReplicatedProperty) -> bool {
    match tracked.acked.get(&p.id) {
        None => true,
        Some(_) if p.condition == PropertyCondition::InitialOnly => false,
        Some(a) if a.value != p.value => true,
        Some(a) => tracked
            .on_client
            .get(&p.id)
            .is_some_and(|sent| sent.value != p.value || a.sequence < sent.since),
    }
}

fn to_prop_value((p, (wire, packed)): (&ReplicatedProperty, &(Bytes, bool))) -> PropValue {
    PropValue {
        id: p.id,
        value: p.value.clone(),
        wire: wire.clone(),
        packed: *packed,
    }
}
