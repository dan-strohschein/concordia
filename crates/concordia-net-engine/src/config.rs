//! The `[net]` section of `concordia.toml`, and the channel layout every role shares.

use concordia_net::{ChannelId, ChannelTable, Delivery};
use serde::{Deserialize, Serialize};

use crate::NetEngineError;

/// Which side of a session this engine is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetRole {
    /// One machine, no network: exactly today's engine and world hashes.
    #[default]
    Standalone,
    /// The authority: runs the simulation and replicates it.
    Server,
    /// A player: sends RPCs and shows what the server replicates.
    Client,
}

/// `[net]` in `concordia.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetSection {
    /// This engine's role.
    pub role: NetRole,
    /// The server's listen address (`server`).
    pub bind: String,
    /// The server to join (`client`).
    pub connect: String,
    /// Players the server admits (1–255).
    pub max_players: u16,
    /// Bytes each connection may receive per tick (at least 64).
    pub budget_bytes_per_tick: u32,
    /// Distance relevance radius in metres; the owner's entities are always relevant.
    pub relevance_radius: f32,
    /// Ticks without change before an entity goes dormant (0 turns dormancy off).
    pub dormant_after_ticks: u32,
    /// Ticks between world-hash checkpoints sent to clients (0 turns them off).
    pub checkpoint_every: u32,
    /// Seconds a dropped player's slot is held for a reconnect.
    pub reconnect_grace_secs: u32,
    /// The server's certificate (DER), relative to the project: the server writes it, a client
    /// pins exactly it.
    pub pin_file: String,
}

impl Default for NetSection {
    fn default() -> Self {
        Self {
            role: NetRole::Standalone,
            bind: "0.0.0.0:7777".into(),
            connect: "127.0.0.1:7777".into(),
            max_players: 4,
            budget_bytes_per_tick: 1200,
            relevance_radius: 60.0,
            dormant_after_ticks: 60,
            checkpoint_every: 60,
            reconnect_grace_secs: 30,
            pin_file: ".concordia/net/server.cert.der".into(),
        }
    }
}

impl NetSection {
    /// Checks every value; the error names the field and its allowed range.
    pub fn check(&self) -> Result<(), NetEngineError> {
        let bad = |msg: String| Err(NetEngineError::Config(msg));
        if !(1..=255).contains(&self.max_players) {
            return bad(format!(
                "max_players must be 1–255, got {}",
                self.max_players
            ));
        }
        if self.budget_bytes_per_tick < 64 {
            return bad(format!(
                "budget_bytes_per_tick must be at least 64, got {}",
                self.budget_bytes_per_tick
            ));
        }
        if !(self.relevance_radius.is_finite() && self.relevance_radius > 0.0) {
            return bad(format!(
                "relevance_radius must be a positive number, got {}",
                self.relevance_radius
            ));
        }
        if self.reconnect_grace_secs == 0 || self.reconnect_grace_secs > 24 * 60 * 60 {
            return bad(format!(
                "reconnect_grace_secs must be 1–86400, got {}",
                self.reconnect_grace_secs
            ));
        }
        if self.pin_file.trim().is_empty() {
            return bad("pin_file must name a file".into());
        }
        match self.role {
            NetRole::Server if self.bind.parse::<std::net::SocketAddr>().is_err() => bad(format!(
                "bind {:?} is not an address like 0.0.0.0:7777",
                self.bind
            )),
            NetRole::Client if self.connect.parse::<std::net::SocketAddr>().is_err() => {
                bad(format!(
                    "connect {:?} is not an address like 127.0.0.1:7777",
                    self.connect
                ))
            }
            _ => Ok(()),
        }
    }
}

/// The network protocol version peers must share (in the build identity).
pub const PROTOCOL: u32 = 1;

/// The session's control channel (joins, tokens, the join snapshot).
pub const CONTROL: ChannelId = ChannelId(0);
/// Reliable, ordered RPCs.
pub const RPC_RELIABLE: ChannelId = ChannelId(1);
/// Unreliable RPCs.
pub const RPC_UNRELIABLE: ChannelId = ChannelId(2);
/// Replication packets, server to client (unreliable).
pub const SNAPSHOTS: ChannelId = ChannelId(3);
/// Snapshot acks, client to server (unreliable).
pub const ACKS: ChannelId = ChannelId(4);
/// World-hash checkpoints and mismatch reports (reliable).
pub const CHECKS: ChannelId = ChannelId(5);

/// The channel table every role uses.
pub fn channels() -> Result<ChannelTable, NetEngineError> {
    Ok(ChannelTable::new([
        (CONTROL, Delivery::ReliableOrdered),
        (RPC_RELIABLE, Delivery::ReliableOrdered),
        (RPC_UNRELIABLE, Delivery::Unreliable),
        (SNAPSHOTS, Delivery::Unreliable),
        (ACKS, Delivery::Unreliable),
        (CHECKS, Delivery::ReliableOrdered),
    ])?)
}
