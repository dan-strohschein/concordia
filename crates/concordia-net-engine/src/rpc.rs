//! 22.2b: RPCs. `#[reflect(rpc(..))]` signal types (Rust or script) sent across the network.
//! A server RPC is validated (ownership, then the type's hook) and raised as a signal whose
//! changes are attributed to `player:<n>`; client and multicast RPCs are raised on clients.

use bytes::Bytes;
use concordia_net::session::PlayerId;
use concordia_reflect::TypeRegistry;
use concordia_replication::NetId;
use concordia_terra::World;

use crate::{NetEngineError, NetMap};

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

/// Every RPC type in the registry, plus Rust validation hooks.
#[derive(Default)]
pub struct RpcRegistry {}

impl RpcRegistry {
    /// Collects every `rpc` type in `registry`.
    pub fn from_registry(_registry: &TypeRegistry) -> Result<Self, NetEngineError> {
        todo!("22.2b")
    }
}

/// Encodes a call for the wire.
pub fn encode_call(_call: &RpcCall) -> Bytes {
    todo!("22.2b")
}

/// Decodes a call; errors on malformed bytes.
pub fn decode_call(_bytes: &[u8]) -> Result<RpcCall, NetEngineError> {
    todo!("22.2b")
}

/// Client: server RPCs raised locally since the last call, to send to the server.
pub fn client_outgoing(
    _world: &mut World,
    _rpcs: &RpcRegistry,
    _map: &NetMap,
) -> Result<Vec<RpcCall>, NetEngineError> {
    todo!("22.2b")
}

/// Server: validates `call` from `caller` and raises it; a refusal changes nothing and is logged.
pub fn server_dispatch(
    _world: &mut World,
    _rpcs: &RpcRegistry,
    _caller: PlayerId,
    _call: &RpcCall,
    _map: &NetMap,
) -> Result<(), NetEngineError> {
    todo!("22.2b")
}

/// Server: client and multicast RPCs raised since the last call, with their audience.
pub fn server_outgoing(
    _world: &mut World,
    _rpcs: &RpcRegistry,
    _map: &NetMap,
) -> Result<Vec<(RpcCall, Audience)>, NetEngineError> {
    todo!("22.2b")
}

/// Client: raises a client or multicast RPC received from the server.
pub fn client_deliver(
    _world: &mut World,
    _rpcs: &RpcRegistry,
    _call: &RpcCall,
    _map: &NetMap,
) -> Result<(), NetEngineError> {
    todo!("22.2b")
}
