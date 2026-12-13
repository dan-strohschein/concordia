//! Networking transport for Concordia (M22, ADR-0460): a synchronous, tick-driven [`Transport`]
//! trait with QUIC ([`quic`]), in-memory ([`memory`]) and link-simulating ([`link`])
//! implementations, plus [`session`]s (join, tokens, reconnect, player cap) on top.
//!
//! The fixed-step simulation polls a transport once per tick and never awaits: QUIC runs on its
//! own tokio runtime behind the trait.

mod channels;
mod error;
pub mod link;
pub mod memory;
pub mod quic;
pub mod session;
mod types;

pub use channels::{
    ChannelTable, DEFAULT_MAX_RELIABLE_LEN, MAX_REASON_LEN, MAX_RELIABLE_LEN, MAX_UNRELIABLE_LEN,
};
pub use error::NetError;
pub use types::{ChannelId, Delivery, DisconnectReason, PeerId, Transport, TransportEvent};
