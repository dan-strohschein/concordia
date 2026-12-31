//! `net.playtest.start`, `.status`, `.link`, `.call` and `.stop`.

use std::net::{Ipv4Addr, UdpSocket};
use std::path::Path;
use std::time::Duration;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, MethodInfo};
use concordia_command::Actor;
use concordia_net_engine::methods::{
    ClientInterpolation, ClientPrediction, SimulatedLink, open_session,
};
use concordia_net_engine::module::NetHandle;
use concordia_net_engine::{NetRole, NetSection, SimulateSection};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::ClientSpec;
use crate::module::{PlaytestState, Running};
use crate::pipe::CallError;
use crate::{MAX_CLIENTS, PlaytestError};

/// Where a play-test keeps its certificate, logs and unsaved scene, in the project.
const FOLDER: &str = ".concordia/net/playtest";
/// What a client may be asked besides pure queries: playing it, and looking at its play world.
const PLAYING: [&str; 11] = [
    "ai.inspect",
    "anim.inspect",
    "audio.inspect",
    "capture.screenshot",
    "input.inject",
    "nav.path",
    "net.inspect",
    "net.stats",
    "physics.raycast",
    "ui.hit_test",
    "ui.inspect",
];
/// The longest a client's engine may take to answer a forwarded call.
const CALL_WAIT: Duration = Duration::from_secs(5);

/// Play the open scene with several players on this machine: this engine becomes the server and starts playing, and 1 to 4 client windows join it (the project needs [net] in concordia.toml). Give the clients a bad connection with latency_ms, jitter_ms and loss, each one way. The scene plays as it is now, saved or not. Returns at once: clients take seconds to start, so ask net.playtest.status until each is joined. It ends with net.playtest.stop, or when play stops.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetPlaytestStart;

/// `net.playtest.start` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetPlaytestStartParams {
    /// How many clients to start, 1 to 4.
    pub clients: u16,
    /// Simulated lag for every client: milliseconds added one way, so twice this on the round trip (default: [net.simulate]).
    pub latency_ms: Option<u32>,
    /// How much each message's latency varies, in milliseconds more or less (default: [net.simulate]).
    pub jitter_ms: Option<u32>,
    /// The share of unreliable messages lost each way, 0 to 1 (default: [net.simulate]).
    pub loss: Option<f64>,
    /// Open a window per client (default true). Without windows, play them with net.playtest.call.
    pub windows: Option<bool>,
    /// Who is starting it (required; logged).
    pub actor: Option<Actor>,
}

/// See how a play-test goes: whether each client has joined, its simulated connection, its prediction (corrections) and how late what it shows is. Ask net.stats here for the server's side: bytes per player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetPlaytestStatus;

/// `net.playtest.status` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetPlaytestStatusParams {}

/// How a play-test stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PlaytestStatus {
    /// The server's address; none when no play-test runs.
    pub address: Option<String>,
    /// The clients, from 1.
    pub clients: Vec<PlaytestClient>,
}

/// What a client is doing.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ClientState {
    /// Its process is loading the project.
    starting,
    /// It plays and waits for the server to let it in.
    connecting,
    /// It is in the game.
    joined,
    /// The server refused it; see error.
    refused,
    /// Its connection ended.
    lost,
    /// Its window was closed.
    closed,
    /// Its process ended with an error; see error.
    failed,
}

/// One client of a play-test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PlaytestClient {
    /// Its number, from 1.
    pub client: u16,
    /// What it is doing.
    pub state: ClientState,
    /// Its player number, once it joined.
    pub player: Option<u16>,
    /// The bad connection it simulates.
    pub link: SimulatedLink,
    /// Its prediction, when [net.prediction] is on.
    pub prediction: Option<ClientPrediction>,
    /// How far behind it shows what it doesn't predict.
    pub interpolation: Option<ClientInterpolation>,
    /// What went wrong, if it did.
    pub error: Option<String>,
}

/// Make a play-test client's connection worse, or normal again, while it plays: latency, jitter and loss, each one way. What you leave out stays as it is; all zero is off. It takes effect within a second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetPlaytestLink;

/// `net.playtest.link` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct LinkParams {
    /// The client, from 1 (default: every one).
    pub client: Option<u16>,
    /// Milliseconds added to every message (0 to 2000).
    pub latency_ms: Option<u32>,
    /// How much each message's latency varies, in milliseconds more or less (0 to 2000).
    pub jitter_ms: Option<u32>,
    /// The share of unreliable messages lost, 0 to 1.
    pub loss: Option<f64>,
    /// Who is changing it (required; logged).
    pub actor: Option<Actor>,
}

/// Call an Engine API method in one play-test client, to play it or to see what its player sees: input.inject presses its keys, and query.run or entity.get with world "play" read its world. net.stats, net.inspect and capture.screenshot work there too. Edit the project here instead. It acts as you.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetPlaytestCall;

