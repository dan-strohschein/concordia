//! 22.3c: the server answers a player's shot as that player saw the world, within a cap (ADR-0462).

#[path = "support/predict.rs"]
mod support;

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use concordia_core::external::{ExternalInputs, ExternalRecord};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::time::TickRate;
use concordia_net::link::{LinkSimulator, PeerLink};
use concordia_net::memory::MemoryHub;
use concordia_net::session::{ClientConfig, ServerSecret, SessionClient};
use concordia_net_engine::config::{ACKS, CONTROL, PredictionSection, RPC_RELIABLE, channels};
use concordia_net_engine::driver::{NetClient, NetDriver, NetServer, world_tick};
use concordia_net_engine::module::{NetHandle, play_schedule};
use concordia_net_engine::record::NET_SOURCE;
use concordia_net_engine::rewind::with_view;
use concordia_net_engine::rpc::{RpcCall, encode_call};
use concordia_net_engine::{NetOwner, NetPredicted, NetReplicated, NetRole, NetSection};
use concordia_physics::{
    BodyKind, Collider, ColliderShape, PhysicsModule, PhysicsQueries, PhysicsSettings, QueryFilter,
    RigidBody, Trace,
};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_scene::builtin::Transform;
use concordia_terra::{
    Moment, Phase, PlayerViews, SimLoop, SystemCtx, View, World, WorldHash, processor,
    register_component, system,
};
use serde::{Deserialize, Serialize};
use support::{Linked, build, link, on};

/// A shot straight down z at `x`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server))]
struct Shot {
    x: f32,
}

/// The same as a predicted input.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server, predicted))]
struct PredictedShot {
    x: f32,
}

/// How the shooter did (server state, so it is in the hashes).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default)]
struct Score {
    hits: u32,
    refused: u32,
}

/// What a shot met: as the shooter saw the world (or why not), and now.
#[derive(Debug, Clone)]
struct Outcome {
    seen: Result<Vec<EntityId>, String>,
    now: Vec<EntityId>,
}

type Outcomes = Arc<Mutex<Vec<Outcome>>>;

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_net_engine::register_types(&mut registry).unwrap();
    register_component::<Transform>(&mut registry).unwrap();
    register_component::<Shot>(&mut registry).unwrap();
    register_component::<PredictedShot>(&mut registry).unwrap();
    register_component::<Score>(&mut registry).unwrap();
    registry
}

/// The scene both sides load: player 0's shooter, and a target that moves at 12 m/s.
fn arena() -> (World, EntityId, EntityId) {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    let shooter = world.spawn(&mut ids).unwrap();
    let target = world.spawn(&mut ids).unwrap();
    for e in [shooter, target] {
        world.insert(e, Transform::default()).unwrap();
        world.insert(e, NetReplicated).unwrap();
    }
    world.insert(shooter, NetOwner { player: 0 }).unwrap();
    world.insert(shooter, NetPredicted::default()).unwrap();
    world.insert(shooter, Score::default()).unwrap();
    let body = RigidBody {
        kind: BodyKind::Kinematic,
        ..RigidBody::default()
    };
    let ball = Collider {
        shape: ColliderShape::Sphere { radius: 0.3 },
        ..Collider::default()
    };
    world.insert(target, body).unwrap();
    world.insert(target, ball).unwrap();
    (world, shooter, target)
}

/// Goes back and forth along x between -15 and 15 metres.
fn path(tick: u64) -> f32 {
    let at = (tick % 300) as f32 * 0.2;
    if at < 30.0 { at - 15.0 } else { 45.0 - at }
}

fn drive(target: EntityId) -> impl concordia_terra::System {
    system("game.drive", move |world: &mut World, _: &SystemCtx<'_>| {
        let x = path(world_tick(world));
        world.get_mut::<Transform>(target).unwrap().translation.x = x;
    })
    .server_only()
}

fn trace(x: f32, seen_by: Option<u16>) -> Trace {
    Trace {
        filter: QueryFilter {
            seen_by,
            ..QueryFilter::default()
        },
        multi: true,
        ..Trace::line(Vec3::new(x, 0.0, 10.0), Vec3::new(x, 0.0, -10.0))
    }
}

