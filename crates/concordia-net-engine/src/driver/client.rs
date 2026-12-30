//! The client driver: joins, applies replicated snapshots, delivers server-sent RPCs, and sends
//! its own server RPCs and acks.

use std::sync::Arc;

use bytes::Bytes;
use concordia_net::session::{
    BuildIdentity, ClientConfig, ClientEvent, PlayerId, SessionClient, SessionToken,
};
use concordia_net::{ChannelId, Transport};
use concordia_reflect::TypeRegistry;
use concordia_replication::snapshot::ClientReplica;
use concordia_terra::{ComponentCodecs, World};

use super::{encode_acks, is_rpc_channel, rpc_channel, warn, world_tick};
use crate::bridge::{ClientSpawns, PropertyTable};
use crate::config::{ACKS, CHECKS, CONTROL, SNAPSHOTS};
use crate::rpc::{RpcCall, RpcRegistry, WaitingRpcs, address, client_outgoing, client_raised};
use crate::{NetEngineError, NetMap, NetRole};

/// The client side of a running session.
pub struct NetClient {
    session: SessionClient<Box<dyn Transport>>,
    replica: ClientReplica,
    bridge: PropertyTable,
    rpc: RpcRegistry,
    map: NetMap,
    codecs: Arc<ComponentCodecs>,
    refused: Option<String>,
    /// The join snapshot is applied, so targets have network ids.
    joined: bool,
    waiting: WaitingRpcs,
}

impl NetClient {
    /// A client over `transport` (connecting to the server), rejoining with `token` if given;
    /// the property table and RPCs come from `registry`, which must match the server's.
    pub fn new(
        transport: Box<dyn Transport>,
        registry: &TypeRegistry,
        build: BuildIdentity,
        token: Option<SessionToken>,
    ) -> Result<Self, NetEngineError> {
        let mut config = ClientConfig::new(CONTROL, build);
        if let Some(token) = token {
            config = config.with_token(token);
        }
        let bridge = PropertyTable::build(registry)?;
        Ok(Self {
            session: SessionClient::new(transport, config)?,
            replica: crate::relevance::replica_for(&bridge)?,
            bridge,
            rpc: RpcRegistry::from_registry(registry)?,
            map: NetMap::default(),
            codecs: Arc::new(ComponentCodecs::new(registry)),
            refused: None,
            joined: false,
            waiting: WaitingRpcs::default(),
        })
    }

    /// Prepares `world` for playing (server RPCs are withheld locally and sent instead).
    pub fn prepare(&self, world: &mut World) {
        ClientSpawns::prepare(world, &self.codecs);
        crate::rpc::prepare(world, &self.rpc, NetRole::Client);
    }

    /// Tick start: applies snapshots, server RPCs and checkpoints that arrived.
    /// Checkpoints are checked after every packet of the poll is applied.
    pub fn receive(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        crate::bridge::note_scene(world);
        // Checkpoints first: applying this poll's packets rewrites the world from the replica,
        // which would hide a local write to a replicated value. A checkpoint only covers acked
        // packets, and a packet is always applied before it is acked, so this order is sound.
        let (checks, others): (Vec<_>, Vec<_>) =
            self.session.poll().into_iter().partition(
                |e| matches!(e, ClientEvent::Message { channel, .. } if *channel == CHECKS),
            );
        for event in checks {
            if let ClientEvent::Message { bytes, .. } = event
                && let Err(e) = self.on_check(world, &bytes)
            {
                warn("checkpoint ignored", &e);
            }
        }
        for event in others {
            self.on_event(world, event);
        }
        Ok(())
    }

    /// Tick end: sends the server RPCs raised this tick (after any that waited for the join),
    /// then acks for applied packets. Before the join, RPCs wait.
    pub fn send(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        if self.joined {
            self.send_rpcs(world)?;
        } else {
            self.hold_rpcs(world);
        }
        if self.session.player().is_some() {
            for message in encode_acks(&self.replica.take_acks()) {
                self.send_on(ACKS, message);
            }
        }
        Ok(())
    }

    /// Sends the RPCs that waited for the join, then this tick's.
    fn send_rpcs(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        let waited = self.waiting.take();
        let waited = waited.iter().filter_map(|rpc| address(rpc, &self.map));
        let mut calls: Vec<RpcCall> = waited.collect();
        calls.extend(client_outgoing(world, &self.rpc, &self.map)?);
        for call in &calls {
            match crate::rpc::encode_call(call) {
                Ok(bytes) => self.send_on(rpc_channel(call), bytes),
                Err(e) => warn("rpc not encoded", &e),
            }
        }
        Ok(())
    }

