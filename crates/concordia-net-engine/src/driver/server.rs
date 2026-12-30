//! The server driver: admits players, dispatches their RPCs, replicates the world to each.

use std::collections::BTreeMap;

use bytes::Bytes;
use concordia_core::time::TickRate;
use concordia_net::session::{
    BuildIdentity, PlayerCap, PlayerId, ServerConfig, ServerEvent, ServerSecret, SessionServer,
    Ticks,
};
use concordia_net::{ChannelId, Transport};
use concordia_reflect::TypeRegistry;
use concordia_replication::snapshot::Replicator;
use concordia_replication::{Budget, ConnectionId};
use concordia_scene::SpawnOrigins;
use concordia_terra::{PlayerViews, World};

use super::{decode_acks, is_rpc_channel, rpc_channel, session_tick, warn, world_tick};
use crate::bridge::{PropertyTable, TerraSource};
use crate::config::{ACKS, CHECKS, CONTROL, INPUTS, SNAPSHOTS};
use crate::predict::{InputBuffer, MAX_HEADER, decode_inputs, processed_by_server, with_header};
use crate::record::NetInput;
use crate::relevance::GridRelevance;
use crate::rewind::{Sights, split_view};
use crate::rpc::{Audience, RpcCall, RpcRegistry};
use crate::stats::NetStats;
use crate::{NetEngineError, NetMap, NetRole, NetSection};

/// The server side of a running session.
pub struct NetServer {
    session: SessionServer<Box<dyn Transport>>,
    replicator: Replicator,
    bridge: PropertyTable,
    rpc: RpcRegistry,
    map: NetMap,
    section: NetSection,
    budget: Budget,
    relevance: GridRelevance,
    stats: NetStats,
    /// Each connected player's predicted inputs.
    inputs: BTreeMap<PlayerId, InputBuffer>,
    /// What each connected player saw, as far as the server can tell.
    sights: Sights,
    /// The same for the simulation (none: queries aren't rewound).
    views: Option<PlayerViews>,
}

impl NetServer {
    /// A server over `transport` (already listening) for `section`, ticking at `rate`; the
    /// property table and RPCs come from `registry`. Errors on a bad section or channel layout.
    pub fn new(
        transport: Box<dyn Transport>,
        section: NetSection,
        registry: &TypeRegistry,
        secret: ServerSecret,
        build: BuildIdentity,
        rate: TickRate,
    ) -> Result<Self, NetEngineError> {
        section.check()?;
        let budget = snapshot_budget(&section, transport.as_ref())?;
        let config = server_config(&section, build, rate)?;
        let bridge = PropertyTable::build(registry)?;
        Ok(Self {
            session: SessionServer::new(transport, config, secret)?,
            replicator: crate::relevance::replicator_for(&section, &bridge)?,
            bridge,
            rpc: RpcRegistry::from_registry(registry)?,
            map: NetMap::default(),
            relevance: GridRelevance::from_section(&section)?,
            stats: NetStats::new(),
            inputs: BTreeMap::new(),
            sights: Sights::new(&section, rate),
            views: (section.rewind_cap_ms > 0)
                .then(|| PlayerViews::new(section.rewind_cap_ms, rate)),
            section,
            budget,
        })
    }

    /// Prepares `world` for serving (signal export for multicast and client RPCs).
    /// What play spawns from now on has its origin recorded.
    pub fn prepare(&self, world: &mut World) {
        SpawnOrigins::record_in(world);
        crate::rpc::prepare(world, &self.rpc, NetRole::Server);
        if let Some(views) = &self.views {
            world.insert_resource(views.clone());
        }
    }

    /// Tick start: polls the session, admits and drops players, applies acks, and dispatches
    /// RPCs (through the replay log, so a server replay sees the same inputs).
    pub fn receive(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        crate::bridge::note_scene(world);
        let events = self.session.poll(session_tick(world))?;
        let mut inputs = Vec::new();
        for event in events {
            if let Some(input) = self.on_event(world, event) {
                inputs.push(input);
            }
        }
        let tick = world_tick(world);
        inputs.extend(self.release_inputs(tick));
        let seen = self.sights.take().into_iter();
        let seen = seen.filter(|_| self.views.is_some());
        inputs.extend(seen.map(|(player, seen)| NetInput::Viewed { player, seen }));
        if let Some(views) = &self.views {
            views.begin_tick(tick);
        }
        for input in crate::record::server_inputs(world, tick, move || inputs)? {
            self.apply_input(world, &input);
        }
        if let Some(views) = &self.views {
            crate::rewind::name_own(world, views);
        }
        Ok(())
    }

