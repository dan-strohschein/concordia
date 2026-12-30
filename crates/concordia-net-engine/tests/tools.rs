//! 22.2d: the `net.*` methods through an Engine with a `[net]` module. The server driver runs
//! over memory inside the engine's play world (installed in the module's handle, ticked by
//! `sim.step`); the client runs beside it with its own world.

#[path = "support/agent_d.rs"]
mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig, EngineModule, PlaySetup};
use concordia_core::id::{DeterministicIdGen, EntityId, SessionId};
use concordia_core::time::TickRate;
use concordia_net::memory::MemoryHub;
use concordia_net::session::ServerSecret;
use concordia_net_engine::driver::{NetClient, NetDriver, NetServer};
use concordia_net_engine::module::NetHandle;
use concordia_net_engine::{NetModule, NetOwner, NetSection};
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_terra::{NetRunRole, ReplicatedComponents, SystemCtx, World, system};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use support::{Client, Health, build, registry, section, transform};

const ACTOR: &str = "agent:gameplay-programmer";

/// A server RPC.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(rpc(server))]
struct Cheer {
    /// How loud.
    volume: u32,
}

/// How often each side's test system ran.
#[derive(Debug, Default)]
struct Runs {
    server: AtomicU32,
    client: AtomicU32,
    both: AtomicU32,
}

impl Runs {
    /// The (server-only, client-only, both) runs since the last call.
    fn take(&self) -> (u32, u32, u32) {
        let take = |n: &AtomicU32| n.swap(0, Ordering::SeqCst);
        (take(&self.server), take(&self.client), take(&self.both))
    }
}

/// Registers the test's types and adds one system per side.
#[derive(Debug, Default)]
struct TestTypes {
    runs: Arc<Runs>,
}

impl EngineModule for TestTypes {
    fn name(&self) -> &'static str {
        "test-types"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        concordia_terra::register_component::<Health>(registry)?;
        concordia_terra::register_component::<Cheer>(registry)
    }

    fn start_play(&self, _: &mut World) -> Result<PlaySetup, ApiError> {
        let counting = |name: &str, counter: fn(&Runs) -> &AtomicU32| {
            let runs = self.runs.clone();
            system(name, move |_: &mut World, _: &SystemCtx<'_>| {
                counter(&runs).fetch_add(1, Ordering::SeqCst);
            })
        };
        let mut setup = PlaySetup::default();
        setup
            .schedule
            .add(counting("test.server", |r| &r.server).server_only())
            .add(counting("test.client", |r| &r.client).client_only())
            .add(counting("test.both", |r| &r.both));
        Ok(setup)
    }
}

struct Rig {
    dir: tempfile::TempDir,
    runs: Arc<Runs>,
    engine: Engine,
    session: SessionId,
    ids: DeterministicIdGen,
}