/// The game's hit check, for both kinds of shot.
fn shoot(queries: PhysicsQueries, outcomes: Outcomes) -> impl concordia_terra::Processor {
    processor("game.shoot", Phase::PostPhysics)
        .receives::<Shot>()
        .receives::<PredictedShot>()
        .writes::<Score>()
        .server_only()
        .run(move |view: &mut View<'_>, _: &SystemCtx<'_>| {
            let plain = view
                .signals::<Shot>()
                .unwrap()
                .iter()
                .map(|(e, s)| (*e, s.x));
            let predicted = view.signals::<PredictedShot>().unwrap();
            let shots: Vec<(EntityId, f32)> = plain
                .chain(predicted.iter().map(|(e, s)| (*e, s.x)))
                .collect();
            for (shooter, x) in shots {
                let hit = |seen_by| {
                    let hits = queries.trace(&trace(x, seen_by));
                    hits.map(|h| h.iter().map(|h| h.entity).collect::<Vec<_>>())
                        .map_err(|e| e.to_string())
                };
                let outcome = Outcome {
                    seen: hit(Some(0)),
                    now: hit(None).unwrap(),
                };
                view.query::<&mut Score>().unwrap().for_each(|id, score| {
                    if id == shooter {
                        match &outcome.seen {
                            Ok(hits) => score.hits += hits.len() as u32,
                            Err(_) => score.refused += 1,
                        }
                    }
                });
                outcomes.lock().unwrap().push(outcome);
            }
        })
}

struct Side {
    world: World,
    sim: SimLoop,
    handle: NetHandle,
}

impl Side {
    fn new(
        role: NetRole,
        driver: NetDriver,
        target: EntityId,
        mut world: World,
        o: Outcomes,
    ) -> Self {
        match &driver {
            NetDriver::Server(s) => s.prepare(&mut world),
            NetDriver::Client(c) => c.prepare(&mut world),
        }
        let handle = NetHandle::new(NetSection::default());
        handle.set(driver);
        let mut schedule = play_schedule(role, &handle);
        let physics = PhysicsModule::new(PhysicsSettings::default());
        let setup = physics.play_on(&mut world, NonZeroUsize::MIN).unwrap();
        schedule.append(setup.schedule);
        schedule.add_in(Phase::PrePhysics, drive(target));
        let queries = world.resource::<PhysicsQueries>().unwrap().clone();
        schedule.add_processor(shoot(queries, o));
        let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
        Self { world, sim, handle }
    }
}

struct Game {
    hub: MemoryHub,
    server: Side,
    client: Option<(Side, Linked)>,
    jobs: JobSystem,
    shooter: EntityId,
    target: EntityId,
    outcomes: Outcomes,
    hashes: Vec<WorldHash>,
}

impl Game {
    /// The server alone, playing back `recorded` if given.
    fn server(recorded: Option<Vec<ExternalRecord>>) -> Self {
        Self::server_with(recorded, NetSection::default())
    }

    /// The same with `section`'s settings.
    fn server_with(recorded: Option<Vec<ExternalRecord>>, section: NetSection) -> Self {
        let (hub, transport) = MemoryHub::new(channels().unwrap());
        let section = NetSection {
            role: NetRole::Server,
            ..section
        };
        let server = NetServer::new(
            Box::new(transport),
            section,
            &registry(),
            ServerSecret::from_seed(7),
            build(),
            TickRate::HZ_60,
        )
        .unwrap();
        let (mut world, shooter, target) = arena();
        if let Some(records) = recorded {
            world.insert_resource(ExternalInputs::playing(records));
        }
        let outcomes = Outcomes::default();
        let driver = NetDriver::Server(Box::new(server));
        Self {
            hub,
            server: Side::new(NetRole::Server, driver, target, world, outcomes.clone()),
            client: None,
            jobs: JobSystem::new(NonZeroUsize::MIN).unwrap(),
            shooter,
            target,
            outcomes,
            hashes: Vec::new(),
        }
    }

