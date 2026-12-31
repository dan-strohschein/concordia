//! 22.2d: the Engine API and MCP tools: `net.session.start`, `net.session.stop`, `net.inspect`
//! and `net.stats`. They reach the running driver through the module's [`NetHandle`].

use concordia_api::{
    ApiError, ApiErrorKind, CallCtx, Engine, EntityRef, Method, MethodInfo, WorldSel,
};
use concordia_command::Actor;
use concordia_net::session::PlayerId;
use concordia_reflect::Reflect;
use concordia_replication::snapshot::Visibility;
use concordia_replication::{ConnectionId, PropertyId};
use concordia_terra::NetRunRole;
use serde::{Deserialize, Serialize};

use crate::bridge::PropertyTable;
use crate::driver::{NetClient, NetDriver, NetServer};
use crate::module::NetHandle;
use crate::stats::{ConnectionStats, Tally};
use crate::{ConnectionState, NetEngineError, NetRole, NetSection, SimulateSection};

/// Entries `net.stats` lists per table by default.
const DEFAULT_TOP: u32 = 20;

/// Which side of a session to start.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum SessionRole {
    /// The authority: listens on `bind` and replicates the play world.
    server,
    /// A player: joins the server at `connect`.
    client,
}

/// Start a network session in this engine: a server (listening on bind) or a client (joining connect). Defaults come from [net] in concordia.toml; start the server first, since clients pin the certificate it writes. The session runs with the play simulation (sim.play / sim.step); stop it with net.session.stop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetSessionStart;

/// `net.session.start` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetSessionStartParams {
    /// server or client (default: [net] role).
    pub role: Option<SessionRole>,
    /// The server's listen address, e.g. "0.0.0.0:7777" (default: [net] bind).
    pub bind: Option<String>,
    /// The server a client joins, e.g. "127.0.0.1:7777" (default: [net] connect).
    pub connect: Option<String>,
    /// Who is starting it (required; logged).
    pub actor: Option<Actor>,
}

/// `net.session.start` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetSessionStartResult {
    /// The role started.
    pub role: SessionRole,
    /// The address listened on (server) or joined (client).
    pub address: String,
}

/// Stop the running network session (a client leaves the server; a server drops every player).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetSessionStop;

/// `net.session.stop` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetSessionStopParams {
    /// Who is stopping it (required; logged).
    pub actor: Option<Actor>,
}

/// `net.session.stop` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetSessionStopResult {
    /// The role that stopped, if a session was running.
    pub stopped: Option<SessionRole>,
}

/// Explain what one player's client sees of an entity and why (server only): sent, not relevant (with the distance and the relevance radius), dormant, starved by the bandwidth budget, over the budget, or not replicated at all. Use it to debug an entity missing on a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetInspect;

/// `net.inspect` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetInspectParams {
    /// The player's number (net.stats lists connected players).
    pub player: u16,
    /// The entity, in the server's play world.
    pub entity: EntityRef,
}

/// What a client sees of an entity.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum SeenAs {
    /// The client has it, up to date or with its latest changes on the way.
    sent,
    /// Outside the player's relevance radius.
    not_relevant,
    /// The client has it; unchanged for a while, so it costs nothing until it changes.
    dormant,
    /// Changes wait behind higher-priority entities in the bandwidth budget.
    starved,
    /// Its next record is bigger than the whole per-tick budget.
    over_budget,
    /// No replicated field: the server never sends it.
    not_replicated,
    /// Not in the last replicated tick (just created or despawned).
    unknown,
}

/// `net.inspect` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetInspectResult {
    /// What the client sees.
    pub seen: SeenAs,
    /// Why, in plain words, with what to change.
    pub reason: String,
    /// The entity's network id, if it has one.
    pub net_id: Option<u32>,
    /// The player owning the entity, if any (owners always see their entities).
    pub owner: Option<u16>,
    /// Metres from the player's view point on the XZ plane (not_relevant only).
    pub distance: Option<f32>,
    /// The relevance radius in metres ([net] relevance_radius).
    pub radius: Option<f32>,
    /// Its priority last tick (starved only; it rises each tick it waits).
    pub priority: Option<f32>,
    /// The player's bytes per tick ([net] budget_bytes_per_tick).
    pub budget_bytes_per_tick: u32,
    /// Entities this player's client currently holds.
    pub relevant_entities: u32,
}

