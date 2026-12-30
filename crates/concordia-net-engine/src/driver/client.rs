//! The client driver: joins, applies replicated snapshots, delivers server-sent RPCs, and sends
//! its own server RPCs and acks.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use concordia_core::time::TickRate;
use concordia_net::session::{
    BuildIdentity, ClientConfig, ClientEvent, PlayerId, SessionClient, SessionToken,
};
use concordia_net::{ChannelId, Transport};
use concordia_reflect::TypeRegistry;
use concordia_replication::snapshot::{AppliedPacket, ClientReplica};
use concordia_terra::{ComponentCodecs, PredictPass, SystemCtx, World};

use super::{encode_acks, is_rpc_channel, rpc_channel, warn, world_tick};
use crate::bridge::{ClientSpawns, PropertyTable, TRANSFORM};
use crate::config::{ACKS, CHECKS, CONTROL, INPUTS, PredictionSection, SNAPSHOTS};
use crate::interp::{Applied, Interpolation};
use crate::predict::{Prediction, Side, split_header};
use crate::rewind::{MAX_VIEW_HEADER, with_view};
use crate::rpc::{RaisedRpc, RpcRegistry, WaitingRpcs, address, client_raised};
use crate::simulate::{ClientLink, SimulateSection};
use crate::{ConnectionState, NetConnection, NetEngineError, NetMap, NetRole};

/// Between looks at whether the server has let a leaving player go.
const LEAVE_POLL: Duration = Duration::from_millis(2);