    /// Tick end: assigns network ids, replicates to each connection, sends multicast and client
    /// RPCs to their audience, and sends a world-hash checkpoint when one is due.
    pub fn send(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        crate::bridge::assign_net_ids(world, &self.bridge, &mut self.map)?;
        self.replicate(world)?;
        let outgoing = crate::rpc::server_outgoing(world, &self.rpc, &self.map)?;
        for (call, audience) in outgoing {
            self.route(&call, audience, world);
        }
        self.checkpoint(world);
        Ok(())
    }

    /// Players with a live replication connection, in number order.
    pub fn players(&self) -> Vec<PlayerId> {
        self.replicator
            .connections()
            .into_iter()
            .filter_map(player_of)
            .collect()
    }

    /// The replication state of every connection.
    pub fn replicator(&self) -> &Replicator {
        &self.replicator
    }

    /// Bandwidth statistics.
    pub fn stats(&self) -> &NetStats {
        &self.stats
    }

    /// The property table shared with clients.
    pub fn property_table(&self) -> &PropertyTable {
        &self.bridge
    }

    /// The RPC registry.
    pub fn rpcs(&self) -> &RpcRegistry {
        &self.rpc
    }

    /// Entities and their network ids.
    pub fn map(&self) -> &NetMap {
        &self.map
    }

    /// The `[net]` settings.
    pub fn section(&self) -> &NetSection {
        &self.section
    }

    /// The relevance rule replication uses.
    pub fn relevance(&self) -> &GridRelevance {
        &self.relevance
    }

    /// What the players saw, for rewound queries (`None` with `rewind_cap_ms = 0`).
    pub fn views(&self) -> Option<&PlayerViews> {
        self.views.as_ref()
    }

    /// Views players claimed that their acknowledged snapshots don't allow.
    pub fn clamped_views(&self) -> u64 {
        self.sights.clamped()
    }

    /// The session (tokens, held slots, the transport).
    pub fn session(&self) -> &SessionServer<Box<dyn Transport>> {
        &self.session
    }

    /// `player`'s predicted inputs, once it sent any.
    pub fn inputs(&self, player: PlayerId) -> Option<&InputBuffer> {
        self.inputs.get(&player)
    }

    /// The predicted inputs the simulation takes on server tick `now`, by player.
    fn release_inputs(&mut self, now: u64) -> Vec<NetInput> {
        let depth = self.section.prediction.input_buffer_ticks;
        let mut out = Vec::new();
        for (&player, buffer) in &mut self.inputs {
            for (tick, calls) in buffer.release(now, depth) {
                self.sights.on_release(player, tick, !calls.is_empty());
                let input = |call| NetInput::Predicted { player, tick, call };
                out.extend(calls.into_iter().map(input));
            }
        }
        out
    }

    /// Buffers a player's INPUTS message; a refused one is counted and changes nothing.
    fn on_inputs(
        &mut self,
        player: PlayerId,
        bytes: &Bytes,
        now: u64,
    ) -> Result<(), NetEngineError> {
        let buffer = self.inputs.entry(player).or_default();
        let (view, bytes) = split_view(bytes).inspect_err(|_| buffer.refuse())?;
        let checked = decode_inputs(&bytes).and_then(|frame| {
            for call in frame.ticks.iter().flatten() {
                crate::rpc::check_predicted(&self.rpc, call)?;
            }
            Ok(frame)
        });
        match checked {
            Ok(frame) => {
                let ticks = (frame.newest, frame.ticks.len());
                buffer.accept(frame, now)?;
                self.sights.on_inputs(player, view, ticks, now);
                Ok(())
            }
            Err(e) => {
                buffer.refuse();
                Err(e)
            }
        }
    }

    /// Removes a player at once (no event follows), dropping its replication state.
    pub fn kick(&mut self, player: PlayerId, reason: &str) -> Result<(), NetEngineError> {
        self.session.kick(player, reason)?;
        self.disconnect(player);
        Ok(())
    }

    /// Handles one session event; joins, leaves and RPCs become inputs to record.
    fn on_event(&mut self, world: &mut World, event: ServerEvent) -> Option<NetInput> {
        match event {
            ServerEvent::Joined { player, .. } => {
                self.connect(world, player);
                Some(NetInput::Joined { player })
            }
            ServerEvent::Reconnected { player, .. } => {
                self.connect(world, player);
                None
            }
            ServerEvent::Dropped { player, reason } => {
                tracing::info!(target: "concordia::net", player = player.0, ?reason, "player dropped; slot held");
                self.disconnect(player);
                None
            }
            ServerEvent::Left { player, reason } => {
                tracing::info!(target: "concordia::net", player = player.0, ?reason, "player left");
                self.disconnect(player);
                self.stats.remove(connection_of(player));
                Some(NetInput::Left { player })
            }
            ServerEvent::Refused { peer, reason } => {
                tracing::info!(target: "concordia::net", peer = peer.0, %reason, "join refused");
                None
            }
            ServerEvent::Message {
                player,
                channel,
                bytes,
            } => self.on_message(world, player, channel, &bytes),
        }
    }

