//! 22.2d: the `net.*` methods through an Engine with a `[net]` module. The server driver runs
//! over memory inside the engine's play world (installed in the module's handle, ticked by
//! `sim.step`); the client runs beside it with its own world.

#[path = "support/agent_d.rs"]
mod support;

use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig, EngineModule};
use concordia_core::id::{DeterministicIdGen, EntityId, SessionId};
use concordia_core::time::TickRate;
use concordia_net::memory::MemoryHub;
use concordia_net::session::ServerSecret;
use concordia_net_engine::driver::{NetClient, NetDriver, NetServer};
use concordia_net_engine::module::NetHandle;
use concordia_net_engine::{NetModule, NetOwner, NetSection};
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::{ReplicatedComponents, World};
use serde_json::{Value, json};
use support::{Client, Health, build, registry, section, transform};

const ACTOR: &str = "agent:gameplay-programmer";

/// Registers the test's replicated component in the engine.
#[derive(Debug)]
struct TestTypes;

impl EngineModule for TestTypes {
    fn name(&self) -> &'static str {
        "test-types"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        concordia_terra::register_component::<Health>(registry)
    }
}

struct Rig {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    ids: DeterministicIdGen,
}

impl Rig {
    /// An engine with `[net]` (standalone: no QUIC session opens by itself) and a play world.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = vec![
            Arc::new(NetModule::new(NetSection::default()).unwrap()),
            Arc::new(TestTypes),
        ];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            _dir: dir,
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
