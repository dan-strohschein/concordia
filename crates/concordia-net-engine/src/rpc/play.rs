//! A server RPC's effect as a play-session command (`concordia-command`'s `PlayOp`): raising
//! the validated signal is applied through a `PlayLog` under `player:<n>`, so it is stamped
//! (seq, tick, actor), ordered with the session's other play commands, and replayable.

use bytes::Bytes;
use concordia_command::{PlayLog, PlayOp, PlayStamp};
use concordia_core::id::EntityId;
use concordia_reflect::wire::WireColumn;
use concordia_terra::World;

use super::{RpcEntry, RpcRegistry, log};

/// What a server RPC op is applied to: the server world and the RPC types.
pub struct RpcWorld<'a> {
    /// The server world.
    pub world: &'a mut World,
    /// The RPC types.
    pub rpcs: &'a RpcRegistry,
}

/// Raises a validated server RPC's signal on its target (the op a server RPC runs as).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaiseRpc {
    /// The RPC type's name.
    pub rpc: String,
    /// The local target entity.
    pub target: EntityId,
    /// The signal value's canonical wire bytes.
    pub args: Bytes,
}

impl PlayOp<RpcWorld<'_>> for RaiseRpc {
    type Output = ();
    type Error = String;

    fn apply(&self, target: &mut RpcWorld<'_>, stamp: &PlayStamp) -> Result<(), String> {
        let entry = target
            .rpcs
            .get(&self.rpc)
            .ok_or_else(|| format!("{:?} is not an rpc type", self.rpc))?;
        raise(target.world, entry, self.target, &self.args)?;
        log::record_caller(
            target.world,
            stamp.tick,
            &self.rpc,
            self.target,
            stamp.actor.clone(),
        );
        Ok(())
    }
}

/// The server's play log of applied server RPCs (a world resource). It orders and stamps
/// every op but records none by default; network replays turn recording on.
#[derive(Debug, Clone)]
pub struct RpcPlays(pub PlayLog<RaiseRpc>);

impl Default for RpcPlays {
    fn default() -> Self {
        let mut log = PlayLog::default();
        log.set_recording(false);
        Self(log)
    }
}

/// Raises the (already checked) arguments as `entry`'s signal on `entity`.
pub(super) fn raise(
    world: &mut World,
    entry: &RpcEntry,
    entity: EntityId,
    args: &[u8],
) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("{} could not be raised: {e}", entry.name());
    let column = WireColumn::from_bytes(entry.info(), 1, args.to_vec()).map_err(|e| fail(&e))?;
    let value = entry
        .component()
        .from_wire(&column, 0)
        .map_err(|e| fail(&e))?;
    entry
        .component()
        .signal(world, entity, value)
        .map_err(|e| fail(&e))
}

/// Applies `op` through the world's `RpcPlays` as `actor` at `tick`; returns its seq.
pub(super) fn apply(
    world: &mut World,
    rpcs: &RpcRegistry,
    actor: &concordia_command::Actor,
    tick: u64,
    op: RaiseRpc,
) -> Result<u64, String> {
    let mut plays = world.remove_resource::<RpcPlays>().unwrap_or_default();
    let seq = plays.0.applied();
    let result = plays
        .0
        .apply(&mut RpcWorld { world, rpcs }, actor, tick, op);
    world.insert_resource(plays);
    result.map(|()| seq)
}
