//! The M22 co-op sample (22.3e, `examples/m22-coop`): real engines on its real project, a server and
//! its clients over simulated links. Players act through the keyboard and pointer, as people do.

use std::num::NonZeroUsize;

use concordia_api::{Engine, EngineConfig};
use concordia_app::Project;
use concordia_core::id::SessionId;
use concordia_core::math::Vec3;
use concordia_core::time::TickRate;
use concordia_input::ScreenView;
use concordia_net::memory::MemoryHub;
use concordia_net::session::{ServerSecret, SessionToken};
use concordia_net_engine::checks::NetMismatches;
use concordia_net_engine::config::channels;
use concordia_net_engine::driver::{NetClient, NetDriver, NetServer};
use concordia_net_engine::module::{NetHandle, build_identity};
use concordia_net_engine::{NetRole, NetSection, PredictionSection, SimulateSection};
use concordia_reflect::DynamicValue;
use concordia_terra::{Resource, RewindStats};
use serde_json::{Value, json};

use crate::test_room::{at, flat};

const ACTOR: &str = "agent:test";
/// The author's round trip: 150 ms, uneven, losing some.
const FAR: SimulateSection = SimulateSection {
    latency_ms: 75,
    jitter_ms: 10,
    loss: 0.02,
};

/// One engine playing the sample.
pub(crate) struct Side {
    engine: Engine,
    session: SessionId,
    tick: u64,
    held: Vec<&'static str>,
}

impl Side {
    /// The sample's project in `root`, with the scene open and not playing yet.
    fn new(root: &std::path::Path, ids: u64) -> Self {
        let project = Project::load(root).unwrap();
        let mut config = EngineConfig::new(root);
        config.modules = project.modules().unwrap();
        Self::of(config, ids)
    }

    /// The sample as `config` runs it.
    pub(crate) fn of(mut config: EngineConfig, ids: u64) -> Self {
        config.deterministic_ids = Some(ids);
        config.threads = NonZeroUsize::new(2).unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut side = Self {
            engine,
            session,
            tick: 0,
            held: Vec::new(),
        };
        side.ok("scene.open", json!({"path": "scenes/arena.scene.ron"}));
        side
    }

    pub(crate) fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn handle(&self) -> NetHandle {
        self.engine.state::<NetHandle>().unwrap().clone()
    }

    pub(crate) fn step(&mut self) {
        self.tick += 1;
        self.ok("sim.step", json!({"ticks": 1}));
    }

    fn inject(&mut self, event: Value) {
        let event = json!({"tick": self.tick, "event": event});
        self.ok("input.inject", json!({"events": [event], "actor": ACTOR}));
    }