/// Bandwidth per player on the server, prediction on a client (corrections, ticks run again and the component that differed). Per player: bytes and packets on the last tick and the whole session, the entities and properties that cost the most, and RPC traffic. Use it to find what fills the budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetStatsMethod;

/// `net.stats` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetStatsParams {
    /// One player's number (default: every connected player).
    pub player: Option<u16>,
    /// Rows per table, largest first (default 20).
    pub top: Option<u32>,
}

/// `net.stats` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetStatsResult {
    /// This engine's role.
    pub role: SessionRole,
    /// Per player, in number order (empty on a client: statistics are kept on the server).
    pub players: Vec<PlayerBandwidth>,
    /// How this client's connection stands (clients only).
    pub connection: Option<ClientConnection>,
    /// This client's prediction, when `[net.prediction]` is on (clients only).
    pub prediction: Option<ClientPrediction>,
    /// How far behind this client shows what it doesn't predict (clients only).
    pub interpolation: Option<ClientInterpolation>,
    /// Queries that found bodies where a player saw them (servers with rewind_cap_ms above 0).
    pub rewinds: Option<ServerRewinds>,
}

/// A client's connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClientConnection {
    /// How it stands.
    pub state: ConnectionState,
    /// This client's player number, once it joined.
    pub player: Option<u16>,
    /// Why the server refused it, if it did.
    pub refused: Option<String>,
    /// The bad connection simulated now (net.simulate).
    pub simulated: SimulatedLink,
}

/// A connection made worse on purpose. Every number is one way and applies both ways.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub struct SimulatedLink {
    /// Milliseconds added to every message, so the round trip gets twice this.
    pub latency_ms: u32,
    /// How much each message's latency varies, in milliseconds more or less.
    pub jitter_ms: u32,
    /// The share of unreliable messages lost, 0 to 1.
    pub loss: f64,
}

impl From<SimulateSection> for SimulatedLink {
    fn from(s: SimulateSection) -> Self {
        Self {
            latency_ms: s.latency_ms,
            jitter_ms: s.jitter_ms,
            loss: s.loss,
        }
    }
}

impl From<SimulatedLink> for SimulateSection {
    fn from(l: SimulatedLink) -> Self {
        Self {
            latency_ms: l.latency_ms,
            jitter_ms: l.jitter_ms,
            loss: l.loss,
        }
    }
}

/// Make this client's connection to its server worse, or normal again, while it plays: latency, jitter and loss, each one way. What you leave out stays as it is; all zero is off. Runs on a client; in a play-test started here, use net.playtest.link instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetSimulate;

/// `net.simulate` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetSimulateParams {
    /// Milliseconds added to every message (0 to 2000).
    pub latency_ms: Option<u32>,
    /// How much each message's latency varies, in milliseconds more or less (0 to 2000).
    pub jitter_ms: Option<u32>,
    /// The share of unreliable messages lost, 0 to 1.
    pub loss: Option<f64>,
    /// Who is changing it (required; logged).
    pub actor: Option<Actor>,
}

/// What a client's interpolation did this session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClientInterpolation {
    /// The delay in effect ([net] interpolation_ms; 0: every value at once).
    pub delay_ms: u32,
    /// How far what is shown now is behind the newest snapshot; negative while snapshots are late.
    pub behind_newest_ms: Option<f64>,
    /// Ticks on which something was shown past its newest snapshot: often means raise the delay.
    pub extrapolated_ticks: u64,
    /// Ticks on which something stood still because snapshots were too late even for that.
    pub held_ticks: u64,
}

