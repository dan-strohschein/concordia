//! The types the replication core and its sources share.

use bytes::Bytes;
use concordia_net_wire::Quantize;

/// An entity's network id: assigned by the server, the same on every client, never reused
/// within a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NetId(pub u32);

/// One client connection on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnectionId(pub u32);

/// A replicated property within an entity, stable for the session (component and field index).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropertyId(pub u16);

/// Who receives a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropertyCondition {
    /// Every connection the entity is relevant to.
    All,
    /// Only the owning connection.
    OwnerOnly,
    /// Every relevant connection except the owner (the owner predicts it).
    SkipOwner,
    /// Sent once, when the entity first becomes relevant.
    InitialOnly,
}

/// One replicated property's current state.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplicatedProperty {
    /// Its id.
    pub id: PropertyId,
    /// Its value as `concordia-reflect` canonical wire bytes.
    pub value: Bytes,
    /// The tick it last changed (from Terra's change ticks).
    pub changed_tick: u64,
    /// Who receives it.
    pub condition: PropertyCondition,
    /// How it is squeezed onto the wire.
    pub quantize: Quantize,
}

/// One replicated entity's current state.
#[derive(Clone, Debug, PartialEq)]
pub struct ReplicatedEntity {
    /// Its network id.
    pub id: NetId,
    /// The connection that owns it, if any.
    pub owner: Option<ConnectionId>,
    /// Its world position, for distance relevance and priority.
    pub position: [f32; 3],
    /// Its prefab or type name, sent on spawn so the client can create it.
    pub archetype: String,
    /// Its replicated properties, in `PropertyId` order.
    pub properties: Vec<ReplicatedProperty>,
}

/// The world as replication sees it (implemented over Terra in wave 2, by fixtures in tests).
pub trait ReplicationSource {
    /// The current simulation tick.
    fn tick(&self) -> u64;
    /// Every replicated entity, in `NetId` order.
    fn entities(&self) -> Vec<ReplicatedEntity>;
}

/// Decides whether an entity is relevant to a connection (always, owner only, distance, custom).
pub trait Relevance: Send + Sync {
    /// True if `connection`, whose viewpoint is at `viewer`, should receive `entity`.
    fn is_relevant(
        &self,
        connection: ConnectionId,
        viewer: [f32; 3],
        entity: &ReplicatedEntity,
    ) -> bool;

    /// A radius beyond which (by [`Relevance::distance`]) no entity the connection doesn't own is
    /// ever relevant, if the rule has one; the replicator then checks only entities in nearby grid
    /// cells plus owned and already-tracked ones.
    fn radius(&self) -> Option<f32> {
        None
    }

    /// The distance this rule measures from a viewer to a position (straight-line by default).
    fn distance(&self, viewer: [f32; 3], position: [f32; 3]) -> f32 {
        crate::relevance::distance_squared(viewer, position).sqrt()
    }
}

/// The bytes one connection may receive per tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// Bytes per tick, at least 64.
    pub bytes_per_tick: u32,
}

impl Budget {
    /// A budget of `bytes_per_tick`; errors below 64 bytes.
    pub fn new(bytes_per_tick: u32) -> Result<Self, crate::ReplicationError> {
        if bytes_per_tick < 64 {
            return Err(crate::ReplicationError::Invalid(format!(
                "a budget of {bytes_per_tick} bytes per tick is below the 64-byte minimum"
            )));
        }
        Ok(Self { bytes_per_tick })
    }
}