/// The client side of a running session.
pub struct NetClient {
    session: SessionClient<ClientLink>,
    /// One tick, for the simulated link's clock.
    tick: Duration,
    replica: ClientReplica,
    bridge: PropertyTable,
    rpc: RpcRegistry,
    map: NetMap,
    codecs: Arc<ComponentCodecs>,
    refused: Option<String>,
    /// The connection ended.
    lost: bool,
    /// The join snapshot is applied, so targets have network ids.
    joined: bool,
    waiting: WaitingRpcs,
    /// RPCs the prediction pass took from the world that aren't its inputs, for the tick's end.
    raised: Vec<RaisedRpc>,
    prediction: Prediction,
    interpolation: Interpolation,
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
            session: SessionClient::new(ClientLink::new(transport), config)?,
            tick: tick_of(TickRate::HZ_60),
            replica: crate::relevance::replica_for(&bridge)?,
            bridge,
            rpc: RpcRegistry::from_registry(registry)?,
            map: NetMap::default(),
            codecs: Arc::new(ComponentCodecs::new(registry)),
            refused: None,
            lost: false,
            joined: false,
            waiting: WaitingRpcs::default(),
            raised: Vec::new(),
            prediction: Prediction::default(),
            interpolation: Interpolation::default(),
        })
    }

    /// The same client, predicting as `section` says (checked; without this call it doesn't).
    pub fn with_prediction(mut self, section: PredictionSection) -> Result<Self, NetEngineError> {
        section.check()?;
        self.prediction = Prediction::new(section);
        Ok(self)
    }

    /// The same client, showing what it doesn't predict `delay_ms` behind the server (`[net]
    /// interpolation_ms`; without this call, and at 0, every value at once). `rate` is the
    /// simulation's, on both sides.
    pub fn with_interpolation(mut self, delay_ms: u32, rate: TickRate) -> Self {
        self.interpolation = Interpolation::new(delay_ms, rate);
        self
    }

    /// The same client behind a simulated link (`[net.simulate]`, checked); `rate` is the
    /// simulation's, whose ticks move the link's clock.
    pub fn with_simulation(
        mut self,
        section: SimulateSection,
        rate: TickRate,
    ) -> Result<Self, NetEngineError> {
        self.tick = tick_of(rate);
        self.simulate(section)?;
        Ok(self)
    }

    /// Simulates `section` on the connection from now on. Errors, changing nothing, on a bad one.
    pub fn simulate(&mut self, section: SimulateSection) -> Result<(), NetEngineError> {
        self.session.transport_mut().simulate(section)
    }

    /// What the connection simulates now.
    pub fn simulated(&self) -> SimulateSection {
        self.session.transport().section()
    }

    /// The client's interpolation.
    pub fn interpolation(&self) -> &Interpolation {
        &self.interpolation
    }

    /// Runs the predicted systems on this tick's inputs and corrects earlier ticks; does nothing
    /// before the join or with prediction off.
    pub fn predict(&mut self, world: &mut World, ctx: &SystemCtx<'_>, pass: &mut PredictPass<'_>) {
        if !self.joined || !self.prediction.enabled() {
            return;
        }
        let Some(player) = self.session.player() else {
            return;
        };
        let raised = client_raised(world, &self.rpc);
        let side = Side {
            player,
            replica: &self.replica,
            table: &self.bridge,
            codecs: &self.codecs,
            map: &self.map,
            rpcs: &self.rpc,
            max_message: self.max_inputs(),
        };
        let interpolation = &mut self.interpolation;
        let others = self
            .prediction
            .predict(world, ctx, pass, &side, interpolation, raised);
        self.raised.extend(others);
    }

    /// The client's prediction.
    pub fn prediction(&self) -> &Prediction {
        &self.prediction
    }

    /// The most bytes an INPUTS message may take.
    fn max_inputs(&self) -> usize {
        self.session
            .transport()
            .max_message_len(INPUTS)
            .unwrap_or(0)
            .saturating_sub(MAX_VIEW_HEADER)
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
        self.interpolation.begin();
        self.session.transport_mut().advance(self.tick)?;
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
        let prediction = &self.prediction;
        self.interpolation
            .advance(world, |e| prediction.predicts(e, TRANSFORM));
        self.show_connection(world)
    }

    /// How the connection stands.
    pub fn connection(&self) -> NetConnection {
        let state = match (&self.refused, self.lost, self.joined) {
            (Some(_), ..) => ConnectionState::Refused,
            (None, true, _) => ConnectionState::Lost,
            (None, false, true) => ConnectionState::Joined,
            (None, false, false) => ConnectionState::Connecting,
        };
        NetConnection {
            state,
            player: self.session.player().map(|p| p.0),
        }
    }

    /// Keeps the session entity's `NetConnection` current.
    fn show_connection(&self, world: &mut World) -> Result<(), NetEngineError> {
        let now = self.connection();
        let session = crate::record::session_entity(world)?;
        if world.get::<NetConnection>(session) == Some(&now) {
            return Ok(());
        }
        world
            .insert(session, now)
            .map(drop)
            .map_err(|e| NetEngineError::World(format!("showing the connection: {e}")))
    }

    /// Tick end: sends the server RPCs raised this tick (after any that waited for the join),
    /// then acks for applied packets. Before the join, RPCs wait.
    /// Once the connection has ended, what is raised is dropped.
    pub fn send(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        if self.lost {
            self.raised.clear();
            client_raised(world, &self.rpc);
            return Ok(());
        }
        if self.joined {
            self.send_rpcs(world)?;
        } else {
            self.hold_rpcs(world);
        }
        self.send_inputs();
        if self.session.player().is_some() {
            for message in encode_acks(&self.replica.take_acks()) {
                self.send_on(ACKS, message);
            }
        }
        Ok(())
    }

    /// Sends every input the server hasn't processed, if anything is predicted.
    fn send_inputs(&mut self) {
        match self.prediction.message(self.max_inputs()) {
            None => {}
            Some(Ok(bytes)) => self.send_with_view(INPUTS, bytes),
            Some(Err(e)) => warn("inputs not sent", &e),
        }
    }

    /// Sends the RPCs that waited for the join, then this tick's (predicted inputs raised after the
    /// prediction pass wait for the next one).
    fn send_rpcs(&mut self, world: &mut World) -> Result<(), NetEngineError> {
        let mut rpcs = self.waiting.take();
        rpcs.append(&mut self.raised);
        let late = client_raised(world, &self.rpc);
        rpcs.extend(self.prediction.keep_late(&self.rpc, late));
        let addressed = rpcs.iter().filter_map(|rpc| address(rpc, &self.map));
        for call in &addressed.collect::<Vec<_>>() {
            match crate::rpc::encode_call(call) {
                Ok(bytes) => self.send_with_view(rpc_channel(call), bytes),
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

    /// Leaves for good and waits, for `longest` at most, until the server has let go, so the player
    /// doesn't stay behind as one who dropped out. For when the engine stops.
    pub fn leave_now(&mut self, longest: Duration) -> Result<(), NetEngineError> {
        self.leave()?;
        self.session.transport_mut().hurry()?;
        let begun = Instant::now();
        let ended = |e: &ClientEvent| matches!(e, ClientEvent::Disconnected { .. });
        while !self.session.poll().iter().any(ended) && begun.elapsed() < longest {
            std::thread::sleep(LEAVE_POLL);
        }
        Ok(())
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
                self.lost = true;
            }
            ClientEvent::Message { channel, bytes } => self.on_message(world, channel, bytes),
        }
    }

    fn on_message(&mut self, world: &mut World, channel: ChannelId, bytes: Bytes) {
        let result = match channel {
            SNAPSHOTS => split_header(&bytes).map(|(processed, packet)| {
                if let Some(applied) = self.on_snapshot(world, packet) {
                    self.prediction.on_header(applied.sequence, processed);
                }
            }),
            c if is_rpc_channel(c) => self.on_rpc(world, &bytes),
            CHECKS => self.on_check(world, &bytes),
            other => Err(NetEngineError::Net(
                concordia_net::NetError::UnknownChannel(other),
            )),
        };
        if let Err(e) = result {
            warn("message from the server ignored", &e);
        }
    }

    /// Raises an RPC from the server, unless it is a cosmetic this client predicted and played.
    fn on_rpc(&mut self, world: &mut World, bytes: &[u8]) -> Result<(), NetEngineError> {
        let call = crate::rpc::decode_call(bytes)?;
        match self.prediction.already_played(&call) {
            true => Ok(()),
            false => crate::rpc::client_deliver(world, &self.rpc, &call, &self.map),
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
    fn on_snapshot(&mut self, world: &mut World, bytes: Bytes) -> Option<AppliedPacket> {
        let result = self.replica.apply(&bytes).map_err(NetEngineError::from);
        let result = result.and_then(|applied| {
            crate::bridge::apply_to_world(
                world,
                &self.bridge,
                &self.replica,
                &applied,
                &mut self.map,
            )?;
            let applied_to = Applied {
                packet: applied,
                replica: &self.replica,
                table: &self.bridge,
                map: &self.map,
            };
            self.interpolation.note(world, &applied_to);
            crate::record::log_snapshot(world, world_tick(world), applied, bytes);
            Ok(applied)
        });
        result.inspect_err(|e| warn("snapshot not applied", e)).ok()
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

    /// Sends a message saying what the player saw when it raised it, if that fits.
    fn send_with_view(&mut self, channel: ChannelId, bytes: Bytes) {
        let max = self.session.transport().max_message_len(channel);
        let fits = max.is_none_or(|max| bytes.len() + MAX_VIEW_HEADER <= max);
        let view = self.interpolation.on_screen().filter(|_| fits);
        self.send_on(channel, with_view(view, &bytes));
    }

    fn send_on(&mut self, channel: ChannelId, bytes: Bytes) {
        if let Err(e) = self.session.send(channel, bytes) {
            warn("send to the server failed", &NetEngineError::Net(e));
        }
    }
}

/// How long one tick at `rate` takes.
fn tick_of(rate: TickRate) -> Duration {
    Duration::from_secs(1) / rate.hz()
}