    /// A game-channel message: RPCs become inputs, acks and check reports apply at once.
    fn on_message(
        &mut self,
        world: &mut World,
        player: PlayerId,
        channel: ChannelId,
        bytes: &Bytes,
    ) -> Option<NetInput> {
        let result = match channel {
            c if is_rpc_channel(c) => {
                return split_view(bytes)
                    .and_then(|(view, bytes)| Ok((view, crate::rpc::decode_call(&bytes)?)))
                    .map(|(view, call)| {
                        self.sights.on_rpc(player, view, world_tick(world));
                        NetInput::Rpc { player, call }
                    })
                    .inspect_err(|e| warn("malformed rpc", e))
                    .ok();
            }
            ACKS => self.on_acks(player, bytes),
            INPUTS => self.on_inputs(player, bytes, world_tick(world)),
            CHECKS => crate::checks::on_report(world, player, bytes),
            other => Err(NetEngineError::Net(
                concordia_net::NetError::UnknownChannel(other),
            )),
        };
        if let Err(e) = result {
            warn("message from a player ignored", &e);
        }
        None
    }

    /// Applies a player's acks to its connection.
    fn on_acks(&mut self, player: PlayerId, bytes: &[u8]) -> Result<(), NetEngineError> {
        let connection = connection_of(player);
        for sequence in decode_acks(bytes)? {
            self.replicator.ack(connection, sequence)?;
            self.sights.acked(player, sequence);
        }
        Ok(())
    }

    /// Applies one recorded or live input: announces joins and leaves, dispatches RPCs.
    fn apply_input(&mut self, world: &mut World, input: &NetInput) {
        let result = match input {
            NetInput::Rpc { player, call } | NetInput::Predicted { player, call, .. } => {
                crate::rpc::server_dispatch(world, &self.rpc, *player, call, &self.map)
            }
            NetInput::Viewed { player, seen } => {
                if let Some(views) = &self.views {
                    views.set(player.0, *seen);
                }
                Ok(())
            }
            _ => {
                if let (NetInput::Left { player }, Some(views)) = (input, &self.views) {
                    views.forget(player.0);
                }
                crate::record::announce(world, input)
            }
        };
        if let Err(e) = result {
            warn("network input not applied", &e);
        }
    }

    /// (Re)creates a player's connection and sends it a full join snapshot.
    fn connect(&mut self, world: &World, player: PlayerId) {
        if let Err(e) = self.try_connect(world, player) {
            warn("join snapshot not sent", &e);
        }
    }

    fn try_connect(&mut self, world: &World, player: PlayerId) -> Result<(), NetEngineError> {
        let connection = connection_of(player);
        let _ = self.replicator.remove_connection(connection);
        self.inputs.remove(&player);
        self.sights.forget(player);
        // Ids from the last tick end: a join must not write the world (replays see no joins).
        let source = TerraSource {
            world,
            table: &self.bridge,
            map: &self.map,
        }
        .read();
        let viewer = crate::relevance::viewer_of(world, &self.map, source.as_slice(), connection)
            .unwrap_or([0.0; 3]);
        let full = Budget::new(super::MAX_JOIN_SNAPSHOT)?;
        self.replicator.add_connection(connection, full, viewer)?;
        let packet = self
            .replicator
            .build_packet(connection, &source, &self.relevance)?;
        self.replicator.set_budget(connection, self.budget)?;
        self.record_packet(connection)?;
        self.session.send_snapshot(player, Bytes::from(packet))?;
        Ok(())
    }

    /// Forgets a player's replication state (a reconnect starts again from a full snapshot).
    fn disconnect(&mut self, player: PlayerId) {
        let _ = self.replicator.remove_connection(connection_of(player));
        self.inputs.remove(&player);
        self.sights.forget(player);
    }

    /// Builds and sends this tick's packet for every connection.
    fn replicate(&mut self, world: &World) -> Result<(), NetEngineError> {
        for (connection, packet) in self.build_packets(world)? {
            self.send_to(connection, SNAPSHOTS, packet);
        }
        Ok(())
    }