impl Rig {
    /// An engine with `[net]` (standalone: no QUIC session opens by itself) and a play world.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let types = TestTypes::default();
        let runs = types.runs.clone();
        let mut config = EngineConfig::new(dir.path());
        config.modules = vec![
            Arc::new(NetModule::new(NetSection::default()).unwrap()),
            Arc::new(types),
        ];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            dir,
            runs,
            engine,
            session,
            ids: DeterministicIdGen::new(41),
        };
        rig.ok(
            "scene.new",
            json!({"path": "scenes/test.scene.ron", "name": "Test", "actor": ACTOR}),
        );
        rig.step(1);
        rig
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({"ticks": ticks, "actor": ACTOR}));
    }

    fn handle(&self) -> NetHandle {
        self.engine
            .state::<NetHandle>()
            .expect("the net handle")
            .clone()
    }

    fn play(&mut self) -> &mut World {
        self.engine.play_world_mut().unwrap()
    }

    /// Installs a memory server in the play world and joins one client.
    fn serve(&mut self, radius: f32) -> Client {
        let (mut hub, transport) =
            MemoryHub::new(concordia_net_engine::config::channels().unwrap());
        let server = NetServer::new(
            Box::new(transport),
            section(radius, 0),
            self.engine.registry(),
            ServerSecret::from_seed(3),
            build(),
            TickRate::HZ_60,
        )
        .unwrap();
        let table = server.property_table().clone();
        let world = self.play();
        world.insert_resource(ReplicatedComponents(
            table.component_names().map(str::to_owned).collect(),
        ));
        server.prepare(world);
        self.handle().set(NetDriver::Server(Box::new(server)));
        let driver =
            NetClient::new(Box::new(hub.connect().unwrap()), &registry(), build(), None).unwrap();
        let mut client = Client {
            driver,
            world: World::new(),
        };
        client.driver.prepare(&mut client.world);
        for _ in 0..20 {
            if client.driver.player().is_some() {
                break;
            }
            self.tick(&mut client);
        }
        assert!(client.driver.player().is_some(), "the client joined");
        client
    }

    /// One server tick (through `sim.step`), then the client's half.
    fn tick(&mut self, client: &mut Client) {
        self.step(1);
        client.driver.receive(&mut client.world).unwrap();
        client.driver.send(&mut client.world).unwrap();
    }

    fn ticks(&mut self, client: &mut Client, n: usize) {
        for _ in 0..n {
            self.tick(client);
        }
    }

    /// Spawns an entity in the play world at `at`, with `Health` unless `hp` is `None`.
    fn spawn(&mut self, at: [f32; 3], hp: Option<u32>) -> EntityId {
        let mut ids = std::mem::replace(&mut self.ids, DeterministicIdGen::new(0));
        let world = self.play();
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, transform(at)).unwrap();
        if let Some(hp) = hp {
            world.insert(id, Health { hp }).unwrap();
        }
        self.ids = ids;
        id
    }

    /// Starts a session as a client of a server that isn't there, pinning `server`'s certificate.
    fn start_client(&mut self, server: &Rig) {
        let pin = NetSection::default().pin_file;
        let to = self.dir.path().join(&pin);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(server.dir.path().join(&pin), to).unwrap();
        self.ok(
            "net.session.start",
            json!({"role": "client", "connect": "127.0.0.1:9", "actor": ACTOR}),
        );
    }

    /// Starts a session as a server on a free port.
    fn start_server(&mut self) {
        self.ok(
            "net.session.start",
            json!({"role": "server", "bind": "127.0.0.1:0", "actor": ACTOR}),
        );
    }

    /// The (server-only, client-only, both) system runs of two ticks.
    fn two_ticks(&mut self) -> (u32, u32, u32) {
        self.runs.take();
        self.step(2);
        self.runs.take()
    }

    fn inspect(&mut self, player: u16, entity: EntityId) -> Value {
        self.ok(
            "net.inspect",
            json!({"player": player, "entity": entity.to_string()}),
        )
    }
}

/// A rig serving one client whose character stands at the origin.
fn served(radius: f32) -> (Rig, Client, u16) {
    let mut rig = Rig::new();
    let mut client = rig.serve(radius);
    let player = client.player().0;
    let hero = rig.spawn([0.0; 3], Some(100));
    rig.play().insert(hero, NetOwner { player }).unwrap();
    rig.ticks(&mut client, 3);
    (rig, client, player)
}

fn invalid(e: &ApiError) -> bool {
    e.kind == ApiErrorKind::InvalidParams
}

#[test]
fn the_net_methods_are_served_and_only_session_changes_mutate() {
    let rig = Rig::new();
    let methods = rig.engine.methods();
    for (name, mutates) in [
        ("net.session.start", true),
        ("net.session.stop", true),
        ("net.inspect", false),
        ("net.stats", false),
    ] {
        let info = methods
            .get(name)
            .unwrap_or_else(|| panic!("{name} is served"));
        assert_eq!(info.mutates, mutates, "{name}");
    }
}

#[test]
fn net_inspect_explains_a_missing_entity() {
    let (mut rig, mut client, player) = served(30.0);
    let far = rig.spawn([80.0, 0.0, 0.0], Some(5));
    let scenery = rig.spawn([1.0, 0.0, 0.0], None);
    let near = rig.spawn([2.0, 0.0, 0.0], Some(6));
    rig.ticks(&mut client, 4);

    let missing = rig.inspect(player, far);
    assert_eq!(missing["seen"], "not_relevant", "{missing}");
    assert!((missing["distance"].as_f64().unwrap() - 80.0).abs() < 1e-3);
    assert_eq!(missing["radius"], 30.0);
    let reason = missing["reason"].as_str().unwrap();
    assert!(
        reason.contains("80.0 m") && reason.contains("relevance_radius"),
        "{reason}"
    );

    let unmarked = rig.inspect(player, scenery);
    assert_eq!(unmarked["seen"], "not_replicated", "{unmarked}");
    assert!(unmarked["net_id"].is_null());
    assert!(
        unmarked["reason"]
            .as_str()
            .unwrap()
            .contains("#[reflect(replicated)]")
    );

    let seen = rig.inspect(player, near);
    assert_eq!(seen["seen"], "sent", "{seen}");
    assert!(seen["net_id"].is_u64());
    assert!(seen["relevant_entities"].as_u64().unwrap() >= 2);
}

