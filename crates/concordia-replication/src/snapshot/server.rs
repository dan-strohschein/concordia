//! The server side: connections, relevance refresh, prioritised packing and acknowledgements.

use std::collections::{BTreeMap, BTreeSet};

use super::capture::{Activity, Frame};
use super::explain::{
    EntityBytes, LastTick, PacketBreakdown, PropertyBytes, RecordKind, Visibility,
};
use super::packet::{self, Record};
use super::tracking::{ConnectionState, Phase, SentKind, SentRecord, pending_record};
use crate::priority::{Candidate, PriorityWeights, distance, order_by_priority};
use bytes::Bytes;
use concordia_net_wire::Quantize;

use crate::{
    Budget, ConnectionId, NetId, PropertyId, Relevance, ReplicationError, ReplicationSource,
    RuleTable,
};

/// The server's replication state for every connection.
#[derive(Clone, Debug, Default)]
pub struct Replicator {
    connections: BTreeMap<ConnectionId, ConnectionState>,
    weights: PriorityWeights,
    rules: RuleTable,
    activity: Activity,
    breakdowns: BTreeMap<ConnectionId, PacketBreakdown>,
}

impl Replicator {
    /// A replicator with the default priority weights, no rule table, dormancy off and no
    /// connections.
    pub fn new() -> Self {
        Self::default()
    }

    /// A replicator with `weights`; errors if they don't validate.
    pub fn with_weights(weights: PriorityWeights) -> Result<Self, ReplicationError> {
        weights.validate()?;
        Ok(Self {
            weights,
            ..Self::default()
        })
    }

    /// Bit-packs quantized values by `rules` (`PropertyId` to quantize rule), which the clients
    /// must share (`ClientReplica::with_rules`); errors on an invalid or repeated rule.
    pub fn with_rules(
        mut self,
        rules: impl IntoIterator<Item = (PropertyId, Quantize)>,
    ) -> Result<Self, ReplicationError> {
        self.rules = RuleTable::new(rules)?;
        Ok(self)
    }

    /// Entities unchanged for `after_ticks` ticks go dormant (0, the default, turns it off).
    pub fn with_dormancy(mut self, after_ticks: u32) -> Self {
        self.activity.set_after(after_ticks);
        self
    }

    /// Changes the dormancy setting (0 turns it off).
    pub fn set_dormancy(&mut self, after_ticks: u32) {
        self.activity.set_after(after_ticks);
    }

    /// The dormancy setting (0: off).
    pub fn dormancy(&self) -> u32 {
        self.activity.after()
    }

    /// The priority weights in use.
    pub fn weights(&self) -> PriorityWeights {
        self.weights
    }

    /// The rule table in use.
    pub fn rules(&self) -> &RuleTable {
        &self.rules
    }

    /// Adds a connection; errors if it already exists or `viewer` isn't finite.
    pub fn add_connection(
        &mut self,
        connection: ConnectionId,
        budget: Budget,
        viewer: [f32; 3],
    ) -> Result<(), ReplicationError> {
        validate_budget(budget)?;
        validate_viewer(viewer)?;
        if self.connections.contains_key(&connection) {
            return Err(ReplicationError::Invalid(format!(
                "connection {connection:?} already exists"
            )));
        }
        let state = ConnectionState::new(connection, budget, viewer);
        self.connections.insert(connection, state);
        Ok(())
    }

    /// Removes a connection and everything tracked for it.
    pub fn remove_connection(&mut self, connection: ConnectionId) -> Result<(), ReplicationError> {
        self.breakdowns.remove(&connection);
        self.connections
            .remove(&connection)
            .map(|_| ())
            .ok_or(ReplicationError::UnknownConnection(connection))
    }

    /// Moves a connection's viewpoint; errors unless `viewer` is finite.
    pub fn set_viewer(
        &mut self,
        connection: ConnectionId,
        viewer: [f32; 3],
    ) -> Result<(), ReplicationError> {
        validate_viewer(viewer)?;
        self.connection_mut(connection)?.viewer = viewer;
        Ok(())
    }

    /// A connection's viewpoint.
    pub fn viewer(&self, connection: ConnectionId) -> Result<[f32; 3], ReplicationError> {
        Ok(self.connection(connection)?.viewer)
    }

    /// Changes a connection's byte budget.
    pub fn set_budget(
        &mut self,
        connection: ConnectionId,
        budget: Budget,
    ) -> Result<(), ReplicationError> {
        validate_budget(budget)?;
        self.connection_mut(connection)?.budget = budget;
        Ok(())
    }

