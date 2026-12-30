//! What a snapshot message carries before the replication packet: the newest input tick the state
//! includes, and a digest of the player's predicted entities in that state.
//!
//! A packet alone may leave some of a tick's changes out (the budget, an earlier loss), so the client
//! compares its history only when its replica holds exactly the digested state.

use bytes::Bytes;
use concordia_net::session::PlayerId;
use concordia_net_wire::{BitReader, BitWriter, WireError, codec};
use concordia_replication::snapshot::{ClientEntity, ClientReplica};
use concordia_replication::{NetId, PropertyCondition, PropertyId, ReplicatedEntity};

use super::NetPredicted;
use crate::bridge::PropertyTable;
use crate::checks::digest;
use crate::driver::connection_of;
use crate::{NetEngineError, NetOwner};

/// The most bytes a header takes.
pub const MAX_HEADER: usize = 1 + 10 + 8;

/// How far the server is with a player's inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Processed {
    /// The newest client tick whose inputs the state includes.
    pub tick: u64,
    /// Digest of the state of the player's predicted entities.
    pub digest: u64,
}

/// A snapshot message: the header, then `packet`.
pub fn with_header(processed: Option<Processed>, packet: &[u8]) -> Bytes {
    let mut w = BitWriter::new();
    w.write_bytes(&[u8::from(processed.is_some())]);
    if let Some(p) = processed {
        w.write_varint(p.tick);
        w.write_bytes(&p.digest.to_le_bytes());
    }
    w.write_bytes(packet);
    Bytes::from(w.finish())
}

/// Splits a snapshot message into its header and its replication packet.
pub fn split_header(message: &Bytes) -> Result<(Option<Processed>, Bytes), NetEngineError> {
    let mut r = BitReader::new(message);
    let processed = match r.read_bytes(1)?[0] {
        0 => None,
        1 => Some(Processed {
            tick: r.read_varint()?,
            digest: read_u64(&mut r)?,
        }),
        other => {
            return Err(NetEngineError::Wire(WireError::Invalid(format!(
                "unknown snapshot header {other:#04x}"
            ))));
        }
    };
    let packet = message.slice(message.len() - r.remaining_bits() / 8..);
    Ok((processed, packet))
}

fn read_u64(r: &mut BitReader<'_>) -> Result<u64, NetEngineError> {
    let bytes = r.read_bytes(8)?;
    Ok(bytes
        .iter()
        .rev()
        .fold(0, |value, b| (value << 8) | u64::from(*b)))
}

/// Server: the header for `player`, whose inputs are processed up to `tick`.
pub(crate) fn processed_by_server(
    tick: u64,
    player: PlayerId,
    table: &PropertyTable,
    entities: &[ReplicatedEntity],
) -> Processed {
    let mut state = State::default();
    for entity in entities {
        let on = property_of::<NetPredicted>(table)
            .and_then(|id| entity.properties.iter().find(|p| p.id == id))
            .is_some_and(|p| p.value.as_ref() == TRUE);
        if entity.owner != Some(connection_of(player)) || !on {
            continue;
        }
        for p in &entity.properties {
            // Exactly what the client gets: the value as it comes out of the wire's rule.
            match codec::round_trip(&p.value, p.quantize) {
                Ok(value) => state.add(table, entity.id, p.id, &value),
                Err(_) => state.add(table, entity.id, p.id, &p.value),
            }
        }
    }
    Processed {
        tick,
        digest: state.digest(),
    }
}

/// Client: whether `replica` holds exactly the state `processed` is about.
pub(crate) fn processed_matches(
    processed: Processed,
    player: PlayerId,
    table: &PropertyTable,
    replica: &ClientReplica,
) -> bool {
    let mut state = State::default();
    for (net, entity) in replica.entities() {
        if is_predicted_for(player, table, entity) {
            for (id, value) in entity.properties() {
                state.add(table, net, id, value);
            }
        }
    }
    state.digest() == processed.digest
}

/// Client: whether the server lets `player` predict `entity`.
pub(crate) fn is_predicted_for(
    player: PlayerId,
    table: &PropertyTable,
    entity: &ClientEntity,
) -> bool {
    let holds = |id: Option<PropertyId>, value: &[u8]| {
        id.and_then(|id| entity.property(id))
            .is_some_and(|v| v.as_ref() == value)
    };
    holds(property_of::<NetPredicted>(table), TRUE)
        && holds(property_of::<NetOwner>(table), &player.0.to_le_bytes())
}

/// `true` as canonical wire bytes.
const TRUE: &[u8] = &[1];

/// The only property of component `T`.
fn property_of<T: concordia_reflect::Reflect>(table: &PropertyTable) -> Option<PropertyId> {
    let name = T::type_info().name;
    let properties = table.properties();
    properties
        .binary_search_by(|p| p.component.cmp(name))
        .ok()
        .map(|at| properties[at].id)
}

/// Property values gathered for a digest.
#[derive(Default)]
struct State(Vec<u8>);

impl State {
    /// Adds a value both sides have at any moment (not one only sent once, or not to the owner).
    fn add(&mut self, table: &PropertyTable, net: NetId, id: PropertyId, value: &[u8]) {
        let condition = table.property(id).map(|p| p.condition);
        if !matches!(
            condition,
            Some(PropertyCondition::All | PropertyCondition::OwnerOnly)
        ) {
            return;
        }
        self.0.extend(net.0.to_le_bytes());
        self.0.extend(id.0.to_le_bytes());
        self.0.extend((value.len() as u64).to_le_bytes());
        self.0.extend(value);
    }

    fn digest(&self) -> u64 {
        digest(&self.0)
    }
}