#[test]
fn net_inspect_names_the_owner_and_owners_always_see_their_entities() {
    let (mut rig, mut client, player) = served(10.0);
    let pet = rig.spawn([500.0, 0.0, 0.0], Some(1));
    rig.play().insert(pet, NetOwner { player }).unwrap();
    rig.ticks(&mut client, 4);
    let out = rig.inspect(player, pet);
    assert_eq!(out["seen"], "sent", "{out}");
    assert_eq!(out["owner"], player);
}

#[test]
fn net_inspect_refuses_an_unknown_player_or_entity() {
    let (mut rig, _client, player) = served(30.0);
    let goblin = rig.spawn([1.0, 0.0, 0.0], Some(1));
    let other = player + 7;
    let e = rig
        .call(
            "net.inspect",
            json!({"player": other, "entity": goblin.to_string()}),
        )
        .unwrap_err();
    assert!(invalid(&e), "{e:?}");
    assert!(e.message.contains("not connected"), "{}", e.message);
    assert!(e.message.contains(&player.to_string()), "names who is");

    let e = rig
        .call(
            "net.inspect",
            json!({"player": player, "entity": "0190a2b4-0000-7000-8000-0000000000ff"}),
        )
        .unwrap_err();
    assert_eq!(e.kind, ApiErrorKind::EntityNotFound, "{e:?}");
}

#[test]
fn the_tools_explain_when_no_session_runs_or_the_engine_is_a_client() {
    let mut rig = Rig::new();
    let goblin = rig.spawn([1.0, 0.0, 0.0], Some(1));
    for (method, params) in [
        (
            "net.inspect",
            json!({"player": 0, "entity": goblin.to_string()}),
        ),
        ("net.stats", json!({})),
    ] {
        let e = rig.call(method, params).unwrap_err();
        assert!(invalid(&e), "{method}: {e:?}");
        assert!(e.message.contains("net.session.start"), "{}", e.message);
    }

    let (mut hub, _server) = MemoryHub::new(concordia_net_engine::config::channels().unwrap());
    let client =
        NetClient::new(Box::new(hub.connect().unwrap()), &registry(), build(), None).unwrap();
    rig.handle().set(NetDriver::Client(Box::new(client)));
    let e = rig
        .call(
            "net.inspect",
            json!({"player": 0, "entity": goblin.to_string()}),
        )
        .unwrap_err();
    assert!(e.message.contains("runs on the server"), "{}", e.message);
    let stats = rig.ok("net.stats", json!({}));
    assert_eq!(stats["role"], "client");
    assert_eq!(stats["players"], json!([]));
    assert_eq!(stats["prediction"], Value::Null, "prediction is off");
    assert_eq!(
        stats["interpolation"],
        json!({"delay_ms": 0, "behind_newest_ms": null, "extrapolated_ticks": 0, "held_ticks": 0})
    );
    assert_eq!(stats["rewinds"], Value::Null, "a server's");

    let on = concordia_net_engine::config::PredictionSection {
        enabled: true,
        ..Default::default()
    };
    let client = NetClient::new(Box::new(hub.connect().unwrap()), &registry(), build(), None)
        .unwrap()
        .with_prediction(on)
        .unwrap();
    rig.handle().set(NetDriver::Client(Box::new(client)));
    let stats = rig.ok("net.stats", json!({}));
    let expected = json!({
        "entities": 0, "corrections": 0, "rerun_ticks": 0, "past_cap": 0,
        "rejected_actions": 0, "last_component": null
    });
    assert_eq!(stats["prediction"], expected);
}