/// `net.playtest.call` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetPlaytestCallParams {
    /// The client, from 1.
    pub client: u16,
    /// The method, e.g. "input.inject" or "query.run".
    pub method: String,
    /// Its params (default: none).
    pub params: Option<Value>,
    /// Who is calling (required; logged).
    pub actor: Option<Actor>,
}

/// `net.playtest.call` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetPlaytestCallResult {
    /// What the client's engine answered.
    pub result: Value,
}

/// End a play-test: closes its client windows and stops play here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct NetPlaytestStop;

/// `net.playtest.stop` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct NetPlaytestStopParams {
    /// Who is stopping it (required; logged).
    pub actor: Option<Actor>,
}

impl Method for NetPlaytestStart {
    const NAME: &'static str = "net.playtest.start";
    const MUTATES: bool = true;
    type Params = NetPlaytestStartParams;
    type Result = PlaytestStatus;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: NetPlaytestStartParams,
    ) -> Result<PlaytestStatus, ApiError> {
        let state = state(engine)?;
        if !(1..=MAX_CLIENTS).contains(&p.clients) {
            return Err(invalid(format!(
                "clients must be 1 to {MAX_CLIENTS}, got {}",
                p.clients
            ))
            .at("/clients"));
        }
        let net = net(engine)?;
        let link = checked(SimulatedLink::from(net.section().simulate).with(
            p.latency_ms,
            p.jitter_ms,
            p.loss,
        ))?;
        let program = state.program.find()?;
        let folder = engine.project().join(FOLDER);
        std::fs::create_dir_all(&folder).map_err(|e| io("creating", &folder, e))?;
        let scene = played_scene(engine, ctx)?;
        engine.call(ctx.session, "sim.stop", json!({}))?;
        let section = server_section(net.section(), p.clients)?;
        open_session(engine, &section)?;
        if let Err(e) = engine.call(ctx.session, "sim.play", json!({})) {
            net.take();
            return Err(e);
        }
        let spec = ClientSpec {
            program,
            project: std::path::absolute(engine.project())
                .map_err(|e| io("finding", engine.project(), e))?,
            address: section.bind,
            pin_file: section.pin_file,
            scene,
            window: p.windows.unwrap_or(true),
            link,
        };
        match Running::start(&spec, p.clients, &folder) {
            Ok(running) => *state.lock() = Some(running),
            Err(e) => {
                engine.call(ctx.session, "sim.stop", json!({}))?;
                return Err(e.into());
            }
        }
        tracing::info!(target: "concordia::playtest", clients = p.clients, address = %spec.address, actor = %ctx.actor()?, "play-test started");
        Ok(state.status())
    }
}

impl Method for NetPlaytestStatus {
    const NAME: &'static str = "net.playtest.status";
    const MUTATES: bool = false;
    type Params = NetPlaytestStatusParams;
    type Result = PlaytestStatus;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: NetPlaytestStatusParams,
    ) -> Result<PlaytestStatus, ApiError> {
        status(engine)
    }
}

impl Method for NetPlaytestLink {
    const NAME: &'static str = "net.playtest.link";
    const MUTATES: bool = true;
    type Params = LinkParams;
    type Result = PlaytestStatus;

    fn call(engine: &mut Engine, _: &CallCtx, p: LinkParams) -> Result<PlaytestStatus, ApiError> {
        let state = state(engine)?;
        {
            let guard = state.lock();
            let clients = &guard.as_ref().ok_or_else(not_running)?.clients;
            if let Some(client) = p.client {
                known(client, clients.len())?;
            }
            let chosen = clients
                .iter()
                .filter(|c| p.client.is_none_or(|n| n == c.number()));
            let links: Result<Vec<_>, ApiError> = chosen
                .map(|c| {
                    Ok((
                        c,
                        checked(c.link().with(p.latency_ms, p.jitter_ms, p.loss))?,
                    ))
                })
                .collect();
            links?.into_iter().for_each(|(c, link)| c.set_link(link));
        }
        status(engine)
    }
}

impl Method for NetPlaytestCall {
    const NAME: &'static str = "net.playtest.call";
    const MUTATES: bool = true;
    type Params = NetPlaytestCallParams;
    type Result = NetPlaytestCallResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: NetPlaytestCallParams,
    ) -> Result<NetPlaytestCallResult, ApiError> {
        let actor = ctx.actor()?.to_string();
        let params = p.params.unwrap_or_else(|| json!({}));
        allowed(engine, &p.method, &params, &actor)?;
        let state = state(engine)?;
        let pipe = {
            let guard = state.lock();
            let clients = &guard.as_ref().ok_or_else(not_running)?.clients;
            clients[known(p.client, clients.len())?].pipe()
        };
        match pipe.call(&actor, &p.method, &params, CALL_WAIT) {
            Ok(result) => Ok(NetPlaytestCallResult { result }),
            Err(CallError::Closed) => Err(PlaytestError::Closed(p.client).into()),
            Err(CallError::Silent) => Err(PlaytestError::Silent(p.client).into()),
            Err(CallError::Refused(e)) => {
                let why = e["message"].as_str().unwrap_or("the call failed");
                Err(invalid(format!("client {}: {why}", p.client)))
            }
        }
    }
}

