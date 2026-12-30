//! 22.2b: RPCs. `#[reflect(rpc(..))]` signal types (Rust or script) sent across the network.
//! A server RPC is validated (ownership, then the type's hook) and raised as a signal whose
//! changes are attributed to `player:<n>`; client and multicast RPCs are raised on clients.
//!
//! Signals leave a world through Terra's signal export: a client withholds server RPC signals
//! (they never take effect locally), a server copies client and multicast ones (they still
//! deliver there). Attribution: a validated server call is applied as a [`RaiseRpc`] play
//! command through [`RpcPlays`] (`concordia-command`'s `PlayLog`) under `player:<n>`; every
//! call, refused or not, is logged in the bounded [`RpcLog`]; and a handler reading a
//! delivered server RPC asks [`caller`] which player raised it.

mod log;
mod play;
mod registry;
mod waiting;
mod wire;

use bytes::Bytes;
use concordia_command::Actor;
use concordia_core::id::EntityId;
use concordia_net::session::PlayerId;
use concordia_reflect::{DynReflect, DynamicValue, RpcKind, TypeInfo};
use concordia_replication::NetId;
use concordia_terra::World;

pub use log::{RpcCallers, RpcLog, RpcLogEntry, RpcOutcome, caller};
pub use play::{RaiseRpc, RpcPlays, RpcWorld};
pub use registry::{RpcEntry, RpcRegistry, RpcValidator};
pub use waiting::{MAX_WAITING_RPCS, WaitingRpcs};
pub use wire::{MAX_RPC_ARGS, MAX_RPC_NAME, RPC_WIRE_VERSION, decode_call, encode_call};

use crate::{NetEngineError, NetMap, NetRole};

/// One RPC on the wire: its type, its target entity and its arguments (canonical wire bytes).
#[derive(Debug, Clone, PartialEq)]
pub struct RpcCall {
    /// The signal type's name.
    pub rpc: String,
    /// The entity it is raised on.
    pub target: NetId,
    /// The signal value as `concordia-reflect` wire bytes.
    pub args: Bytes,
    /// Sent on the reliable channel.
    pub reliable: bool,
}

/// Who a server-side outgoing RPC goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// The target's owner (a client RPC).
    Owner,
    /// Every client the target is relevant to (a multicast).
    Relevant,
}

/// Sets up `world`'s signal export for `role` (call once at session start; the outgoing
/// functions repeat it, so types registered later are covered too).
pub fn prepare(world: &mut World, rpcs: &RpcRegistry, role: NetRole) {
    match role {
        NetRole::Client => withhold_server_rpcs(world, rpcs),
        NetRole::Server => copy_remote_rpcs(world, rpcs),
        NetRole::Standalone => {}
    }
}

fn withhold_server_rpcs(world: &mut World, rpcs: &RpcRegistry) {
    for entry in rpcs.of_kind(RpcKind::Server) {
        world.withhold_signals(entry.name());
    }
}

fn copy_remote_rpcs(world: &mut World, rpcs: &RpcRegistry) {
    for entry in rpcs.iter().filter(|e| e.rpc().kind != RpcKind::Server) {
        world.export_signal_copies(entry.name());
    }
}

/// Stops exporting every RPC type, so its signals deliver as in a standalone world again.
pub fn release(world: &mut World, rpcs: &RpcRegistry) {
    for entry in rpcs.iter() {
        world.unexport_signals(entry.name());
    }
}

/// An RPC raised in this world, its target not yet mapped to a network id.
#[derive(Debug, Clone, PartialEq)]
pub struct RaisedRpc {
    /// The signal type's name.
    pub rpc: &'static str,
    /// Where it runs.
    pub kind: RpcKind,
    /// The local entity it was raised on.
    pub target: EntityId,
    /// The signal value as `concordia-reflect` wire bytes.
    pub args: Bytes,
    /// Sent on the reliable channel.
    pub reliable: bool,
}

/// Client: server RPCs raised locally since the last call, in the order raised across types.
/// They never take effect locally.
pub fn client_raised(world: &mut World, rpcs: &RpcRegistry) -> Vec<RaisedRpc> {
    withhold_server_rpcs(world, rpcs);
    take_raised(world, rpcs)
}

/// Client: [`client_raised`], each with its target's network id ([`address`]).
pub fn client_outgoing(
    world: &mut World,
    rpcs: &RpcRegistry,
    map: &NetMap,
) -> Result<Vec<RpcCall>, NetEngineError> {
    let raised = client_raised(world, rpcs);
    Ok(raised.iter().filter_map(|rpc| address(rpc, map)).collect())
}