    /// Holds exactly `keys` from the next tick.
    pub(crate) fn hold(&mut self, keys: &[&'static str]) {
        for (key, pressed) in changes(&self.held, keys) {
            self.inject(json!({"Key": {"key": key, "pressed": pressed}}));
        }
        self.held = keys.to_vec();
    }

    /// Puts the pointer over `spot` as `character` sees the screen, at the height bolts fly.
    fn point(&mut self, character: &str, spot: [f64; 3]) {
        let view: Value = self.ok(
            "entity.get",
            json!({"id": character, "world": "play"}),
        )["components"]["ScreenView"]
            .clone();
        let view: ScreenView = serde_json::from_value(view).unwrap();
        let at = Vec3::new(spot[0] as f32, 0.8, spot[2] as f32);
        if let Some(on) = view.project(at) {
            self.inject(json!({"PointerMove": {"x": on.x, "y": on.y}}));
        }
    }

    fn all(&mut self, component: &str) -> Vec<(String, Value)> {
        let page = self.ok(
            "query.run",
            json!({"with": [component], "world": "play", "limit": 1000}),
        );
        let rows = page["rows"].as_array().unwrap().iter();
        rows.map(|r| (r["id"].as_str().unwrap().into(), r["components"].clone()))
            .collect()
    }

    /// The character of `player`: its id and its components.
    pub(crate) fn character(&mut self, player: u16) -> Option<(String, Value)> {
        let mut all = self.all("coop.Fighter").into_iter();
        all.find(|(_, c)| c["NetOwner"]["player"] == player)
    }

    pub(crate) fn fighter(&mut self, player: u16) -> Value {
        self.character(player).unwrap().1["coop.Fighter"].clone()
    }

    fn spots(&mut self, component: &str) -> Vec<[f64; 3]> {
        self.all(component).iter().map(|(_, c)| at(c)).collect()
    }

    /// Raises a signal the way a changed game would, on the entity `on`.
    pub(crate) fn forge(&mut self, on: &str, name: &str, value: &Value) {
        let info = self.engine.registry().get_by_name(name).unwrap().info();
        let value = DynamicValue::from_json(info, value.clone()).unwrap();
        let world = self.engine.state_and_play_mut::<NetHandle>().1.unwrap();
        world.signal_dynamic(on.parse().unwrap(), value);
    }

    /// Overwrites a component the way a changed game would.
    fn set(&mut self, on: &str, name: &str, value: &Value) {
        let info = self.engine.registry().get_by_name(name).unwrap().info();
        let value = DynamicValue::from_json(info, value.clone()).unwrap();
        let world = self.engine.state_and_play_mut::<NetHandle>().1.unwrap();
        world.insert_dynamic(on.parse().unwrap(), value).unwrap();
    }

    pub(crate) fn mismatches(&mut self) -> u64 {
        self.resource(NetMismatches::total).unwrap_or(0)
    }

    /// What `f` reads from the play world's `T` (`None` without one).
    pub(crate) fn resource<T: Resource, R>(&mut self, f: impl FnOnce(&T) -> R) -> Option<R> {
        let world = self.engine.state_and_play_mut::<NetHandle>().1.unwrap();
        world.resource::<T>().map(f)
    }

    fn client<R>(&self, f: impl FnOnce(&mut NetClient) -> R) -> Option<R> {
        match self.handle().lock().as_mut() {
            Some(NetDriver::Client(client)) => Some(f(client)),
            _ => None,
        }
    }

    /// This client's player, once it joined.
    pub(crate) fn player(&self) -> Option<u16> {
        self.client(|c| c.player().map(|p| p.0)).flatten()
    }

    /// The token this client would reconnect with.
    pub(crate) fn token(&self) -> Option<SessionToken> {
        self.client(|c| c.token().cloned()).flatten()
    }

    /// Why the server refused this client, if it did.
    pub(crate) fn refused(&self) -> Option<String> {
        self.client(|c| c.refused().map(str::to_owned)).flatten()
    }

    /// Tells the server this client leaves.
    pub(crate) fn leave(&self) {
        let left = self.client(|c| c.leave_now(std::time::Duration::ZERO));
        left.expect("a client").unwrap();
    }

    pub(crate) fn errors(&mut self) -> Value {
        self.ok("log.tail", json!({"level": "error"}))["records"].clone()
    }
}

/// What to press and let go of to hold `new` after `old`.
fn changes(old: &[&'static str], new: &[&'static str]) -> Vec<(&'static str, bool)> {
    let up = old.iter().filter(|k| !new.contains(k)).map(|k| (*k, false));
    let down = new.iter().filter(|k| !old.contains(k)).map(|k| (*k, true));
    up.chain(down).collect()
}

/// The sample's project, with its rules built, copied to `root`.
pub(crate) fn copy_sample(root: &std::path::Path) {
    concordia_tests::copy_example("m22-coop", root).unwrap();
    let rules = concordia_tests::wasm_fixture_path("coop_rules").unwrap_or_else(|e| panic!("{e}"));
    std::fs::create_dir_all(root.join("build")).unwrap();
    std::fs::copy(rules, root.join("build/coop_rules.wasm")).unwrap();
}

/// How a client joins a [`Yard`].
pub(crate) struct Join {
    pub(crate) simulate: SimulateSection,
    /// Reconnects as the player it was issued to.
    pub(crate) token: Option<SessionToken>,
    /// Predicts as the sample says, or not at all.
    pub(crate) prediction: bool,
}

impl Default for Join {
    fn default() -> Self {
        Self {
            simulate: SimulateSection::default(),
            token: None,
            prediction: true,
        }
    }
}

/// A server and its clients.
pub(crate) struct Yard {
    dir: tempfile::TempDir,
    hub: MemoryHub,
    pub(crate) server: Side,
    pub(crate) clients: Vec<Side>,
}

/// The sample's server in `root`, set up as `tweak` says, and the hub its clients connect to.
fn serve(root: &std::path::Path, tweak: impl FnOnce(&mut NetSection)) -> (Side, MemoryHub) {
    let server = Side::new(root, 5);
    let (hub, transport) = MemoryHub::new(channels().unwrap());
    let handle = server.handle();
    let mut section = NetSection {
        role: NetRole::Server,
        checkpoint_every: 10,
        ..handle.section().clone()
    };
    tweak(&mut section);
    let driver = NetServer::new(
        Box::new(transport),
        section,
        server.engine.registry(),
        ServerSecret::from_seed(7),
        build_identity(&server.engine).unwrap(),
        TickRate::HZ_60,
    );
    handle.set(NetDriver::Server(Box::new(driver.unwrap())));
    (server, hub)
}

impl Yard {
    fn new() -> Self {
        Self::serving(|_| {})
    }