/// What a server's rewound queries did this session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ServerRewinds {
    /// Queries answered as a player saw the world.
    pub used: u64,
    /// Queries refused: the player saw it longer ago than [net] rewind_cap_ms, or sent nothing yet.
    pub refused: u64,
    /// Times a client claimed a view its acknowledged snapshots don't allow; it was moved into range.
    pub clamped: u64,
}

/// What a client's prediction did this session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClientPrediction {
    /// Entities predicted now.
    pub entities: u32,
    /// Times the server's state differed from the predicted one.
    pub corrections: u64,
    /// Ticks run again after corrections.
    pub rerun_ticks: u64,
    /// Corrections past max_rerun_ticks, which showed the server's state instead.
    pub past_cap: u64,
    /// Predicted actions the server didn't start; they were rolled back.
    pub rejected_actions: u64,
    /// The component that differed last: a predicted system reads something it doesn't predict.
    pub last_component: Option<String>,
}

/// One player's bandwidth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PlayerBandwidth {
    /// The player's number.
    pub player: u16,
    /// Its bytes per tick, if still connected.
    pub budget_bytes_per_tick: Option<u32>,
    /// The tick `last_tick` covers.
    pub tick: Option<u64>,
    /// The last tick.
    pub last_tick: Bandwidth,
    /// The whole session.
    pub total: Bandwidth,
}

/// Bytes over a span of ticks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Bandwidth {
    /// Replication bytes.
    pub bytes: u64,
    /// Replication packets.
    pub packets: u64,
    /// RPC bytes.
    pub rpc_bytes: u64,
    /// RPCs sent.
    pub rpcs: u64,
    /// The costliest entities.
    pub entities: Vec<EntityBandwidth>,
    /// The costliest properties, summed over entities.
    pub properties: Vec<PropertyBandwidth>,
    /// RPC traffic per RPC type.
    pub rpc_types: Vec<RpcBandwidth>,
}

/// One entity's bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EntityBandwidth {
    /// Its network id.
    pub net_id: u32,
    /// Its replicated components.
    pub archetype: String,
    /// Its bytes.
    pub bytes: u64,
    /// Its records (spawns, updates, despawns).
    pub records: u64,
}

/// One property's bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PropertyBandwidth {
    /// Component.field.
    pub property: String,
    /// Its bytes.
    pub bytes: u64,
}

/// One RPC type's bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RpcBandwidth {
    /// The RPC type.
    pub rpc: String,
    /// Calls sent.
    pub calls: u64,
    /// Their bytes.
    pub bytes: u64,
}

impl Method for NetSessionStart {
    const NAME: &'static str = "net.session.start";
    const MUTATES: bool = true;
    type Params = NetSessionStartParams;
    type Result = NetSessionStartResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: NetSessionStartParams,
    ) -> Result<NetSessionStartResult, ApiError> {
        let section = session_section(engine, &p)?;
        let role = session_role(section.role).ok_or_else(|| internal_msg("standalone"))?;
        let address = match role {
            SessionRole::server => section.bind.clone(),
            SessionRole::client => section.connect.clone(),
        };
        open_session(engine, &section)?;
        Ok(NetSessionStartResult { role, address })
    }
}

/// Opens `section`'s session in this engine, whether it plays already or will later. Errors when
/// one runs, or it can't open.
pub fn open_session(engine: &mut Engine, section: &NetSection) -> Result<(), ApiError> {
    let handle = handle(engine)?;
    if handle.is_running() {
        return Err(invalid(
            "a network session is already running; call net.session.stop first",
        ));
    }
    let build = crate::module::build_identity(engine).map_err(internal)?;
    let driver = crate::module::start_driver(
        section,
        engine.registry(),
        build,
        engine.sim_rate(),
        engine.project(),
    )
    .map_err(start_error)?;
    let templates = crate::module::template_library(engine);
    if let (_, Some(world)) = engine.state_and_play_mut::<NetHandle>() {
        driver.prepare(world, templates);
    }
    if let Err(e) = engine.set_play_net_role(crate::roles::run_role(section.role)) {
        release_play(engine, &driver);
        return Err(e);
    }
    handle.set(driver);
    Ok(())
}