/// Server: client and multicast RPCs raised since the last call, in the order raised across
/// types, with their audience. They still deliver on the server.
pub fn server_outgoing(
    world: &mut World,
    rpcs: &RpcRegistry,
    map: &NetMap,
) -> Result<Vec<(RpcCall, Audience)>, NetEngineError> {
    copy_remote_rpcs(world, rpcs);
    let calls = take_raised(world, rpcs).into_iter().filter_map(|rpc| {
        let audience = audience_of(rpc.kind)?;
        Some((address(&rpc, map)?, audience))
    });
    Ok(calls.collect())
}

/// Who an RPC the server raises goes to (`None`: a server RPC, which stays here).
fn audience_of(kind: RpcKind) -> Option<Audience> {
    match kind {
        RpcKind::Server => None,
        RpcKind::Client => Some(Audience::Owner),
        RpcKind::Multicast => Some(Audience::Relevant),
    }
}

/// Takes the world's exported signals as RPCs, in the order raised, logging and dropping any
/// that can't be encoded.
pub(crate) fn take_raised(world: &mut World, rpcs: &RpcRegistry) -> Vec<RaisedRpc> {
    let signals = world.take_exported_signals().into_iter();
    signals
        .filter_map(|(target, payload)| {
            let entry = rpcs.get(payload.info().name)?;
            match wire_bytes(payload.as_ref(), entry.info()) {
                Ok(args) => Some(RaisedRpc {
                    rpc: entry.name(),
                    kind: entry.rpc().kind,
                    target,
                    args: Bytes::from(args),
                    reliable: entry.rpc().reliable,
                }),
                Err(why) => {
                    warn_not_sent(entry.name(), target, &why);
                    None
                }
            }
        })
        .collect()
}

/// `rpc` as a call to its target's network id; without one it is logged and dropped.
pub fn address(rpc: &RaisedRpc, map: &NetMap) -> Option<RpcCall> {
    let Some(target) = map.net(rpc.target) else {
        warn_not_sent(rpc.rpc, rpc.target, "its target has no network id");
        return None;
    };
    Some(RpcCall {
        rpc: rpc.rpc.to_owned(),
        target,
        args: rpc.args.clone(),
        reliable: rpc.reliable,
    })
}

fn warn_not_sent(rpc: &str, entity: EntityId, why: &str) {
    tracing::warn!(target: "concordia::net", rpc, entity = %entity, "rpc not sent: {why}");
}

/// A payload's canonical wire bytes.
fn wire_bytes(payload: &dyn DynReflect, info: &'static TypeInfo) -> Result<Vec<u8>, String> {
    match payload.as_any().downcast_ref::<DynamicValue>() {
        Some(value) => Ok(value.bytes().to_vec()),
        None => concordia_reflect::wire::encode(payload.as_serialize(), info)
            .map_err(|e| format!("arguments don't encode: {e}")),
    }
}

/// Server: validates `call` from `caller` and raises it; a refusal changes nothing, is logged
/// in [`RpcLog`] and returns [`NetEngineError::Rpc`] (the driver logs it and goes on).
pub fn server_dispatch(
    world: &mut World,
    rpcs: &RpcRegistry,
    caller: PlayerId,
    call: &RpcCall,
    map: &NetMap,
) -> Result<(), NetEngineError> {
    let actor = Actor::player(u32::from(caller.0));
    let tick = log::delivery_tick(world);
    let outcome =
        check_server_call(world, rpcs, caller, &actor, call, map).and_then(|(entry, entity)| {
            let op = RaiseRpc {
                rpc: entry.name().to_owned(),
                target: entity,
                args: call.args.clone(),
            };
            play::apply(world, rpcs, &actor, tick, op)
        });
    let entry = |seq, outcome| RpcLogEntry {
        tick,
        actor: actor.clone(),
        rpc: call.rpc.clone(),
        target: call.target,
        seq,
        outcome,
    };
    match outcome {
        Ok(seq) => {
            log::log(world, entry(Some(seq), RpcOutcome::Ok));
            Ok(())
        }
        Err(why) => {
            tracing::warn!(target: "concordia::net", actor = %actor, rpc = %call.rpc, "rpc refused: {why}");
            log::log(world, entry(None, RpcOutcome::Refused(why.clone())));
            Err(NetEngineError::Rpc(why))
        }
    }
}