    /// A server whose `[net]` settings `tweak` changes.
    pub(crate) fn serving(tweak: impl FnOnce(&mut NetSection)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        copy_sample(dir.path());
        let (server, hub) = serve(dir.path(), tweak);
        Self {
            dir,
            hub,
            server,
            clients: Vec::new(),
        }
    }

    /// Another server of the same project, which nobody joins: for replays.
    pub(crate) fn replayer(&self) -> Side {
        serve(self.dir.path(), |_| {}).0
    }

    /// A new client on a connection as `simulate` says; returns its place in `clients`.
    pub(crate) fn join(&mut self, simulate: SimulateSection) -> usize {
        self.join_as(Join {
            simulate,
            ..Join::default()
        })
    }

    /// A client joining as `how` says; returns its place in `clients`.
    pub(crate) fn join_as(&mut self, how: Join) -> usize {
        let mut client = Side::new(self.dir.path(), 100 + self.clients.len() as u64);
        let handle = client.handle();
        let transport = Box::new(self.hub.connect().unwrap());
        let build = build_identity(&client.engine).unwrap();
        let section = handle.section().clone();
        let prediction = PredictionSection {
            enabled: how.prediction,
            ..section.prediction
        };
        let driver = NetClient::new(transport, client.engine.registry(), build, how.token)
            .and_then(|c| c.with_prediction(prediction))
            .map(|c| c.with_interpolation(section.interpolation_ms, TickRate::HZ_60))
            .and_then(|c| c.with_simulation(how.simulate, TickRate::HZ_60));
        handle.set(NetDriver::Client(Box::new(driver.unwrap())));
        client.inject(json!({"Viewport": {"width": 960.0, "height": 540.0}}));
        self.clients.push(client);
        self.clients.len() - 1
    }

    pub(crate) fn step(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.server.step();
            self.assert_within_budget();
            self.clients.iter_mut().for_each(Side::step);
        }
    }

    /// No player was sent more on the last tick than `[net]` allows.
    fn assert_within_budget(&self) {
        let handle = self.server.handle();
        let driver = handle.lock();
        let Some(NetDriver::Server(server)) = driver.as_ref() else {
            panic!("not a server");
        };
        let budget = u64::from(server.section().budget_bytes_per_tick);
        for (connection, sent) in server.stats().connections() {
            let bytes = sent.last_tick.bytes;
            assert!(bytes <= budget, "{connection:?} was sent {bytes} bytes");
        }
    }

    /// Every client goes for an ember or a husk it sees, shooting husks and picking embers up.
    pub(crate) fn fight(&mut self, ticks: u32) {
        for tick in 0..ticks {
            if tick.is_multiple_of(6) {
                for client in &mut self.clients {
                    if let Some(player) = client.player() {
                        play(client, player, tick);
                    }
                }
            }
            self.step(1);
        }
    }

    fn rewinds(&self) -> RewindStats {
        match self.server.handle().lock().as_ref() {
            Some(NetDriver::Server(server)) => server.views().unwrap().stats(),
            _ => panic!("not a server"),
        }
    }
}

/// One decision of a scripted player: walk to the nearest ember, or keep off husks; fire at the
/// nearest husk; grab every other time.
pub(crate) fn play(side: &mut Side, player: u16, tick: u32) {
    let Some((id, me)) = side.character(player) else {
        return;
    };
    let me = at(&me);
    let nearest = |spots: Vec<[f64; 3]>| {
        spots
            .into_iter()
            .min_by(|a, b| flat(*a, me).total_cmp(&flat(*b, me)))
    };
    let ember = nearest(side.spots("coop.Ember"));
    let husk = nearest(side.spots("coop.Husk"));
    let mut keys = Vec::new();
    if let Some(husk) = husk {
        side.point(&id, husk);
        keys.push("Space");
    }
    if let Some(to) = ember.or(husk) {
        keys.extend(way(me, to));
    }
    if tick.is_multiple_of(12) && ember.is_some_and(|e| flat(e, me) < 1.8) {
        keys.push("E");
    }
    side.hold(&keys);
}

/// The keys that walk from `me` to `to`.
fn way(me: [f64; 3], to: [f64; 3]) -> Vec<&'static str> {
    let axis = |by: f64, less, more| match by {
        by if by < -0.5 => Some(less),
        by if by > 0.5 => Some(more),
        _ => None,
    };
    let (x, z) = (to[0] - me[0], to[2] - me[2]);
    axis(x, "A", "D")
        .into_iter()
        .chain(axis(z, "W", "S"))
        .collect()
}