impl Method for NetSessionStop {
    const NAME: &'static str = "net.session.stop";
    const MUTATES: bool = true;
    type Params = NetSessionStopParams;
    type Result = NetSessionStopResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: NetSessionStopParams,
    ) -> Result<NetSessionStopResult, ApiError> {
        let mut stopped = handle(engine)?.take();
        let role = stopped.as_ref().and_then(|d| session_role(d.role()));
        if let Some(NetDriver::Client(client)) = &mut stopped
            && client.player().is_some()
            && let Err(e) = client.leave_now(crate::module::LEAVE_WAIT)
        {
            tracing::warn!(target: "concordia::net", error = %e, "leave not sent");
        }
        if let Some(driver) = &stopped {
            release_play(engine, driver);
            engine.set_play_net_role(NetRunRole::Standalone)?;
        }
        Ok(NetSessionStopResult { stopped: role })
    }
}

impl Method for NetInspect {
    const NAME: &'static str = "net.inspect";
    const MUTATES: bool = false;
    type Params = NetInspectParams;
    type Result = NetInspectResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: NetInspectParams,
    ) -> Result<NetInspectResult, ApiError> {
        let handle = handle(engine)?;
        let guard = handle.lock();
        let server = server_of(guard.as_ref(), "net.inspect")?;
        let world = engine.world(WorldSel::play)?;
        let entity = p.entity.resolve(world).map_err(|e| e.at("/entity"))?;
        let connection = connected(server, p.player)?;
        let owner = crate::roles::owner(world, entity).map(|o| o.0);
        let visibility = match server.map().net(entity) {
            None => Visibility::NotReplicated,
            Some(net) => server
                .replicator()
                .explain(connection, net, server.relevance())
                .map_err(|e| internal(e.into()))?,
        };
        Ok(inspect_result(
            server,
            connection,
            p.player,
            visibility,
            owner,
            entity_net(server, entity),
        ))
    }
}

impl Method for NetStatsMethod {
    const NAME: &'static str = "net.stats";
    const MUTATES: bool = false;
    type Params = NetStatsParams;
    type Result = NetStatsResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: NetStatsParams,
    ) -> Result<NetStatsResult, ApiError> {
        let handle = handle(engine)?;
        let guard = handle.lock();
        let driver = guard.as_ref().ok_or_else(not_running)?;
        let server = match driver {
            NetDriver::Server(server) => server,
            NetDriver::Client(client) => {
                return Ok(NetStatsResult {
                    role: SessionRole::client,
                    players: Vec::new(),
                    connection: Some(client_connection(client)),
                    prediction: client_prediction(client),
                    interpolation: Some(client_interpolation(client)),
                    rewinds: None,
                });
            }
        };
        if let Some(player) = p.player {
            connected(server, player)?;
        }
        let top = p.top.unwrap_or(DEFAULT_TOP) as usize;
        let players = server
            .stats()
            .connections()
            .filter(|(c, _)| p.player.is_none_or(|n| *c == connection(n)))
            .filter_map(|(c, s)| player_bandwidth(server, c, s, top))
            .collect();
        Ok(NetStatsResult {
            role: SessionRole::server,
            players,
            connection: None,
            prediction: None,
            interpolation: None,
            rewinds: server_rewinds(server),
        })
    }
}

impl Method for NetSimulate {
    const NAME: &'static str = "net.simulate";
    const MUTATES: bool = true;
    type Params = NetSimulateParams;
    type Result = SimulatedLink;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: NetSimulateParams,
    ) -> Result<SimulatedLink, ApiError> {
        let handle = handle(engine)?;
        let now = match handle.lock().as_ref().ok_or_else(not_running)? {
            NetDriver::Client(client) => SimulatedLink::from(client.simulated()),
            NetDriver::Server(_) => {
                return Err(invalid(
                    "net.simulate runs on a client: a server simulates no bad connection",
                ));
            }
        };
        let link = now.with(p.latency_ms, p.jitter_ms, p.loss);
        handle.simulate(link.into()).map_err(start_error)?;
        Ok(link)
    }
}

