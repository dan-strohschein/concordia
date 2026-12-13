//! The server side: connections, relevance refresh, prioritised packing and acknowledgements.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use concordia_net_wire::codec;

use super::packet::{self, Record};
use super::tracking::{ConnectionState, Phase, SentKind, SentRecord, pending_record};
use crate::priority::{Candidate, PriorityWeights, distance, order_by_priority};
use crate::{
    Budget, ConnectionId, NetId, Relevance, ReplicatedEntity, ReplicationError, ReplicationSource,
};

/// The server's replication state for every connection.
#[derive(Clone, Debug, Default)]
pub struct Replicator {
    connections: BTreeMap<ConnectionId, ConnectionState>,
    weights: PriorityWeights,
}

/// One tick's world, captured once and validated.
struct World {
    tick: u64,
    entities: BTreeMap<NetId, ReplicatedEntity>,
}

impl Replicator {
    /// A replicator with the default priority weights and no connections.
    pub fn new() -> Self {
        Self::default()
    }

    /// A replicator with `weights`; errors if they don't validate.
    pub fn with_weights(weights: PriorityWeights) -> Result<Self, ReplicationError> {
        weights.validate()?;
        Ok(Self {
            connections: BTreeMap::new(),
            weights,
        })
    }

    /// The priority weights in use.
    pub fn weights(&self) -> PriorityWeights {
        self.weights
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

    /// Builds this tick's packet for one connection, never larger than its budget.
    pub fn build_packet(
        &mut self,
        connection: ConnectionId,
        source: &dyn ReplicationSource,
        relevance: &dyn Relevance,
    ) -> Result<Vec<u8>, ReplicationError> {
        self.connection(connection)?;
        let world = World::capture(source)?;
        let weights = self.weights;
        let state = self.connection_mut(connection)?;
        Ok(build_for(state, &world, relevance, &weights))
    }

    /// Builds this tick's packet for every connection, reading the world once.
    pub fn build_all(
        &mut self,
        source: &dyn ReplicationSource,
        relevance: &dyn Relevance,
    ) -> Result<Vec<(ConnectionId, Vec<u8>)>, ReplicationError> {
        let world = World::capture(source)?;
        let weights = self.weights;
        Ok(self
            .connections
            .iter_mut()
            .map(|(id, state)| (*id, build_for(state, &world, relevance, &weights)))
            .collect())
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

impl World {
    /// Reads the source once and quantizes every value; errors on duplicate net ids,
    /// unordered/duplicate property ids or values their quantize rule can't take.
    fn capture(source: &dyn ReplicationSource) -> Result<Self, ReplicationError> {
        let mut entities = BTreeMap::new();
        for mut e in source.entities() {
            validate_properties(&e)?;
            quantize_values(&mut e)?;
            let id = e.id;
            if entities.insert(id, e).is_some() {
                return Err(ReplicationError::Invalid(format!(
                    "the source listed {id:?} twice"
                )));
            }
        }
        Ok(Self {
            tick: source.tick(),
            entities,
        })
    }
}

/// Replaces each value with what the receiver gets under its rule, so baselines compare and
/// store quantized values (raw values would look changed every tick).
fn quantize_values(e: &mut ReplicatedEntity) -> Result<(), ReplicationError> {
    for p in &mut e.properties {
        let quantized = codec::round_trip(&p.value, p.quantize)?;
        if quantized.as_slice() != p.value.as_ref() {
            p.value = Bytes::from(quantized);
        }
    }
    Ok(())
}

fn validate_properties(e: &ReplicatedEntity) -> Result<(), ReplicationError> {
    let ordered = e.properties.windows(2).all(|w| w[0].id < w[1].id);
    if !ordered {
        return Err(ReplicationError::Invalid(format!(
            "{:?}'s properties are not in strictly ascending PropertyId order",
            e.id
        )));
    }
    Ok(())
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

/// One connection's tick: refresh relevance, prioritise, pack within budget, record.
fn build_for(
    state: &mut ConnectionState,
    world: &World,
    relevance: &dyn Relevance,
    weights: &PriorityWeights,
) -> Vec<u8> {
    refresh_relevance(state, world, relevance);
    let (mut candidates, mut records) = collect_candidates(state, world, weights);
    order_by_priority(&mut candidates);
    let sequence = state.take_sequence();
    let header = packet::encode_header(sequence, world.tick);
    let budget = state.budget.bytes_per_tick as usize;
    let (encoded, sent) = pack(&candidates, &mut records, header.len(), budget);
    let bytes = packet::assemble(header, &encoded);
    debug_assert!(bytes.len() <= budget);
    note_sent(state, &sent);
    let sent_records = sent.into_iter().map(|r| to_sent_record(state, r)).collect();
    state.remember(sequence, sent_records);
    bytes
}

/// Starts tracking newly relevant entities and ends tracking of irrelevant or vanished ones.
fn refresh_relevance(state: &mut ConnectionState, world: &World, relevance: &dyn Relevance) {
    for (id, e) in &world.entities {
        let relevant = relevance.is_relevant(state.id, state.viewer, e);
        let tracked = state
            .tracked
            .get(id)
            .is_some_and(|t| t.phase != Phase::Leaving);
        if relevant && !tracked {
            state.begin_tracking(*id);
        } else if !relevant && tracked {
            state.end_tracking(*id);
        }
    }
    let gone: Vec<NetId> = state
        .tracked
        .keys()
        .filter(|id| !world.entities.contains_key(id))
        .copied()
        .collect();
    for id in gone {
        state.end_tracking(id);
    }
}

/// Every tracked entity with something to send, with its priority and pending record.
fn collect_candidates(
    state: &ConnectionState,
    world: &World,
    weights: &PriorityWeights,
) -> (Vec<Candidate>, BTreeMap<NetId, Record>) {
    let mut candidates = Vec::new();
    let mut records = BTreeMap::new();
    for (id, t) in &state.tracked {
        let entity = world.entities.get(id);
        let Some(record) = pending_record(*id, t, state.id, entity) else {
            continue;
        };
        let base = match entity {
            Some(e) if t.phase != Phase::Leaving => weights.base_weight(
                e.owner == Some(state.id),
                distance(state.viewer, e.position),
            ),
            _ => weights.near,
        };
        let priority = base + weights.starvation_weight(t.starvation);
        candidates.push(Candidate { id: *id, priority });
        records.insert(*id, record);
    }
    (candidates, records)
}

/// Writes records in priority order while they fit; returns their bytes and what was sent.
fn pack(
    order: &[Candidate],
    records: &mut BTreeMap<NetId, Record>,
    header_len: usize,
    budget: usize,
) -> (Vec<Vec<u8>>, Vec<Record>) {
    let mut room = budget.saturating_sub(header_len + packet::END_LEN);
    let mut encoded = Vec::new();
    let mut sent = Vec::new();
    for c in order {
        let Some(record) = records.remove(&c.id) else {
            continue;
        };
        if let Some((bytes, kept)) = packet::encode_within(&record, room) {
            room -= bytes.len();
            encoded.push(bytes);
            sent.push(kept);
        }
    }
    (encoded, sent)
}

/// Resets starvation for what was sent and grows it for everything else tracked.
fn note_sent(state: &mut ConnectionState, sent: &[Record]) {
    let sent_ids: BTreeSet<NetId> = sent.iter().map(record_id).collect();
    for (id, t) in &mut state.tracked {
        if sent_ids.contains(id) {
            t.starvation = 0;
            if let Phase::Spawning { sent } = &mut t.phase {
                *sent = true;
            }
        } else {
            t.starvation = t.starvation.saturating_add(1);
        }
    }
}

fn to_sent_record(state: &ConnectionState, record: Record) -> SentRecord {
    let id = record_id(&record);
    let generation = state.tracked.get(&id).map_or(0, |t| t.generation);
    let kind = match record {
        Record::Spawn { props, .. } => SentKind::Spawn(props),
        Record::Update { props, .. } => SentKind::Update(props),
        Record::Despawn { .. } => SentKind::Despawn,
    };
    SentRecord {
        id,
        generation,
        kind,
    }
}

fn record_id(record: &Record) -> NetId {
    match record {
        Record::Spawn { id, .. } | Record::Update { id, .. } | Record::Despawn { id } => *id,
    }
}
