//! 22.2e: network replays. The server records each join, leave and client RPC as external inputs
//! (so a server replay reproduces the session); clients record the snapshots they receive.

mod payload;
mod session;
mod snapshots;

use concordia_core::external::ExternalInputs;
use concordia_net::session::PlayerId;
use concordia_terra::{Seen, World};

use crate::NetEngineError;
use crate::rpc::RpcCall;

pub use session::{NetPlayerJoined, NetPlayerLeft, NetSession, announce, session_entity};
pub use snapshots::{LoggedSnapshot, SnapshotLog, log_snapshot};

/// The `ExternalInputs` source the server records its network inputs under.
pub const NET_SOURCE: &str = "net";

/// One input the network gave the server on a tick, in the order it was applied.
#[derive(Debug, Clone, PartialEq)]
pub enum NetInput {
    /// A player joined (a new slot, not a reconnect).
    Joined {
        /// The player.
        player: PlayerId,
    },
    /// A player left for good (graceful leave, grace expired or kicked).
    Left {
        /// The player.
        player: PlayerId,
    },
    /// A player's predicted RPC, taken from its input buffer this tick (M22 22.3a).
    Predicted {
        /// The caller.
        player: PlayerId,
        /// The client's tick it belongs to.
        tick: u64,
        /// The call.
        call: RpcCall,
    },
    /// What a player saw when it raised the calls taken this tick (M22 22.3c).
    Viewed {
        /// The player.
        player: PlayerId,
        /// What it saw, as bounded by the server.
        seen: Seen,
    },
    /// A player's server RPC.
    Rpc {
        /// The caller.
        player: PlayerId,
        /// The call.
        call: RpcCall,
    },
}

/// Server: this tick's network inputs. In a replay they come from the recording and `live` is
/// never called; otherwise `live` supplies them and they are recorded. Errors on a recording
/// that doesn't decode, or on a second call for the same tick.
pub fn server_inputs(
    world: &mut World,
    tick: u64,
    live: impl FnOnce() -> Vec<NetInput>,
) -> Result<Vec<NetInput>, NetEngineError> {
    ensure_log(world);
    let log = world
        .resource_mut::<ExternalInputs>()
        .ok_or_else(|| NetEngineError::World("the world has no ExternalInputs".into()))?;
    refuse_repeat(log, tick)?;
    let inputs = match log.is_playback() {
        true => recorded(log, tick)?,
        false => live(),
    };
    if !inputs.is_empty() {
        log.apply(tick, NET_SOURCE, &payload::encode(&inputs)?);
    }
    Ok(inputs)
}

/// Adds an empty `ExternalInputs` when the world has none.
fn ensure_log(world: &mut World) {
    if world.resource::<ExternalInputs>().is_none() {
        world.insert_resource(ExternalInputs::default());
    }
}

/// The recorded inputs for `tick` (none when nothing was recorded).
fn recorded(log: &ExternalInputs, tick: u64) -> Result<Vec<NetInput>, NetEngineError> {
    log.recorded(tick, NET_SOURCE)
        .map_or(Ok(Vec::new()), |text| payload::decode(text, tick))
}

/// Errors if `tick`'s network inputs were already recorded (one record per tick and source).
fn refuse_repeat(log: &ExternalInputs, tick: u64) -> Result<(), NetEngineError> {
    let repeated = log
        .applied
        .iter()
        .rev()
        .take_while(|r| r.tick == tick)
        .any(|r| r.source == NET_SOURCE);
    match repeated {
        true => Err(NetEngineError::World(format!(
            "network inputs for tick {tick} were already taken"
        ))),
        false => Ok(()),
    }
}
