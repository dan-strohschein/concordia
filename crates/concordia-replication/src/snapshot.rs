//! Per-connection snapshots and deltas against the last acknowledged baseline (M22 22.1d).
//!
//! The server's [`Replicator`] keeps, per connection, the viewer, the entities relevant to it,
//! the property values that connection has acknowledged and the packets still unacknowledged.
//! Each packet carries only what differs from the acknowledged baseline, so a lost packet is
//! simply superseded by the next one. The client's [`ClientReplica`] applies packets in any
//! order and hands back the sequence numbers to acknowledge. Dormant entities cost each
//! connection one lookup, and [`Replicator::explain`] says why a connection does or doesn't see
//! an entity.

mod capture;
mod client;
mod explain;
mod packet;
mod server;
mod tracking;

pub use client::{AppliedPacket, ClientEntity, ClientReplica, PacketChanges, STALE_WINDOW};
pub use explain::{EntityBytes, PacketBreakdown, PropertyBytes, RecordKind, Visibility};
pub use packet::{FORMAT_VERSION, MAX_ARCHETYPE_BYTES};
pub use server::Replicator;