#[test]
fn net_stats_reports_bandwidth_by_entity_and_property() {
    let (mut rig, mut client, player) = served(50.0);
    let goblin = rig.spawn([3.0, 0.0, 0.0], Some(1));
    rig.ticks(&mut client, 2);
    for hp in 2..8 {
        rig.play().insert(goblin, Health { hp }).unwrap();
        rig.tick(&mut client);
    }
    let out = rig.ok("net.stats", json!({"player": player, "top": 3}));
    assert_eq!(
        out["rewinds"],
        json!({"used": 0, "refused": 0, "clamped": 0})
    );
    assert_eq!(out["role"], "server");
    let players = out["players"].as_array().unwrap();
    assert_eq!(players.len(), 1);
    let me = &players[0];
    assert_eq!(me["player"], player);
    assert!(me["budget_bytes_per_tick"].as_u64().unwrap() >= 64);
    let total = &me["total"];
    assert!(total["bytes"].as_u64().unwrap() > 0);
    assert!(total["packets"].as_u64().unwrap() >= 8);
    let entities = total["entities"].as_array().unwrap();
    assert!(!entities.is_empty() && entities.len() <= 3, "top 3");
    let bytes: Vec<u64> = entities
        .iter()
        .map(|e| e["bytes"].as_u64().unwrap())
        .collect();
    assert!(bytes.windows(2).all(|w| w[0] >= w[1]), "largest first");
    let properties = total["properties"].as_array().unwrap();
    assert!(
        properties
            .iter()
            .any(|p| p["property"].as_str().unwrap().ends_with("Health.hp")),
        "{properties:?}"
    );

    let e = rig
        .call("net.stats", json!({"player": player + 9}))
        .unwrap_err();
    assert!(invalid(&e) && e.message.contains("not connected"));
}

#[test]
fn net_session_start_needs_a_role_and_refuses_a_second_session() {
    let mut rig = Rig::new();
    let e = rig
        .call("net.session.start", json!({"actor": ACTOR}))
        .unwrap_err();
    assert!(invalid(&e), "{e:?}");
    assert!(e.message.contains("role"), "{}", e.message);

    let e = rig
        .call(
            "net.session.start",
            json!({"role": "server", "bind": "not an address", "actor": ACTOR}),
        )
        .unwrap_err();
    assert!(invalid(&e), "{e:?}");

    let e = rig
        .call("net.session.start", json!({"role": "server"}))
        .unwrap_err();
    assert_eq!(e.kind, ApiErrorKind::ActorRequired, "mutating: {e:?}");

    let mut client = rig.serve(30.0);
    let e = rig
        .call(
            "net.session.start",
            json!({"role": "client", "actor": ACTOR}),
        )
        .unwrap_err();
    assert!(e.message.contains("already running"), "{}", e.message);
    client.driver.receive(&mut client.world).unwrap();
}

#[test]
fn net_session_stop_ends_the_session_and_is_harmless_twice() {
    let mut rig = Rig::new();
    let _client = rig.serve(30.0);
    let out = rig.ok("net.session.stop", json!({"actor": ACTOR}));
    assert_eq!(out["stopped"], "server");
    assert!(!rig.handle().is_running());
    let again = rig.ok("net.session.stop", json!({"actor": ACTOR}));
    assert!(again["stopped"].is_null());
    let e = rig.call("net.stats", json!({})).unwrap_err();
    assert!(invalid(&e));
}

#[test]
fn a_started_session_skips_server_only_systems_on_clients() {
    let (mut server, mut client) = (Rig::new(), Rig::new());
    assert_eq!(client.two_ticks(), (2, 2, 2), "standalone runs everything");
    assert!(client.play().resource::<NetRunRole>().is_none());
    server.start_server();
    client.start_client(&server);
    assert_eq!(server.two_ticks(), (2, 0, 2));
    assert_eq!(client.two_ticks(), (0, 2, 2));
}

#[test]
fn a_session_started_before_play_gives_play_its_role() {
    let (mut server, mut client) = (Rig::new(), Rig::new());
    client.ok("sim.stop", json!({"actor": ACTOR}));
    server.start_server();
    client.start_client(&server);
    let hero = client.spawn([0.0; 3], None);
    client.play().signal(hero, Cheer { volume: 1 });
    assert_eq!(client.two_ticks(), (0, 2, 2));
    assert!(client.play().signals::<Cheer>().is_empty(), "withheld");
}

#[test]
fn stopping_a_session_returns_to_standalone() {
    let (mut server, mut client) = (Rig::new(), Rig::new());
    server.start_server();
    client.start_client(&server);
    let hero = client.spawn([0.0; 3], None);
    client.play().signal(hero, Cheer { volume: 1 });
    client.step(1);
    assert!(client.play().signals::<Cheer>().is_empty(), "withheld");
    for rig in [&mut client, &mut server] {
        rig.ok("net.session.stop", json!({"actor": ACTOR}));
        assert_eq!(rig.two_ticks(), (2, 2, 2));
        let role = rig.play().resource::<NetRunRole>().copied();
        assert_eq!(role, Some(NetRunRole::Standalone));
    }
    client.play().signal(hero, Cheer { volume: 2 });
    client.step(1);
    assert_eq!(
        client.play().signals::<Cheer>(),
        [(hero, Cheer { volume: 2 })],
        "a server RPC plays locally again"
    );
}