    /// A connection's byte budget.
    pub fn budget(&self, connection: ConnectionId) -> Result<Budget, ReplicationError> {
        Ok(self.connection(connection)?.budget)
    }

    /// Every connection, in id order.
    pub fn connections(&self) -> Vec<ConnectionId> {
        self.connections.keys().copied().collect()
    }

    /// The entities currently relevant to a connection (spawning or live), in id order.
    pub fn relevant_entities(
        &self,
        connection: ConnectionId,
    ) -> Result<Vec<NetId>, ReplicationError> {
        let state = self.connection(connection)?;
        Ok(state
            .tracked
            .iter()
            .filter(|(_, t)| t.phase != Phase::Leaving)
            .map(|(id, _)| *id)
            .collect())
    }

    /// Builds this tick's packet for one connection, never larger than its budget (except a
    /// lone spawn whose id and archetype alone don't fit an empty packet).
    pub fn build_packet(
        &mut self,
        connection: ConnectionId,
        source: &dyn ReplicationSource,
        relevance: &dyn Relevance,
    ) -> Result<Vec<u8>, ReplicationError> {
        self.connection(connection)?;
        let frame = Frame::capture(source, &self.rules, relevance.radius())?;
        self.activity.observe(&frame);
        let (weights, activity) = (self.weights, &self.activity);
        let state = self
            .connections
            .get_mut(&connection)
            .ok_or(ReplicationError::UnknownConnection(connection))?;
        let (bytes, breakdown) = build_for(state, &frame, activity, relevance, &weights);
        self.breakdowns.insert(connection, breakdown);
        Ok(bytes)
    }

    /// Builds this tick's packet for every connection, reading the world once.
    pub fn build_all(
        &mut self,
        source: &dyn ReplicationSource,
        relevance: &dyn Relevance,
    ) -> Result<Vec<(ConnectionId, Vec<u8>)>, ReplicationError> {
        let frame = Frame::capture(source, &self.rules, relevance.radius())?;
        self.activity.observe(&frame);
        let (weights, activity) = (self.weights, &self.activity);
        let mut out = Vec::with_capacity(self.connections.len());
        for (id, state) in &mut self.connections {
            let (bytes, breakdown) = build_for(state, &frame, activity, relevance, &weights);
            self.breakdowns.insert(*id, breakdown);
            out.push((*id, bytes));
        }
        Ok(out)
    }

    /// What the last packet built for `connection` spent, by entity and property.
    pub fn last_breakdown(
        &self,
        connection: ConnectionId,
    ) -> Result<Option<&PacketBreakdown>, ReplicationError> {
        self.connection(connection)?;
        Ok(self.breakdowns.get(&connection))
    }

    /// Every property value `connection` acknowledged for its live entities, as
    /// `(entity, property, acknowledged packet, value)` sorted by entity then property.
    pub fn acked_baseline(
        &self,
        connection: ConnectionId,
    ) -> Result<Vec<(NetId, PropertyId, u64, Bytes)>, ReplicationError> {
        let state = self.connection(connection)?;
        Ok(state
            .tracked
            .iter()
            .filter(|(_, t)| t.phase == Phase::Live)
            .flat_map(|(id, t)| {
                t.acked
                    .iter()
                    .map(move |(p, a)| (*id, *p, a.sequence, a.value.clone()))
            })
            .collect())
    }

    /// Why `connection` does or doesn't see `id`, as of the last packet built for it;
    /// `relevance` is the rule those packets used (for its distance measure and radius).
    pub fn explain(
        &self,
        connection: ConnectionId,
        id: NetId,
        relevance: &dyn Relevance,
    ) -> Result<Visibility, ReplicationError> {
        let state = self.connection(connection)?;
        let Some(position) = self.activity.position(id) else {
            return Ok(Visibility::Unknown);
        };
        let tracked = state.tracked.get(&id).filter(|t| t.phase != Phase::Leaving);
        let Some(t) = tracked else {
            return Ok(Visibility::NotRelevant {
                distance: relevance.distance(state.viewer, position),
                radius: relevance.radius(),
            });
        };
        let last = &state.last;
        Ok(if last.over_budget.contains(&id) {
            Visibility::OverBudget
        } else if let Some(&priority) = last.starved.get(&id) {
            Visibility::Starved { priority }
        } else if self.activity.is_dormant(id) && t.is_settled() {
            Visibility::Dormant
        } else {
            Visibility::Sent
        })
    }