    /// This tick's snapshot message for every connection, viewers following their owned entities.
    fn build_packets(
        &mut self,
        world: &World,
    ) -> Result<Vec<(ConnectionId, Bytes)>, NetEngineError> {
        let source = TerraSource {
            world,
            table: &self.bridge,
            map: &self.map,
        }
        .read();
        crate::relevance::update_viewers(
            &mut self.replicator,
            world,
            &self.map,
            source.as_slice(),
        )?;
        let mut packets = Vec::new();
        for connection in self.replicator.connections() {
            let packet = self
                .replicator
                .build_packet(connection, &source, &self.relevance)?;
            self.record_packet(connection)?;
            let processed = player_of(connection).and_then(|player| {
                let tick = self.inputs.get(&player)?.processed()?;
                Some(processed_by_server(
                    tick,
                    player,
                    &self.bridge,
                    source.as_slice(),
                ))
            });
            packets.push((connection, with_header(processed, &packet)));
        }
        Ok(packets)
    }

    /// Counts the packet just built for `connection`, and notes its tick for the ack.
    fn record_packet(&mut self, connection: ConnectionId) -> Result<(), NetEngineError> {
        if let Some(breakdown) = self.replicator.last_breakdown(connection)? {
            self.stats.record_packet(connection, breakdown);
            if let Some(player) = player_of(connection) {
                self.sights.sent(player, breakdown.sequence, breakdown.tick);
            }
        }
        Ok(())
    }

    /// Sends one outgoing RPC to its owner or to every client it is relevant to.
    fn route(&mut self, call: &RpcCall, audience: Audience, world: &World) {
        let bytes = match crate::rpc::encode_call(call) {
            Ok(bytes) => bytes,
            Err(e) => return warn("rpc not encoded", &e),
        };
        for connection in self.audience(call, audience, world) {
            self.stats
                .record_rpc(connection, world_tick(world), &call.rpc, bytes.len());
            self.send_to(connection, rpc_channel(call), bytes.clone());
        }
    }

    /// The connections an outgoing RPC reaches.
    fn audience(&self, call: &RpcCall, audience: Audience, world: &World) -> Vec<ConnectionId> {
        match audience {
            Audience::Owner => self
                .map
                .entity(call.target)
                .and_then(|e| crate::roles::owner(world, e))
                .map(connection_of)
                .filter(|c| self.replicator.connections().contains(c))
                .into_iter()
                .collect(),
            Audience::Relevant => self
                .replicator
                .connections()
                .into_iter()
                .filter(|c| {
                    self.replicator
                        .relevant_entities(*c)
                        .is_ok_and(|ids| ids.contains(&call.target))
                })
                .collect(),
        }
    }

    /// Sends each connection what it acknowledged, every `checkpoint_every` ticks.
    fn checkpoint(&mut self, world: &World) {
        let tick = world_tick(world);
        let every = self.section.checkpoint_every;
        for connection in self.replicator.connections() {
            match crate::checks::checkpoint_for(&self.replicator, connection, tick, every) {
                Ok(Some(bytes)) => self.send_to(connection, CHECKS, bytes),
                Ok(None) => {}
                Err(e) => warn("checkpoint not built", &e),
            }
        }
    }

    /// Sends to a connection's player, logging (not failing) on a transport refusal.
    fn send_to(&mut self, connection: ConnectionId, channel: ChannelId, bytes: Bytes) {
        let Some(player) = player_of(connection) else {
            return;
        };
        if let Err(e) = self.session.send(player, channel, bytes) {
            warn("send to a player failed", &NetEngineError::Net(e));
        }
    }
}

/// A connection's per-tick budget: `[net]`'s, capped to what one SNAPSHOTS message may carry
/// besides its header.
fn snapshot_budget(
    section: &NetSection,
    transport: &dyn Transport,
) -> Result<Budget, NetEngineError> {
    let max = transport
        .max_message_len(SNAPSHOTS)
        .ok_or(concordia_net::NetError::UnknownChannel(SNAPSHOTS))?;
    let max = u32::try_from(max.saturating_sub(MAX_HEADER)).unwrap_or(u32::MAX);
    Ok(Budget::new(section.budget_bytes_per_tick.min(max))?)
}

/// Session settings from `[net]`: the player cap and the reconnect grace in ticks at `rate`.
fn server_config(
    section: &NetSection,
    build: BuildIdentity,
    rate: TickRate,
) -> Result<ServerConfig, NetEngineError> {
    let mut config = ServerConfig::new(CONTROL, build, PlayerCap::new(section.max_players)?);
    let grace = u64::from(section.reconnect_grace_secs.max(1)) * u64::from(rate.hz());
    config.grace = Ticks::new(grace)?;
    if config.token_lifetime.get() < grace * 2 {
        config.token_lifetime = Ticks::new(grace * 2)?;
    }
    Ok(config)
}

/// A player's replication connection (the same number).
pub fn connection_of(player: PlayerId) -> ConnectionId {
    ConnectionId(u32::from(player.0))
}

/// A connection's player, if the number fits.
pub fn player_of(connection: ConnectionId) -> Option<PlayerId> {
    u16::try_from(connection.0).ok().map(PlayerId)
}
