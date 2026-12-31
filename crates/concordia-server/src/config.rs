//! `server.toml`: what whoever runs a server may set without repackaging the game.

use std::path::Path;

use concordia_net_engine::{NetRole, NetSection};
use serde::Deserialize;

use crate::ServerError;

/// The settings file looked for beside the package.
pub const CONFIG_FILE: &str = "server.toml";

/// A server's settings; what it leaves out is as the game's `[net]` says. The tick rate isn't here:
/// clients predict at the game's own (`[sim] rate_hz`), so the two must agree.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// The address to listen on, e.g. `0.0.0.0:7777`.
    pub bind: Option<String>,
    /// Players admitted (1–255).
    pub max_players: Option<u16>,
    /// Bytes each player may be sent per tick (at least 64).
    pub budget_bytes_per_tick: Option<u32>,
    /// How far from a player entities are sent, in metres.
    pub relevance_radius: Option<f32>,
    /// How long a dropped player's place is kept, in seconds.
    pub reconnect_grace_secs: Option<u32>,
}

impl ServerConfig {
    /// Reads `path`.
    pub fn read(path: &Path) -> Result<Self, ServerError> {
        let bad = |message: String| ServerError::Config {
            path: path.to_path_buf(),
            message,
        };
        let text = std::fs::read_to_string(path).map_err(|e| bad(e.to_string()))?;
        toml::from_str(&text).map_err(|e| bad(e.to_string()))
    }

    /// The game's `[net]` as this server runs it. Not checked: see [`NetSection::check`].
    pub fn over(&self, game: &NetSection) -> NetSection {
        let mut net = game.clone();
        net.role = NetRole::Server;
        if let Some(bind) = &self.bind {
            net.bind.clone_from(bind);
        }
        net.max_players = self.max_players.unwrap_or(net.max_players);
        net.budget_bytes_per_tick = self
            .budget_bytes_per_tick
            .unwrap_or(net.budget_bytes_per_tick);
        net.relevance_radius = self.relevance_radius.unwrap_or(net.relevance_radius);
        net.reconnect_grace_secs = self
            .reconnect_grace_secs
            .unwrap_or(net.reconnect_grace_secs);
        net
    }
}
