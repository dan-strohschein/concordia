//! The replication core (M22, ADR-0461): which entities and properties each connection gets, as
//! snapshots and deltas against that connection's last acknowledged baseline, within a byte
//! [`Budget`], filtered by [`Relevance`] and ordered by priority.
//!
//! It reads the world through [`ReplicationSource`], so it is tested without Terra; wave 2
//! implements the source over Terra's columns and change ticks.

mod error;
pub mod grid;
pub mod priority;
pub mod relevance;
mod rules;
pub mod snapshot;
mod types;

pub use error::ReplicationError;
pub use rules::RuleTable;
pub use types::{
    Budget, ConnectionId, NetId, PropertyCondition, PropertyId, Relevance, ReplicatedEntity,
    ReplicatedProperty, ReplicationSource,
};
