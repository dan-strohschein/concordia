//! The module's error type.

use thiserror::Error;

/// Something the network engine module refused or failed to do.
#[derive(Debug, Error)]
pub enum NetEngineError {
    /// A configuration value is out of range or inconsistent.
    #[error("invalid [net] configuration: {0}")]
    Config(String),
    /// A type's networking marks are inconsistent (e.g. a replicated presentation component).
    #[error("invalid networking marks: {0}")]
    Marks(String),
    /// A schedule's role tags contradict its access.
    #[error("invalid role tags: {0}")]
    Roles(String),
    /// An RPC was refused (validation, ownership, unknown type).
    #[error("rpc refused: {0}")]
    Rpc(String),
    /// A world read or write failed.
    #[error("world: {0}")]
    World(String),
    /// The transport or session failed.
    #[error(transparent)]
    Net(#[from] concordia_net::NetError),
    /// Replication failed.
    #[error(transparent)]
    Replication(#[from] concordia_replication::ReplicationError),
    /// The wire codec failed.
    #[error(transparent)]
    Wire(#[from] concordia_net_wire::WireError),
}