    /// Applies a connection's acknowledgement of packet `sequence`, advancing its baselines.
    /// Errors for a sequence never sent; an already applied or forgotten one is ignored.
    pub fn ack(&mut self, connection: ConnectionId, sequence: u64) -> Result<(), ReplicationError> {
        let state = self.connection_mut(connection)?;
        if sequence >= state.next_sequence {
            return Err(ReplicationError::Invalid(format!(
                "ack for packet {sequence}, but only {} were sent",
                state.next_sequence
            )));
        }
        state.apply_ack(sequence);
        Ok(())
    }

    fn connection(&self, id: ConnectionId) -> Result<&ConnectionState, ReplicationError> {
        self.connections
            .get(&id)
            .ok_or(ReplicationError::UnknownConnection(id))
    }

    fn connection_mut(
        &mut self,
        id: ConnectionId,
    ) -> Result<&mut ConnectionState, ReplicationError> {
        self.connections
            .get_mut(&id)
            .ok_or(ReplicationError::UnknownConnection(id))
    }
}

fn validate_viewer(viewer: [f32; 3]) -> Result<(), ReplicationError> {
    if viewer.iter().all(|c| c.is_finite()) {
        return Ok(());
    }
    Err(ReplicationError::Invalid(format!(
        "viewer position {viewer:?} is not finite"
    )))
}

fn validate_budget(budget: Budget) -> Result<(), ReplicationError> {
    Budget::new(budget.bytes_per_tick).map(|_| ())
}

/// What packing one connection's tick produced.
struct Packed {
    encoded: Vec<Vec<u8>>,
    sent: Vec<Record>,
    starved: BTreeMap<NetId, f32>,
    over_budget: BTreeSet<NetId>,
}

/// One connection's tick: refresh relevance, prioritise, pack within budget, record.
fn build_for(
    state: &mut ConnectionState,
    frame: &Frame,
    activity: &Activity,
    relevance: &dyn Relevance,
    weights: &PriorityWeights,
) -> (Vec<u8>, PacketBreakdown) {
    refresh_relevance(state, frame, relevance);
    let (mut candidates, mut records) = collect_candidates(state, frame, activity, weights);
    order_by_priority(&mut candidates);
    let sequence = state.take_sequence();
    let header = packet::encode_header(sequence, frame.tick);
    let header_len = header.len();
    let budget = state.budget.bytes_per_tick as usize;
    let packed = pack(&candidates, &mut records, header_len, budget);
    let bytes = packet::assemble(header, &packed.encoded);
    debug_assert!(bytes.len() <= budget || packed.sent.len() == 1);
    let breakdown = breakdown_of(sequence, frame, &packed, bytes.len());
    note_sent(state, &packed.sent, activity);
    for record in &packed.sent {
        state.note_record_sent(sequence, record);
    }
    state.last = LastTick {
        starved: packed.starved,
        over_budget: packed.over_budget,
    };
    let sent_records = packed
        .sent
        .into_iter()
        .map(|r| to_sent_record(state, r))
        .collect();
    state.remember(sequence, sent_records);
    (bytes, breakdown)
}

/// Starts tracking newly relevant entities and ends tracking of irrelevant or vanished ones.
/// With a radius, only entities near the viewer, owned or already tracked are checked.
fn refresh_relevance(state: &mut ConnectionState, frame: &Frame, relevance: &dyn Relevance) {
    let tracked = state.tracked.keys().copied().collect::<Vec<_>>();
    let considered = frame.considered(
        state.id,
        state.viewer,
        relevance.radius(),
        tracked.into_iter(),
    );
    for id in considered {
        let is_tracked = state
            .tracked
            .get(&id)
            .is_some_and(|t| t.phase != Phase::Leaving);
        let relevant = frame
            .entities
            .get(&id)
            .is_some_and(|c| relevance.is_relevant(state.id, state.viewer, &c.entity));
        if relevant && !is_tracked {
            state.begin_tracking(id);
        } else if !relevant && is_tracked {
            state.end_tracking(id);
        }
    }
}

/// Every tracked entity with something to send, with its priority and pending record. A
/// dormant entity whose last diff was empty is skipped with one lookup.
fn collect_candidates(
    state: &mut ConnectionState,
    frame: &Frame,
    activity: &Activity,
    weights: &PriorityWeights,
) -> (Vec<Candidate>, BTreeMap<NetId, Record>) {
    let mut candidates = Vec::new();
    let mut records = BTreeMap::new();
    let (connection, viewer) = (state.id, state.viewer);
    for (id, t) in &mut state.tracked {
        if t.is_settled() && activity.is_dormant(*id) {
            continue;
        }
        let entity = frame.entities.get(id);
        let record = pending_record(*id, t, connection, entity);
        t.settled = record.is_none();
        let Some(record) = record else {
            continue;
        };
        let base = match entity {
            Some(c) if t.phase != Phase::Leaving => weights.base_weight(
                c.entity.owner == Some(connection),
                distance(viewer, c.entity.position),
            ),
            _ => weights.near,
        };
        let priority = base + weights.starvation_weight(t.starvation);
        candidates.push(Candidate { id: *id, priority });
        records.insert(*id, record);
    }
    (candidates, records)
}

