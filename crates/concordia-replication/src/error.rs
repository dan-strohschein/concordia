//! Replication errors.

/// A replication error; each names what was wrong.
#[derive(Debug, thiserror::Error)]
pub enum ReplicationError {
    /// A setting is out of range.
    #[error("invalid setting: {0}")]
    Invalid(String),
    /// The connection isn't known.
    #[error("unknown connection {0:?}")]
    UnknownConnection(crate::ConnectionId),
    /// A packet didn't decode.
    #[error("bad packet: {0}")]
    Packet(#[from] concordia_net_wire::WireError),
}