#[test]
fn four_clients_play_the_sample_under_simulated_lag() {
    let mut yard = Yard::new();
    for _ in 0..3 {
        yard.join(FAR);
    }
    yard.step(60);
    let starts: Vec<_> = (0..3)
        .map(|p| at(&yard.server.character(p).unwrap().1))
        .collect();
    yard.fight(300);
    // The fourth comes late, and sees everyone.
    yard.join(FAR);
    yard.fight(900);
    for player in 0..4 {
        let fighter = yard.server.fighter(player);
        assert!(
            fighter["hits"].as_u64().unwrap() > 0,
            "player {player}: {fighter}"
        );
        if let Some(start) = starts.get(usize::from(player)) {
            let now = at(&yard.server.character(player).unwrap().1);
            assert!(flat(*start, now) > 0.5, "player {player} walked");
        }
    }
    let rewinds = yard.rewinds();
    assert!(rewinds.used > 100, "{rewinds:?}");
    assert_eq!(rewinds.refused, 0);

    // Hands off: everyone comes to rest, and every screen shows what the server has.
    yard.clients.iter_mut().for_each(|c| c.hold(&[]));
    let mut husks = Vec::new();
    for _ in 0..90 {
        yard.step(1);
        husks.extend(yard.server.spots("coop.Husk"));
    }
    assert_eq!(yard.server.mismatches(), 0);
    for player in 0..4 {
        let (_, there) = yard.server.character(player).unwrap();
        for (i, client) in yard.clients.iter_mut().enumerate() {
            let (_, here) = client.character(player).unwrap();
            assert!(
                flat(at(&here), at(&there)) < 0.05,
                "client {i}, player {player}"
            );
            let score = |c: &Value| c["coop.Fighter"]["score"].clone();
            assert_eq!(score(&here), score(&there), "client {i}, player {player}");
        }
    }
    for (i, client) in yard.clients.iter_mut().enumerate() {
        for spot in client.spots("coop.Husk") {
            let off = husks
                .iter()
                .map(|h| flat(*h, spot))
                .fold(f64::MAX, f64::min);
            assert!(
                off < 0.1,
                "client {i} shows a husk {off} m from where it ever was"
            );
        }
        assert_eq!(client.errors(), json!([]), "client {i}");
    }
    assert_eq!(yard.server.errors(), json!([]));
}

#[test]
fn a_leaving_player_is_gone_from_every_screen() {
    let mut yard = Yard::new();
    let (leaving, staying) = (yard.join(FAR), yard.join(FAR));
    yard.step(90);
    let bodies = |yard: &mut Yard| {
        let side = &mut yard.clients[staying];
        let all = side.all("MeshRenderer");
        let names = ["01a30f10-9a63-770b", "01a30f10-cac2-7195"];
        names.map(|n| {
            all.iter()
                .filter(|(_, c)| c["MeshRenderer"].to_string().contains(n))
                .count()
        })
    };
    assert_eq!(bodies(&mut yard), [1, 1], "both players show");
    let handle = yard.clients[leaving].handle();
    if let Some(NetDriver::Client(client)) = handle.lock().as_mut() {
        client.leave_now(std::time::Duration::ZERO).unwrap();
    }
    yard.step(60);
    assert!(yard.server.character(0).is_none());
    assert!(yard.clients[staying].character(0).is_none());
    assert_eq!(bodies(&mut yard), [0, 1]);
}

#[test]
fn loot_and_damage_are_server_decided() {
    let mut yard = Yard::new();
    let cheat = yard.join(SimulateSection::default());
    yard.step(30);
    let honest = yard.server.fighter(0);
    assert_eq!(honest["score"], 0);
    let client = &mut yard.clients[cheat];
    let (me, _) = client.character(0).unwrap();
    // No ember is in reach, so asking gets nothing.
    client.forge(&me, "coop.Grab", &Value::Null);
    // The game's own rewards and wounds are not the client's to hand out.
    client.forge(&me, "coop.Reward", &json!({"score": 1000, "health": 50}));
    let husk = client.all("coop.Husk").first().map(|(id, _)| id.clone());
    if let Some(husk) = &husk {
        client.forge(husk, "coop.Hurt", &json!({"amount": 99, "by": me}));
    }
    // Nor is its own score.
    let mut rich = client.fighter(0);
    rich["score"] = json!(1000);
    client.set(&me, "coop.Fighter", &rich);
    yard.step(30);
    let after = yard.server.fighter(0);
    assert_eq!((&after["score"], &after["hits"]), (&json!(0), &json!(0)));
    let husks = yard.server.all("coop.Husk");
    assert!(husk.is_some() && !husks.is_empty(), "a husk to hurt");
    for (_, husk) in husks {
        assert_eq!(husk["coop.Husk"]["health"], 3);
    }
    assert_eq!(yard.clients[cheat].fighter(0)["health"], after["health"]);

    // The same player earns both by playing.
    yard.fight(900);
    let score = yard.server.fighter(0)["score"].as_u64().unwrap();
    assert!((5..200).contains(&score), "husks and an ember: {score}");
}
