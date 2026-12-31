//! The `[net]` section of `concordia.toml`, and the channel layout every role shares.

use concordia_net::{ChannelId, ChannelTable, Delivery};
use serde::{Deserialize, Serialize};

use crate::NetEngineError;
use crate::simulate::SimulateSection;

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

/// `[net.prediction]` in `concordia.toml` (M22 22.3a, ADR-0462).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PredictionSection {
    /// Client: predict the entities the server marks `NetPredicted` for this player.
    pub enabled: bool,
    /// Client: the most ticks run again after a correction; further behind, the server's state is
    /// shown until it catches up.
    pub max_rerun_ticks: u32,
    /// Client: milliseconds over which what a correction moved is drawn into place (0: at once).
    pub smoothing_ms: u32,
    /// Client: a correction that moves something further than this many metres is shown at once
    /// (a teleport), not smoothed.
    pub snap_distance: f32,
    /// Server: ticks of a player's inputs that may wait before two are taken at once.
    pub input_buffer_ticks: u32,
}

impl Default for PredictionSection {
    fn default() -> Self {
        Self {
            enabled: false,
            max_rerun_ticks: 30,
            smoothing_ms: 100,
            snap_distance: 3.0,
            input_buffer_ticks: 3,
        }
    }
}

/// Errors unless `value` is in `least..=most`; the error names `field`.
pub(crate) fn within(field: &str, value: u32, least: u32, most: u32) -> Result<(), NetEngineError> {
    match (least..=most).contains(&value) {
        true => Ok(()),
        false => Err(NetEngineError::Config(format!(
            "{field} must be {least}–{most}, got {value}"
        ))),
    }
}

impl PredictionSection {
    /// The smoothing time in seconds.
    pub fn smoothing_seconds(&self) -> f32 {
        self.smoothing_ms as f32 / 1000.0
    }

    /// Checks every value; the error names the field and its allowed range.
    pub fn check(&self) -> Result<(), NetEngineError> {
        within("prediction.max_rerun_ticks", self.max_rerun_ticks, 1, 240)?;
        within("prediction.smoothing_ms", self.smoothing_ms, 0, 1000)?;
        if !(0.0..=1000.0).contains(&self.snap_distance) {
            return Err(NetEngineError::Config(format!(
                "prediction.snap_distance must be 0–1000 metres, got {}",
                self.snap_distance
            )));
        }
        within(
            "prediction.input_buffer_ticks",
            self.input_buffer_ticks,
            1,
            16,
        )
    }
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
    /// How far behind the server a client shows what it doesn't predict, in milliseconds (0: every
    /// value at once). Set the same on the server, which bounds what clients say they saw with it.
    pub interpolation_ms: u32,
    /// Server: how long ago a query may find moving bodies where a player saw them, in
    /// milliseconds (0: such a query sees the present).
    pub rewind_cap_ms: u32,
    /// Client-side prediction.
    pub prediction: PredictionSection,
    /// Client: a connection made worse on purpose, to try the game at a distance.
    pub simulate: SimulateSection,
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
            interpolation_ms: 100,
            rewind_cap_ms: 350,
            prediction: PredictionSection::default(),
            simulate: SimulateSection::default(),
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
        within("interpolation_ms", self.interpolation_ms, 0, 1000)?;
        within("rewind_cap_ms", self.rewind_cap_ms, 0, 1000)?;
        self.prediction.check()?;
        self.simulate.check()?;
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
pub const PROTOCOL: u32 = 5;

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
/// Predicted inputs, client to server (unreliable; each message repeats the unprocessed ones).
pub const INPUTS: ChannelId = ChannelId(6);

/// The channel table every role uses.
pub fn channels() -> Result<ChannelTable, NetEngineError> {
    Ok(ChannelTable::new([
        (CONTROL, Delivery::ReliableOrdered),
        (RPC_RELIABLE, Delivery::ReliableOrdered),
        (RPC_UNRELIABLE, Delivery::Unreliable),
        (SNAPSHOTS, Delivery::Unreliable),
        (ACKS, Delivery::Unreliable),
        (CHECKS, Delivery::ReliableOrdered),
        (INPUTS, Delivery::Unreliable),
    ])?)
}