    /// Keeps the RPCs raised this tick for the join; one too many is refused with a warning, as
    /// is every one after the server refused the join.
    fn hold_rpcs(&mut self, world: &mut World) {
        for rpc in client_raised(world, &self.rpc) {
            if let Some(reason) = &self.refused {
                tracing::warn!(target: "concordia::net", rpc = rpc.rpc, %reason, "rpc not sent: the join was refused");
            } else if let Err(e) = self.waiting.push(rpc) {
                warn("rpc raised before joining", &e);
            }
        }
    }

    /// This client's player number, once joined.
    pub fn player(&self) -> Option<PlayerId> {
        self.session.player()
    }

    /// The latest session token, to keep for a reconnect.
    pub fn token(&self) -> Option<&SessionToken> {
        self.session.token()
    }

    /// Why the server refused the join, if it did.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_deref()
    }

    /// What the server replicated to this client.
    pub fn replica(&self) -> &ClientReplica {
        &self.replica
    }

    /// The property table shared with the server.
    pub fn property_table(&self) -> &PropertyTable {
        &self.bridge
    }

    /// The RPC registry.
    pub fn rpcs(&self) -> &RpcRegistry {
        &self.rpc
    }

    /// Server RPCs waiting for the join.
    pub fn waiting_rpcs(&self) -> &WaitingRpcs {
        &self.waiting
    }

    /// Entities and their network ids.
    pub fn map(&self) -> &NetMap {
        &self.map
    }

    /// Leaves the session for good.
    pub fn leave(&mut self) -> Result<(), NetEngineError> {
        Ok(self.session.leave()?)
    }

    fn on_event(&mut self, world: &mut World, event: ClientEvent) {
        match event {
            ClientEvent::Welcomed { player, .. } => {
                tracing::info!(target: "concordia::net", player = player.0, "joined");
            }
            ClientEvent::Snapshot { bytes } => self.on_join_snapshot(world, bytes),
            ClientEvent::TokenRefreshed { .. } => {}
            ClientEvent::Refused { reason } => {
                tracing::warn!(target: "concordia::net", %reason, "join refused");
                let dropped = self.waiting.take().len();
                if dropped > 0 {
                    tracing::warn!(target: "concordia::net", dropped, "waiting rpcs dropped");
                }
                self.refused = Some(reason);
            }
            ClientEvent::Disconnected { reason } => {
                tracing::warn!(target: "concordia::net", ?reason, "disconnected");
            }
            ClientEvent::Message { channel, bytes } => self.on_message(world, channel, bytes),
        }
    }

    fn on_message(&mut self, world: &mut World, channel: ChannelId, bytes: Bytes) {
        let result = match channel {
            SNAPSHOTS => {
                self.on_snapshot(world, bytes);
                Ok(())
            }
            c if is_rpc_channel(c) => crate::rpc::decode_call(&bytes)
                .and_then(|call| crate::rpc::client_deliver(world, &self.rpc, &call, &self.map)),
            CHECKS => self.on_check(world, &bytes),
            other => Err(NetEngineError::Net(
                concordia_net::NetError::UnknownChannel(other),
            )),
        };
        if let Err(e) = result {
            warn("message from the server ignored", &e);
        }
    }

    /// Applies the join snapshot, then puts away what the server no longer has.
    fn on_join_snapshot(&mut self, world: &mut World, bytes: Bytes) {
        self.on_snapshot(world, bytes);
        self.joined = true;
        if let Err(e) = crate::bridge::settle_join(world, &self.bridge, &mut self.map) {
            warn("join not settled", &e);
        }
    }

    /// Applies a replication packet (the join snapshot or a tick's) to the replica and world.
    fn on_snapshot(&mut self, world: &mut World, bytes: Bytes) {
        let result = self.replica.apply(&bytes).map_err(NetEngineError::from);
        let result = result.and_then(|applied| {
            crate::bridge::apply_to_world(
                world,
                &self.bridge,
                &self.replica,
                &applied,
                &mut self.map,
            )?;
            crate::record::log_snapshot(world, world_tick(world), applied, bytes);
            Ok(())
        });
        if let Err(e) = result {
            warn("snapshot not applied", &e);
        }
    }

    /// Compares a server checkpoint with this world; reports a mismatch back.
    fn on_check(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), NetEngineError> {
        let report =
            crate::checks::on_checkpoint(world, &self.replica, &self.bridge, &self.map, bytes)?;
        if let Some(report) = report {
            self.send_on(CHECKS, report);
        }
        Ok(())
    }

    fn send_on(&mut self, channel: ChannelId, bytes: Bytes) {
        if let Err(e) = self.session.send(channel, bytes) {
            warn("send to the server failed", &NetEngineError::Net(e));
        }
    }
}
