//! 22.2c: the session drivers. Each tick the server polls its session, dispatches RPCs, builds
//! replication packets and sends them; a client sends its RPCs and applies what arrives. They work
//! on a `World` directly, so tests run a server and clients in one process over memory.

mod client;
mod server;

pub use client::NetClient;
pub use server::{NetServer, connection_of, player_of};

use bytes::Bytes;
use concordia_net::ChannelId;
use concordia_net::session::Tick;
use concordia_terra::{PredictPass, ReplicatedComponents, SimClock, SystemCtx, World};
use concordia_terra_sim::TemplateLibrary;

use crate::config::{RPC_RELIABLE, RPC_UNRELIABLE};
use crate::rpc::RpcCall;
use crate::{NetEngineError, NetRole};

/// The largest join snapshot the server builds, in bytes (the client's default limit).
pub const MAX_JOIN_SNAPSHOT: u32 = 64 << 20;

/// Acks per ACKS message (8 bytes each), well inside the smallest datagram.
const ACKS_PER_MESSAGE: usize = 128;

/// A running session driver: the server or a client.
pub enum NetDriver {
    /// The authority.
    Server(Box<NetServer>),
    /// A player.
    Client(Box<NetClient>),
}

impl NetDriver {
    /// This driver's role.
    pub fn role(&self) -> NetRole {
        match self {
            NetDriver::Server(_) => NetRole::Server,
            NetDriver::Client(_) => NetRole::Client,
        }
    }

    /// Prepares `world` for this driver's side: its RPC export, the components only the server
    /// may write, and `templates` for a client to spawn from.
    pub fn prepare(&self, world: &mut World, templates: TemplateLibrary) {
        let table = match self {
            NetDriver::Server(s) => {
                s.prepare(world);
                s.property_table()
            }
            NetDriver::Client(c) => {
                c.prepare(world);
                world.insert_resource(templates);
                c.property_table()
            }
        };
        world.insert_resource(ReplicatedComponents(
            table.enrolling_names().map(str::to_owned).collect(),
        ));
    }

    /// Hands `world`'s RPC signals back to local play once the session has stopped.
    pub fn release(&self, world: &mut World) {
        let rpcs = match self {
            NetDriver::Server(s) => s.rpcs(),
            NetDriver::Client(c) => c.rpcs(),
        };
        crate::rpc::release(world, rpcs);
        crate::predict::Prediction::release(world);
        world.remove_resource::<concordia_terra::PlayerViews>();
    }

    /// Runs the tick-start half: poll the session and apply what arrived.
    pub fn receive(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        match self {
            NetDriver::Server(s) => s.receive(world),
            NetDriver::Client(c) => c.receive(world),
        }
    }

    /// A client's prediction pass, between the two halves (a server has none).
    pub fn predict(&mut self, world: &mut World, ctx: &SystemCtx<'_>, pass: &mut PredictPass<'_>) {
        if let NetDriver::Client(c) = self {
            c.predict(world, ctx, pass);
        }
    }

    /// Runs the tick-end half: replicate (server) or send RPCs and acks (client).
    pub fn send(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        match self {
            NetDriver::Server(s) => s.send(world),
            NetDriver::Client(c) => c.send(world),
        }
    }

    /// The server, if this is one.
    pub fn server(&self) -> Option<&NetServer> {
        match self {
            NetDriver::Server(s) => Some(s),
            NetDriver::Client(_) => None,
        }
    }

    /// The client, if this is one.
    pub fn client(&self) -> Option<&NetClient> {
        match self {
            NetDriver::Client(c) => Some(c),
            NetDriver::Server(_) => None,
        }
    }
}

/// The world's tick (completed ticks on its `SimClock`; 0 without one).
pub fn world_tick(world: &World) -> u64 {
    world.resource::<SimClock>().map_or(0, |c| c.tick.0)
}

/// The world's tick as a session `Tick`.
fn session_tick(world: &World) -> Tick {
    Tick(world_tick(world))
}

/// The channel an RPC travels on.
fn rpc_channel(call: &RpcCall) -> ChannelId {
    if call.reliable {
        RPC_RELIABLE
    } else {
        RPC_UNRELIABLE
    }
}

/// True for either RPC channel.
fn is_rpc_channel(channel: ChannelId) -> bool {
    channel == RPC_RELIABLE || channel == RPC_UNRELIABLE
}

/// Acks as ACKS messages: little-endian `u64` sequences, [`ACKS_PER_MESSAGE`] at most each.
fn encode_acks(sequences: &[u64]) -> Vec<Bytes> {
    sequences
        .chunks(ACKS_PER_MESSAGE)
        .map(|chunk| {
            let bytes: Vec<u8> = chunk.iter().flat_map(|s| s.to_le_bytes()).collect();
            Bytes::from(bytes)
        })
        .collect()
}

/// Decodes an ACKS message; errors unless it is a whole number of `u64`s.
fn decode_acks(bytes: &[u8]) -> Result<Vec<u64>, NetEngineError> {
    if bytes.is_empty() || !bytes.len().is_multiple_of(8) || bytes.len() / 8 > ACKS_PER_MESSAGE {
        return Err(NetEngineError::Net(concordia_net::NetError::Invalid(
            format!(
                "an ack message of {} bytes is not 1–{ACKS_PER_MESSAGE} sequence numbers",
                bytes.len()
            ),
        )));
    }
    Ok(bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| u64::from_le_bytes(*c))
        .collect())
}

/// Logs a per-message failure the driver survives (a bad packet, a refused RPC).
pub(crate) fn warn(what: &str, error: &NetEngineError) {
    tracing::warn!(target: "concordia::net", error = %error, "{what}");
}
