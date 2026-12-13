//! Per-connection snapshots and deltas against the last acknowledged baseline (M22 22.1d).
//!
//! The server's [`Replicator`] keeps, per connection, the viewer, the entities relevant to it,
//! the property values that connection has acknowledged and the packets still unacknowledged.
//! Each packet carries only what differs from the acknowledged baseline, so a lost packet is
//! simply superseded by the next one. The client's [`ClientReplica`] applies packets in any
//! order and hands back the sequence numbers to acknowledge.

mod client;
mod packet;
mod server;
mod tracking;

pub use client::{AppliedPacket, ClientEntity, ClientReplica};
pub use packet::FORMAT_VERSION;
pub use server::Replicator;