impl SimulatedLink {
    /// This link with what is given changed.
    pub fn with(self, latency_ms: Option<u32>, jitter_ms: Option<u32>, loss: Option<f64>) -> Self {
        Self {
            latency_ms: latency_ms.unwrap_or(self.latency_ms),
            jitter_ms: jitter_ms.unwrap_or(self.jitter_ms),
            loss: loss.unwrap_or(self.loss),
        }
    }
}

/// How a client's connection stands.
fn client_connection(client: &NetClient) -> ClientConnection {
    let connection = client.connection();
    ClientConnection {
        state: connection.state,
        player: connection.player,
        refused: client.refused().map(str::to_owned),
        simulated: client.simulated().into(),
    }
}

/// A client's prediction, when it is on.
fn client_prediction(client: &NetClient) -> Option<ClientPrediction> {
    let prediction = client.prediction();
    let stats = prediction.stats();
    prediction.enabled().then(|| ClientPrediction {
        entities: u32::try_from(prediction.entities().count()).unwrap_or(u32::MAX),
        corrections: stats.corrections,
        rerun_ticks: stats.rerun_ticks,
        past_cap: stats.past_cap,
        rejected_actions: stats.rejected_actions,
        last_component: stats.last_component.map(str::to_owned),
    })
}

/// A client's interpolation.
fn client_interpolation(client: &NetClient) -> ClientInterpolation {
    let interpolation = client.interpolation();
    let stats = interpolation.stats();
    ClientInterpolation {
        delay_ms: interpolation.delay_ms(),
        behind_newest_ms: interpolation.behind_ms(),
        extrapolated_ticks: stats.extrapolated_ticks,
        held_ticks: stats.held_ticks,
    }
}

/// A server's rewound queries, when it rewinds.
fn server_rewinds(server: &NetServer) -> Option<ServerRewinds> {
    let stats = server.views()?.stats();
    Some(ServerRewinds {
        used: stats.used,
        refused: stats.refused,
        clamped: server.clamped_views(),
    })
}

/// The `net.*` methods, for `NetModule::methods`.
pub fn methods() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<NetSessionStart>(),
        MethodInfo::of::<NetSessionStop>(),
        MethodInfo::of::<NetInspect>(),
        MethodInfo::of::<NetStatsMethod>(),
        MethodInfo::of::<NetSimulate>(),
    ]
}

/// The module's handle (cloned: it is shared).
fn handle(engine: &Engine) -> Result<NetHandle, ApiError> {
    engine.state::<NetHandle>().cloned().ok_or_else(|| {
        invalid("networking is off: add a [net] section to concordia.toml and restart the engine")
    })
}

/// `[net]` with the call's overrides; errors when the result names no role or is invalid.
fn session_section(engine: &Engine, p: &NetSessionStartParams) -> Result<NetSection, ApiError> {
    let mut section = handle(engine)?.section().clone();
    if let Some(role) = p.role {
        section.role = match role {
            SessionRole::server => NetRole::Server,
            SessionRole::client => NetRole::Client,
        };
    }
    if let Some(bind) = &p.bind {
        section.bind.clone_from(bind);
    }
    if let Some(connect) = &p.connect {
        section.connect.clone_from(connect);
    }
    if section.role == NetRole::Standalone {
        return Err(invalid("pass role (server or client): [net] role is standalone").at("/role"));
    }
    section.check().map_err(|e| invalid(e.to_string()))?;
    Ok(section)
}

/// Hands the play world, if any, back to local play.
fn release_play(engine: &mut Engine, driver: &NetDriver) {
    if let (_, Some(world)) = engine.state_and_play_mut::<NetHandle>() {
        driver.release(world);
    }
}

