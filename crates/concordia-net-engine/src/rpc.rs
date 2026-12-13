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

/// Client: server RPCs raised locally since the last call, to send to the server. They never
/// take effect locally; one whose target has no `NetId` is logged and dropped.
pub fn client_outgoing(
    world: &mut World,
    rpcs: &RpcRegistry,
    map: &NetMap,
) -> Result<Vec<RpcCall>, NetEngineError> {
    withhold_server_rpcs(world, rpcs);
    let mut calls = Vec::new();
    for entry in rpcs.of_kind(RpcKind::Server) {
        calls.extend(outgoing_calls(world, entry, map));
    }
    Ok(calls)
}

/// Server: client and multicast RPCs raised since the last call, with their audience. They
/// still deliver on the server.
pub fn server_outgoing(
    world: &mut World,
    rpcs: &RpcRegistry,
    map: &NetMap,
) -> Result<Vec<(RpcCall, Audience)>, NetEngineError> {
    copy_remote_rpcs(world, rpcs);
    let mut out = Vec::new();
    for entry in rpcs.iter() {
        let audience = match entry.rpc().kind {
            RpcKind::Server => continue,
            RpcKind::Client => Audience::Owner,
            RpcKind::Multicast => Audience::Relevant,
        };
        out.extend(
            outgoing_calls(world, entry, map)
                .into_iter()
                .map(|c| (c, audience)),
        );
    }
    Ok(out)
}

/// Takes `entry`'s exported signals as calls, logging and dropping any that can't be sent.
fn outgoing_calls(world: &mut World, entry: &RpcEntry, map: &NetMap) -> Vec<RpcCall> {
    let mut calls = Vec::new();
    for (target, payload) in world.take_exported_signals(entry.name()) {
        match outgoing_call(entry, target, payload.as_ref(), map) {
            Ok(call) => calls.push(call),
            Err(why) => tracing::warn!(
                target: "concordia::net",
                rpc = entry.name(),
                entity = %target,
                "rpc not sent: {why}"
            ),
        }
    }
    calls
}

fn outgoing_call(
    entry: &RpcEntry,
    target: EntityId,
    payload: &dyn DynReflect,
    map: &NetMap,
) -> Result<RpcCall, String> {
    let net = map
        .net(target)
        .ok_or_else(|| format!("target {target} has no network id"))?;
    Ok(RpcCall {
        rpc: entry.name().to_owned(),
        target: net,
        args: Bytes::from(wire_bytes(payload, entry.info())?),
        reliable: entry.rpc().reliable,
    })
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
