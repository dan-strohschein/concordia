//! Why a connection does or doesn't see an entity, from what the last packet decided (M22 22.2d).

use std::collections::{BTreeMap, BTreeSet};

use crate::{NetId, PropertyId};

/// What one connection sees of one entity, and why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Visibility {
    /// The client has it: it went out in the last packet, or nothing about it is pending.
    Sent,
    /// Outside the relevance rule: `distance` from the viewer, against the rule's `radius`
    /// (`None` for rules without one, such as owner-only or custom rules).
    NotRelevant {
        /// The distance from the viewer, as the rule measures it.
        distance: f32,
        /// The rule's radius, if it has one.
        radius: Option<f32>,
    },
    /// The client has it, but it hasn't changed for a while, so it isn't checked each tick.
    Dormant,
    /// It has changes waiting, but higher-priority entities filled the last packet.
    Starved {
        /// Its priority last tick (it rises each tick it waits).
        priority: f32,
    },
    /// Its next record can't fit even an empty packet within the connection's budget.
    OverBudget,
    /// The entity exists but has no replicated component (decided by the engine bridge).
    NotReplicated,
    /// No such entity in the last replicated frame.
    Unknown,
}

/// What the last packet for one connection decided about each entity it considered.
#[derive(Clone, Debug, Default)]
pub(crate) struct LastTick {
    /// Entities with a pending record that didn't fit, with their priority.
    pub(crate) starved: BTreeMap<NetId, f32>,
    /// Entities whose record can't fit an empty packet.
    pub(crate) over_budget: BTreeSet<NetId>,
}

/// The bytes one packet spent, by entity and property (for bandwidth statistics).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PacketBreakdown {
    /// The packet's sequence number.
    pub sequence: u64,
    /// The server tick it was built on.
    pub tick: u64,
    /// Its whole size in bytes.
    pub total_bytes: u32,
    /// Header and end marker bytes.
    pub overhead_bytes: u32,
    /// One entry per record, in packet order.
    pub entities: Vec<EntityBytes>,
}

/// What one record in a packet cost.
#[derive(Clone, Debug, PartialEq)]
pub struct EntityBytes {
    /// The entity.
    pub id: NetId,
    /// Its archetype (empty for the despawn of an entity already gone).
    pub archetype: String,
    /// The kind of record.
    pub kind: RecordKind,
    /// The record's whole size in bytes, properties included.
    pub bytes: u32,
    /// Bytes per property value carried (id, length and value).
    pub properties: Vec<PropertyBytes>,
}

/// One property's bytes in a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyBytes {
    /// The property.
    pub id: PropertyId,
    /// Its bytes on the wire.
    pub bytes: u32,
}

/// The kind of a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RecordKind {
    /// The entity became relevant.
    Spawn,
    /// Changed (or cleared) properties.
    Update,
    /// The entity left relevance or was removed.
    Despawn,
}