impl Method for NetPlaytestStop {
    const NAME: &'static str = "net.playtest.stop";
    const MUTATES: bool = true;
    type Params = NetPlaytestStopParams;
    type Result = PlaytestStatus;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        _: NetPlaytestStopParams,
    ) -> Result<PlaytestStatus, ApiError> {
        if state(engine)?.lock().is_none() {
            return Err(not_running());
        }
        engine.call(ctx.session, "sim.stop", json!({}))?;
        status(engine)
    }
}

/// The `net.playtest.*` methods.
pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<NetPlaytestStart>(),
        MethodInfo::of::<NetPlaytestStatus>(),
        MethodInfo::of::<NetPlaytestLink>(),
        MethodInfo::of::<NetPlaytestCall>(),
        MethodInfo::of::<NetPlaytestStop>(),
    ]
}

fn status(engine: &Engine) -> Result<PlaytestStatus, ApiError> {
    Ok(state(engine)?.status())
}

/// The scene file clients play: the open one, or a copy with its unsaved edits.
fn played_scene(engine: &mut Engine, ctx: &CallCtx) -> Result<String, ApiError> {
    let info = engine.call(ctx.session, "scene.info", json!({}))?;
    if info["dirty"] != true {
        return Ok(info["path"].as_str().unwrap_or_default().to_owned());
    }
    let path = format!("{FOLDER}/unsaved.scene.ron");
    let file = engine.project().join(&path);
    std::fs::write(&file, engine.scene_text()?).map_err(|e| io("writing", &file, e))?;
    Ok(path)
}

/// `[net]` for this engine as the play-test's server: on this machine only, on a free port, with
/// its own certificate so it never replaces another server's.
fn server_section(section: &NetSection, clients: u16) -> Result<NetSection, ApiError> {
    let port = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|socket| socket.local_addr())
        .map_err(|e| ApiError::new(ApiErrorKind::Internal, format!("finding a free port: {e}")))?;
    Ok(NetSection {
        role: NetRole::Server,
        bind: port.to_string(),
        pin_file: format!("{FOLDER}/server.cert.der"),
        max_players: section.max_players.max(clients),
        simulate: SimulateSection::default(),
        ..section.clone()
    })
}

/// Refuses what a client must not be asked: all but [`PLAYING`] and pure queries (the engine and
/// its clients share the project's files), and acting as someone else.
fn allowed(engine: &Engine, method: &str, params: &Value, actor: &str) -> Result<(), ApiError> {
    let known = engine.methods().lookup(method);
    if !PLAYING.contains(&method) && !known.is_some_and(|m| m.pure()) {
        return Err(invalid(format!(
            "{method} doesn't work in a play-test client: only pure queries and {} do. Change the project here instead",
            PLAYING.join(", ")
        ))
        .at("/method"));
    }
    match params.get("actor") {
        Some(other) if other != actor => Err(invalid(format!(
            "the call acts as you ({actor}); leave \"actor\" out of its params"
        ))
        .at("/params/actor")),
        _ => Ok(()),
    }
}

/// The place of client `number` among `count`.
fn known(number: u16, count: usize) -> Result<usize, ApiError> {
    let index = usize::from(number).checked_sub(1).filter(|i| *i < count);
    index.ok_or_else(|| invalid(format!("no client {number}: they are 1 to {count}")).at("/client"))
}

fn checked(link: SimulatedLink) -> Result<SimulatedLink, ApiError> {
    let section = SimulateSection::from(link);
    section.check().map_err(|e| invalid(e.to_string()))?;
    Ok(link)
}

fn state(engine: &Engine) -> Result<PlaytestState, ApiError> {
    let state = engine.state::<PlaytestState>().cloned();
    state.ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the play-test module is missing"))
}

fn net(engine: &Engine) -> Result<NetHandle, ApiError> {
    engine.state::<NetHandle>().cloned().ok_or_else(|| {
        invalid("networking is off: add a [net] section to concordia.toml and restart the engine")
    })
}

fn io(what: &'static str, path: &Path, source: std::io::Error) -> ApiError {
    let path = path.to_path_buf();
    PlaytestError::Io { what, path, source }.into()
}

fn not_running() -> ApiError {
    invalid("no play-test is running; start one with net.playtest.start")
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}