    /// A server and a client over `link`, a second in.
    fn new(link: PeerLink, prediction: PredictionSection) -> Self {
        let mut game = Self::server(None);
        let simulator = LinkSimulator::with_link(game.hub.connect().unwrap(), 5, link).unwrap();
        let linked = Linked(Arc::new(Mutex::new(simulator)));
        let client = NetClient::new(Box::new(linked.clone()), &registry(), build(), None)
            .unwrap()
            .with_prediction(prediction)
            .unwrap()
            .with_interpolation(100, TickRate::HZ_60);
        let driver = NetDriver::Client(Box::new(client));
        let (world, ..) = arena();
        let side = Side::new(
            NetRole::Client,
            driver,
            game.target,
            world,
            Outcomes::default(),
        );
        game.client = Some((side, linked));
        (0..90).for_each(|_| game.tick());
        game
    }

    fn server_tick(&mut self) {
        self.server.sim.step(&mut self.server.world, &self.jobs, 1);
        self.hashes.push(self.server.world.state_hash().unwrap());
    }

    fn tick(&mut self) {
        self.server_tick();
        if let Some((client, link)) = &mut self.client {
            let tick = Duration::from_nanos(1_000_000_000 / 60);
            link.0.lock().unwrap().advance(tick).unwrap();
            client.sim.step(&mut client.world, &self.jobs, 1);
        }
    }

    fn client(&mut self) -> &mut World {
        &mut self.client.as_mut().unwrap().0.world
    }

    /// Where the client's screen has the target.
    fn on_screen(&mut self) -> f32 {
        let target = self.target;
        self.client()
            .get::<Transform>(target)
            .unwrap()
            .translation
            .x
    }

    fn server_x(&self) -> f32 {
        let t = self.server.world.get::<Transform>(self.target);
        t.unwrap().translation.x
    }

    /// Fires `shots` at the target as the client sees it, one every 7 ticks.
    fn fire(&mut self, shots: u32, predicted: bool) {
        let shooter = self.shooter;
        for _ in 0..shots {
            let x = self.on_screen();
            match predicted {
                true => self.client().signal(shooter, PredictedShot { x }),
                false => self.client().signal(shooter, Shot { x }),
            }
            (0..7).for_each(|_| self.tick());
        }
        (0..60).for_each(|_| self.tick());
    }

    fn outcomes(&self) -> Vec<Outcome> {
        self.outcomes.lock().unwrap().clone()
    }

    fn score(&self) -> Score {
        *self.server.world.get::<Score>(self.shooter).unwrap()
    }

    fn views(&self) -> PlayerViews {
        self.server.world.resource::<PlayerViews>().unwrap().clone()
    }
}

#[test]
fn a_hit_the_client_saw_is_honoured_within_the_cap() {
    for predicted in [false, true] {
        let prediction = if predicted { on() } else { Default::default() };
        // The default delay and cap cover a round trip of 150 ms, unevenly.
        let mut game = Game::new(link(75, 8, 0.0), prediction);
        game.fire(40, predicted);
        let outcomes = game.outcomes();
        assert_eq!(outcomes.len(), 40);
        for (i, o) in outcomes.iter().enumerate() {
            assert_eq!(
                o.seen,
                Ok(vec![game.target]),
                "shot {i}, predicted {predicted}"
            );
        }
        let lucky = outcomes.iter().filter(|o| !o.now.is_empty()).count();
        assert!(lucky < 6, "without a rewind {lucky} would hit");
        assert_eq!(game.score().hits, 40);
        let stats = game.views().stats();
        assert_eq!((stats.used, stats.refused), (40, 0));
    }
}

#[test]
fn a_miss_stays_a_miss() {
    let mut game = Game::new(link(30, 0, 0.0), PredictionSection::default());
    let shooter = game.shooter;
    for _ in 0..20 {
        // Where the server has the target now: more than its size ahead of what the client saw.
        let x = game.server_x();
        game.client().signal(shooter, Shot { x });
        (0..5).for_each(|_| game.tick());
    }
    let missed = game.outcomes();
    let missed = missed.iter().filter(|o| o.seen == Ok(Vec::new())).count();
    assert!(missed >= 17, "all but those at a turn: {missed}");
}

#[test]
fn rewinds_past_the_cap_are_refused() {
    let mut game = Game::new(link(130, 0, 0.0), PredictionSection::default());
    game.fire(10, false);
    let outcomes = game.outcomes();
    assert_eq!(outcomes.len(), 10);
    for o in &outcomes {
        let refused = o.seen.as_ref().unwrap_err();
        assert!(refused.contains("rewind_cap_ms (350)"), "{refused}");
    }
    assert_eq!(
        game.score(),
        Score {
            hits: 0,
            refused: 10
        }
    );
    assert_eq!(game.views().stats().refused, 10);
}