fn session_role(role: NetRole) -> Option<SessionRole> {
    match role {
        NetRole::Server => Some(SessionRole::server),
        NetRole::Client => Some(SessionRole::client),
        NetRole::Standalone => None,
    }
}

fn server_of<'a>(driver: Option<&'a NetDriver>, method: &str) -> Result<&'a NetServer, ApiError> {
    match driver.ok_or_else(not_running)? {
        NetDriver::Server(s) => Ok(s),
        NetDriver::Client(_) => Err(invalid(format!(
            "{method} runs on the server, which decides what each client sees; call it there"
        ))),
    }
}

/// The player's connection; errors naming the connected players when it isn't one of them.
fn connected(server: &NetServer, player: u16) -> Result<ConnectionId, ApiError> {
    let players = server.players();
    if players.contains(&PlayerId(player)) {
        return Ok(connection(player));
    }
    let list: Vec<String> = players.iter().map(|p| p.0.to_string()).collect();
    Err(invalid(format!(
        "player {player} is not connected (connected: {})",
        if list.is_empty() {
            "none".into()
        } else {
            list.join(", ")
        }
    ))
    .at("/player"))
}

fn connection(player: u16) -> ConnectionId {
    crate::driver::connection_of(PlayerId(player))
}

fn entity_net(server: &NetServer, entity: concordia_core::id::EntityId) -> Option<u32> {
    server.map().net(entity).map(|n| n.0)
}

fn inspect_result(
    server: &NetServer,
    connection: ConnectionId,
    player: u16,
    visibility: Visibility,
    owner: Option<u16>,
    net_id: Option<u32>,
) -> NetInspectResult {
    let replicator = server.replicator();
    let section = server.section();
    let budget = replicator
        .budget(connection)
        .map_or(section.budget_bytes_per_tick, |b| b.bytes_per_tick);
    let relevant = replicator
        .relevant_entities(connection)
        .map_or(0, |ids| ids.len() as u32);
    let (seen, distance, radius, priority) = match visibility {
        Visibility::Sent => (SeenAs::sent, None, None, None),
        Visibility::NotRelevant { distance, radius } => {
            (SeenAs::not_relevant, Some(distance), radius, None)
        }
        Visibility::Dormant => (SeenAs::dormant, None, None, None),
        Visibility::Starved { priority } => (SeenAs::starved, None, None, Some(priority)),
        Visibility::OverBudget => (SeenAs::over_budget, None, None, None),
        Visibility::NotReplicated => (SeenAs::not_replicated, None, None, None),
        Visibility::Unknown => (SeenAs::unknown, None, None, None),
    };
    let reason = explain_in_words(player, visibility, budget, section);
    NetInspectResult {
        seen,
        reason,
        net_id,
        owner,
        distance,
        radius: radius.or(Some(section.relevance_radius)),
        priority,
        budget_bytes_per_tick: budget,
        relevant_entities: relevant,
    }
}

/// The reason, in plain words, with what to change.
fn explain_in_words(player: u16, v: Visibility, budget: u32, section: &NetSection) -> String {
    match v {
        Visibility::Sent => format!(
            "Player {player}'s client has this entity; the server sent it and is sending its changes."
        ),
        Visibility::NotRelevant {
            distance,
            radius: Some(radius),
        } if distance > radius => format!(
            "Player {player} doesn't see it: it is {distance:.1} m from the player's view point, \
             beyond the {radius:.1} m relevance radius. Move them closer, raise [net] \
             relevance_radius, or make the player its owner (NetOwner): owners always see their \
             entities."
        ),
        Visibility::NotRelevant { distance, .. } => format!(
            "Player {player} doesn't see it: the relevance rule left it out on the last tick \
             ({distance:.1} m from the view point). If it just came into range it arrives on the \
             next tick."
        ),
        Visibility::Dormant => format!(
            "Player {player}'s client has it. It hasn't changed for {} ticks ([net] \
             dormant_after_ticks), so it is dormant and costs nothing until it changes.",
            section.dormant_after_ticks
        ),
        Visibility::Starved { priority } => format!(
            "Player {player}'s client is waiting for it: higher-priority entities filled the \
             {budget}-byte budget on the last tick. Its priority ({priority:.1}) rises every tick \
             it waits, so it goes out soon; raise [net] budget_bytes_per_tick if this persists."
        ),
        Visibility::OverBudget => format!(
            "Player {player} never gets it: its next record is bigger than the whole \
             {budget}-byte budget. Raise [net] budget_bytes_per_tick, or replicate fewer or \
             quantized fields."
        ),
        Visibility::NotReplicated => "No client sees it: it has no replicated field. Mark the \
             fields clients need with #[reflect(replicated)] (or replicated in a script \
             component), or add NetReplicated to share just its Transform."
            .into(),
        Visibility::Unknown => "It wasn't in the last replicated tick (created or despawned \
             since). Step the simulation and ask again."
            .into(),
    }
}