/// Every check a server RPC must pass before it is raised; `Err` names the first failure.
fn check_server_call<'r>(
    world: &World,
    rpcs: &'r RpcRegistry,
    caller: PlayerId,
    actor: &Actor,
    call: &RpcCall,
    map: &NetMap,
) -> Result<(&'r RpcEntry, EntityId), String> {
    let entry = known(rpcs, call, &[RpcKind::Server])?;
    let entity = mapped(world, map, call.target)?;
    if !crate::roles::owns(world, caller, entity) {
        return Err(format!(
            "{actor} does not own the target {} of {}",
            call.target.0, call.rpc
        ));
    }
    let args = arguments(entry, &call.args)?;
    if let Some(hook) = rpcs.hook(entry.name()) {
        hook.validate(world, actor, entity, &args)
            .map_err(|why| format!("{} failed validation: {why}", call.rpc))?;
    }
    Ok((entry, entity))
}

/// Client: keeps the multicasts raised in the world's current signals (the prediction pass's) for
/// [`take_raised`]; nobody gets them there.
pub(crate) fn withhold_multicasts(world: &mut World, rpcs: &RpcRegistry) {
    for entry in rpcs.of_kind(RpcKind::Multicast) {
        world.withhold_signals(entry.name());
    }
}

/// Client: raises an RPC here instead of sending it, in the world's current signals: an input for
/// the prediction pass, or a cosmetic that came out of it.
pub(crate) fn raise_local(
    world: &mut World,
    rpcs: &RpcRegistry,
    rpc: &RaisedRpc,
) -> Result<(), NetEngineError> {
    let entry = rpcs
        .get(rpc.rpc)
        .ok_or_else(|| NetEngineError::Rpc(format!("{:?} is not an rpc type", rpc.rpc)))?;
    play::raise(world, entry, rpc.target, &rpc.args).map_err(NetEngineError::Rpc)
}

/// Server: errors unless `call` is an RPC marked `predicted`, which alone may come as an input.
pub(crate) fn check_predicted(rpcs: &RpcRegistry, call: &RpcCall) -> Result<(), NetEngineError> {
    let entry = known(rpcs, call, &[RpcKind::Server]).map_err(NetEngineError::Rpc)?;
    match entry.rpc().predicted {
        true => Ok(()),
        false => Err(NetEngineError::Rpc(format!(
            "{} came as an input, but it is not marked predicted",
            call.rpc
        ))),
    }
}

/// Client: raises a client or multicast RPC received from the server.
pub fn client_deliver(
    world: &mut World,
    rpcs: &RpcRegistry,
    call: &RpcCall,
    map: &NetMap,
) -> Result<(), NetEngineError> {
    let result = known(rpcs, call, &[RpcKind::Client, RpcKind::Multicast])
        .and_then(|entry| Ok((entry, mapped(world, map, call.target)?)))
        .and_then(|(entry, entity)| {
            arguments(entry, &call.args)?;
            play::raise(world, entry, entity, &call.args)
        });
    result.map_err(|why| {
        tracing::warn!(target: "concordia::net", rpc = %call.rpc, "rpc not delivered: {why}");
        NetEngineError::Rpc(why)
    })
}

/// The registered RPC `call` names, if it is one of `kinds` and on its declared channel.
fn known<'r>(
    rpcs: &'r RpcRegistry,
    call: &RpcCall,
    kinds: &[RpcKind],
) -> Result<&'r RpcEntry, String> {
    let entry = rpcs
        .get(&call.rpc)
        .ok_or_else(|| format!("{:?} is not an rpc type", call.rpc))?;
    let rpc = entry.rpc();
    if !kinds.contains(&rpc.kind) {
        return Err(format!(
            "{} is a {:?} rpc, not {kinds:?}",
            call.rpc, rpc.kind
        ));
    }
    if rpc.reliable != call.reliable {
        return Err(format!(
            "{} came on the {} channel, but it is declared {}",
            call.rpc,
            channel(call.reliable),
            channel(rpc.reliable)
        ));
    }
    Ok(entry)
}

fn channel(reliable: bool) -> &'static str {
    if reliable { "reliable" } else { "unreliable" }
}

/// The live local entity for `net`.
fn mapped(world: &World, map: &NetMap, net: NetId) -> Result<EntityId, String> {
    map.entity(net)
        .filter(|e| world.contains(*e))
        .ok_or_else(|| format!("target {} is not a mapped entity", net.0))
}

/// The call's arguments, checked to be exactly one canonical value of the type.
fn arguments(entry: &RpcEntry, args: &[u8]) -> Result<DynamicValue, String> {
    DynamicValue::from_wire(entry.info(), args)
        .map_err(|e| format!("{} arguments are invalid: {e}", entry.name()))
}