#[test]
fn the_clients_bodies_stand_where_they_are_shown() {
    let mut game = Game::new(link(30, 10, 0.0), PredictionSection::default());
    let target = game.target;
    for _ in 0..60 {
        game.tick();
        let x = game.on_screen();
        let queries = game.client().resource::<PhysicsQueries>().unwrap().clone();
        let hit = queries.trace(&trace(x, Some(0))).unwrap();
        assert_eq!(hit.first().map(|h| h.entity), Some(target));
        assert!((hit[0].distance - 9.7).abs() < 1e-3, "through its middle");
    }
}

#[test]
fn a_session_with_rewinds_replays_to_the_same_hashes() {
    let mut live = Game::new(link(25, 10, 0.02), on());
    live.fire(15, true);
    live.fire(15, false);
    assert!(live.score().hits > 20, "{:?}", live.score());
    let inputs = live.server.world.resource::<ExternalInputs>().unwrap();
    let records = inputs.applied.iter().filter(|r| r.source == NET_SOURCE);
    let records: Vec<ExternalRecord> = records.cloned().collect();
    assert!(records.iter().any(|r| r.payload.contains("\"viewed\"")));

    let mut replay = Game::server(Some(records));
    (0..live.hashes.len()).for_each(|_| replay.server_tick());
    assert_eq!(replay.hashes, live.hashes);
    assert_eq!(replay.score(), live.score());
    assert_eq!(replay.views().stats(), live.views().stats());
}

#[test]
fn forged_views_are_bounded() {
    // Too low a cap for the oldest view a client may show.
    let section = NetSection {
        rewind_cap_ms: 200,
        ..NetSection::default()
    };
    let mut game = Game::server_with(None, section);
    let config = ClientConfig::new(CONTROL, build());
    let mut forger = SessionClient::new(game.hub.connect().unwrap(), config).unwrap();
    while forger.player().is_none() {
        game.server_tick();
        forger.poll();
    }
    (0..60).for_each(|_| game.server_tick());
    let net = |e| {
        let handle = game.server.handle.lock();
        let server = handle.as_ref().and_then(NetDriver::server);
        server.unwrap().map().net(e).unwrap()
    };
    let shot = RpcCall {
        rpc: "Shot".into(),
        target: net(game.shooter),
        args: Bytes::copy_from_slice(&0.0f32.to_le_bytes()),
        reliable: true,
    };
    let shot = encode_call(&shot).unwrap();
    // It acknowledged the newest packet, and claims a moment.
    let mut claim = |game: &mut Game, view: Option<Moment>| {
        let sent = {
            let handle = game.server.handle.lock();
            let server = handle.as_ref().and_then(NetDriver::server).unwrap();
            let connection = server.replicator().connections()[0];
            let last = server.replicator().last_breakdown(connection).unwrap();
            last.unwrap().sequence
        };
        let ack = Bytes::copy_from_slice(&sent.to_le_bytes());
        forger.send(ACKS, ack).unwrap();
        // The ack is applied before a call that comes after it.
        game.server_tick();
        forger.send(RPC_RELIABLE, with_view(view, &shot)).unwrap();
        let now = world_tick(&game.server.world);
        game.server_tick();
        game.views().begin_tick(now);
        game.views()
            .rewind(0)
            .map(|r| (now as f64 - r.seen.at.ticks(), now))
    };
    let unknown = claim(&mut game, None);
    assert!(unknown.is_err(), "no claim is no view");
    let (behind, _) = claim(&mut game, Some(Moment(u64::MAX))).unwrap();
    assert_eq!(behind, 0.0, "never the future");
    // An old one is moved to what a client with this delay may show; that is past the cap here.
    let refused = claim(&mut game, Some(Moment(0))).unwrap_err().to_string();
    assert!(refused.contains("past [net] rewind_cap_ms"), "{refused}");
    let handle = game.server.handle.lock();
    let server = handle.as_ref().and_then(NetDriver::server).unwrap();
    assert_eq!(server.clamped_views(), 2);
}