/// Writes records in priority order while they fit; notes what waited and why.
fn pack(
    order: &[Candidate],
    records: &mut BTreeMap<NetId, Record>,
    header_len: usize,
    budget: usize,
) -> Packed {
    let full_room = budget.saturating_sub(header_len + packet::END_LEN);
    let mut room = full_room;
    let mut packed = Packed {
        encoded: Vec::new(),
        sent: Vec::new(),
        starved: BTreeMap::new(),
        over_budget: BTreeSet::new(),
    };
    for c in order {
        let Some(record) = records.remove(&c.id) else {
            continue;
        };
        if let Some((bytes, kept)) = packet::encode_within(&record, room) {
            room -= bytes.len();
            packed.encoded.push(bytes);
            packed.sent.push(kept);
        } else if packet::encode_within(&record, full_room).is_some() {
            packed.starved.insert(c.id, c.priority);
        } else if let Some((bytes, kept)) = lone_spawn(&packed, &record) {
            room = 0;
            packed.encoded.push(bytes);
            packed.sent.push(kept);
        } else {
            packed.over_budget.insert(c.id);
        }
    }
    packed
}

/// A spawn too big for any packet goes out bare and alone, when it is first in the packet.
fn lone_spawn(packed: &Packed, record: &Record) -> Option<(Vec<u8>, Record)> {
    if !packed.sent.is_empty() {
        return None;
    }
    packet::bare_spawn(record)
}

/// Resets starvation for what was sent and grows it for everything else tracked (skipping
/// dormant settled entities, which cost nothing).
fn note_sent(state: &mut ConnectionState, sent: &[Record], activity: &Activity) {
    let sent_ids: BTreeSet<NetId> = sent.iter().map(Record::id).collect();
    for (id, t) in &mut state.tracked {
        if sent_ids.contains(id) {
            t.starvation = 0;
            if let Phase::Spawning { sent } = &mut t.phase {
                *sent = true;
            }
        } else if !(t.is_settled() && activity.is_dormant(*id)) {
            t.starvation = t.starvation.saturating_add(1);
        }
    }
}

fn to_sent_record(state: &ConnectionState, record: Record) -> SentRecord {
    let id = record.id();
    let generation = state.tracked.get(&id).map_or(0, |t| t.generation);
    let kind = match record {
        Record::Spawn { props, .. } => SentKind::Spawn(props),
        Record::Update { props, cleared, .. } => SentKind::Update { props, cleared },
        Record::Despawn { .. } => SentKind::Despawn,
    };
    SentRecord {
        id,
        generation,
        kind,
    }
}

fn breakdown_of(sequence: u64, frame: &Frame, packed: &Packed, total: usize) -> PacketBreakdown {
    let entities: Vec<EntityBytes> = packed
        .sent
        .iter()
        .zip(&packed.encoded)
        .map(|(record, bytes)| entity_bytes(frame, record, bytes.len()))
        .collect();
    let records: usize = packed.encoded.iter().map(Vec::len).sum();
    PacketBreakdown {
        sequence,
        tick: frame.tick,
        total_bytes: to_u32(total),
        overhead_bytes: to_u32(total.saturating_sub(records)),
        entities,
    }
}

fn entity_bytes(frame: &Frame, record: &Record, len: usize) -> EntityBytes {
    let id = record.id();
    let archetype = frame
        .entities
        .get(&id)
        .map(|c| c.entity.archetype.clone())
        .unwrap_or_default();
    let (kind, props) = match record {
        Record::Spawn { props, .. } => (RecordKind::Spawn, props.as_slice()),
        Record::Update { props, .. } => (RecordKind::Update, props.as_slice()),
        Record::Despawn { .. } => (RecordKind::Despawn, &[][..]),
    };
    EntityBytes {
        id,
        archetype,
        kind,
        bytes: to_u32(len),
        properties: props
            .iter()
            .map(|p| PropertyBytes {
                id: p.id,
                bytes: to_u32(packet::prop_len(p)),
            })
            .collect(),
    }
}

fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