fn player_bandwidth(
    server: &NetServer,
    connection: ConnectionId,
    stats: &ConnectionStats,
    top: usize,
) -> Option<PlayerBandwidth> {
    let player = crate::driver::player_of(connection)?;
    let table = server.property_table();
    Some(PlayerBandwidth {
        player: player.0,
        budget_bytes_per_tick: server
            .replicator()
            .budget(connection)
            .ok()
            .map(|b| b.bytes_per_tick),
        tick: stats.tick,
        last_tick: bandwidth(&stats.last_tick, table, top),
        total: bandwidth(&stats.total, table, top),
    })
}

fn bandwidth(tally: &Tally, table: &PropertyTable, top: usize) -> Bandwidth {
    let mut entities: Vec<EntityBandwidth> = tally
        .entities
        .iter()
        .map(|(id, e)| EntityBandwidth {
            net_id: id.0,
            archetype: archetype_name(table, &e.archetype),
            bytes: e.bytes,
            records: e.records,
        })
        .collect();
    entities.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.net_id.cmp(&b.net_id)));
    entities.truncate(top);
    let mut properties: Vec<PropertyBandwidth> = tally
        .by_property()
        .into_iter()
        .map(|(id, bytes)| PropertyBandwidth {
            property: property_name(table, id),
            bytes,
        })
        .collect();
    properties.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.property.cmp(&b.property)));
    properties.truncate(top);
    let mut rpc_types: Vec<RpcBandwidth> = tally
        .rpc_types
        .iter()
        .map(|(rpc, t)| RpcBandwidth {
            rpc: rpc.clone(),
            calls: t.calls,
            bytes: t.bytes,
        })
        .collect();
    rpc_types.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.rpc.cmp(&b.rpc)));
    rpc_types.truncate(top);
    Bandwidth {
        bytes: tally.bytes,
        packets: tally.packets,
        rpc_bytes: tally.rpc_bytes,
        rpcs: tally.rpcs,
        entities,
        properties,
        rpc_types,
    }
}

fn archetype_name(table: &PropertyTable, archetype: &str) -> String {
    table
        .archetype_names(archetype)
        .map(|names| names.join("+"))
        .unwrap_or_else(|_| archetype.to_owned())
}

fn property_name(table: &PropertyTable, id: PropertyId) -> String {
    table.property(id).map_or_else(
        || format!("#{}", id.0),
        |p| format!("{}.{}", p.component, p.field),
    )
}

fn not_running() -> ApiError {
    invalid("no network session is running; start one with net.session.start")
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}

fn internal(e: NetEngineError) -> ApiError {
    ApiError::new(ApiErrorKind::Internal, e.to_string())
}

fn internal_msg(what: &str) -> ApiError {
    ApiError::new(ApiErrorKind::Internal, format!("unexpected {what} session"))
}

/// A session that failed to open is the caller's to fix (address in use, no pin file, …).
fn start_error(e: NetEngineError) -> ApiError {
    match e {
        NetEngineError::Config(_) => invalid(e.to_string()),
        other => internal(other),
    }
}
