//! Prediction fixtures (M22 22.3a): a predicted mover, sessions over a simulated link, and a state
//! kept outside components.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_net::link::{LinkSettings, LinkSimulator, PeerLink, Probability};
use concordia_net::memory::{MemoryHub, MemoryTransport};
use concordia_net::session::{BuildIdentity, ServerSecret};
use concordia_net::{ChannelId, Delivery, NetError, PeerId, Transport, TransportEvent};
use concordia_net_engine::config::{PROTOCOL, PredictionSection, channels};
use concordia_net_engine::driver::{NetClient, NetDriver, NetServer};
use concordia_net_engine::module::{NetHandle, play_schedule};
use concordia_net_engine::predict::PredictionStats;
use concordia_net_engine::{NetOwner, NetPredicted, NetRole, NetSection};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_scene::builtin::Transform;
use concordia_terra::{
    Phase, PredictedState, PredictedStates, SavedState, Schedule, SimLoop, SystemCtx, View, World,
    WorldHash, processor, register_component, system,
};
use serde::{Deserialize, Serialize};

pub const DT: f32 = 1.0 / 60.0;

/// Moves along x at `v` metres per second.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default)]
pub struct Mover {
    #[reflect(replicated)]
    pub x: f32,
    #[reflect(replicated)]
    pub v: f32,
}

/// The input: set the speed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server, predicted))]
pub struct Move {
    pub v: f32,
}

/// A server RPC that isn't an input.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server))]
pub struct Shout {
    pub loud: u32,
}

/// State no component holds: how many ticks each mover ran, like a character's in physics.
#[derive(Clone, Default)]
pub struct Outside(pub Arc<Mutex<OutsideState>>);

#[derive(Default)]
pub struct OutsideState {
    pub steps: BTreeMap<EntityId, u64>,
    pub calls: Vec<&'static str>,
}

impl PredictedState for Outside {
    fn save(&self, _: &World, entity: EntityId) -> Option<SavedState> {
        let steps = self.0.lock().unwrap().steps.get(&entity).copied()?;
        Some(Arc::new(steps))
    }

    fn restore(&self, _: &World, entity: EntityId, saved: &SavedState) -> Result<(), String> {
        let steps = *saved.downcast_ref::<u64>().ok_or("not steps")?;
        let mut state = self.0.lock().unwrap();
        state.steps.insert(entity, steps);
        state.calls.push("restore");
        Ok(())
    }

    fn correct(&self, _: &World, _: EntityId) -> Result<(), String> {
        self.0.lock().unwrap().calls.push("correct");
        Ok(())
    }

    fn settle(&self, _: &World, _: f32) -> Result<(), String> {
        self.0.lock().unwrap().calls.push("settle");
        Ok(())
    }
}

pub fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_net_engine::register_types(&mut registry).unwrap();
    register_component::<Transform>(&mut registry).unwrap();
    register_component::<Mover>(&mut registry).unwrap();
    register_component::<Move>(&mut registry).unwrap();
    register_component::<Shout>(&mut registry).unwrap();
    registry
}

pub fn build() -> BuildIdentity {
    BuildIdentity::new("concordia-test", PROTOCOL, &[("net", "predict")]).unwrap()
}

/// The game's one predicted system.
fn mover(outside: Outside) -> impl concordia_terra::Processor {
    processor("game.move", Phase::Physics)
        .receives::<Move>()
        .writes::<Mover>()
        .writes::<Transform>()
        .predicted()
        .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
            let speeds: BTreeMap<EntityId, f32> = view
                .signals::<Move>()
                .unwrap()
                .iter()
                .map(|(e, m)| (*e, m.v))
                .collect();
            view.query::<(&mut Mover, &mut Transform)>()
                .unwrap()
                .for_each(|id, (mover, transform)| {
                    mover.v = speeds.get(&id).copied().unwrap_or(mover.v);
                    mover.x += mover.v * ctx.dt;
                    transform.translation.x = mover.x;
                    *outside.0.lock().unwrap().steps.entry(id).or_default() += 1;
                });
        })
}

/// An input to raise after this tick's prediction.
#[derive(Clone)]
pub struct Late(pub EntityId, pub Move);

fn raise_late(world: &mut World, _: &SystemCtx<'_>) {
    if let Some(Late(entity, input)) = world.remove_resource::<Late>() {
        world.signal(entity, input);
    }
}

/// A client's transport: a link simulator the test's clock drives.
#[derive(Clone)]
pub struct Linked(pub Arc<Mutex<LinkSimulator<MemoryTransport>>>);

impl Transport for Linked {
    fn send(&mut self, peer: PeerId, channel: ChannelId, bytes: Bytes) -> Result<(), NetError> {
        self.0.lock().unwrap().send(peer, channel, bytes)
    }
    fn poll(&mut self) -> Vec<TransportEvent> {
        self.0.lock().unwrap().poll()
    }
    fn disconnect(&mut self, peer: PeerId, reason: &str) -> Result<(), NetError> {
        self.0.lock().unwrap().disconnect(peer, reason)
    }
    fn delivery(&self, channel: ChannelId) -> Option<Delivery> {
        self.0.lock().unwrap().delivery(channel)
    }
    fn max_message_len(&self, channel: ChannelId) -> Option<usize> {
        self.0.lock().unwrap().max_message_len(channel)
    }
}

/// A link with `latency` milliseconds each way.
pub fn link(latency: u64, jitter: u64, loss: f64) -> PeerLink {
    PeerLink::symmetric(LinkSettings {
        latency: Duration::from_millis(latency),
        jitter: Duration::from_millis(jitter),
        loss: Probability::new(loss).unwrap(),
        ..LinkSettings::default()
    })
}

/// A world on a play schedule with the game's system.
pub struct Peer {
    pub world: World,
    pub sim: SimLoop,
    pub handle: NetHandle,
    pub outside: Outside,
}

impl Peer {
    pub fn new(role: NetRole, driver: Option<NetDriver>, mut world: World, game: &Game) -> Self {
        let outside = Outside::default();
        let play = game(&mut world, &outside);
        match &driver {
            Some(NetDriver::Server(s)) => s.prepare(&mut world),
            Some(NetDriver::Client(c)) => c.prepare(&mut world),
            None => {}
        }
        let handle = NetHandle::new(NetSection::default());
        if let Some(driver) = driver {
            handle.set(driver);
        }
        let mut schedule = play_schedule(role, &handle);
        schedule.append(play);
        let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
        Self {
            world,
            sim,
            handle,
            outside,
        }
    }

    /// The game without a network.
    pub fn standalone(world: World) -> Self {
        Self::standalone_of(world, &(Arc::new(mover_game) as Game))
    }

    /// The same for another game.
    pub fn standalone_of(world: World, game: &Game) -> Self {
        Self::new(NetRole::Standalone, None, world, game)
    }

    pub fn step(&mut self, jobs: &JobSystem) {
        self.sim.step(&mut self.world, jobs, 1);
    }

    pub fn server<R>(&self, f: impl FnOnce(&mut NetServer) -> R) -> R {
        match self.handle.lock().as_mut() {
            Some(NetDriver::Server(s)) => f(s),
            _ => panic!("not a server"),
        }
    }

    pub fn client<R>(&self, f: impl FnOnce(&mut NetClient) -> R) -> R {
        match self.handle.lock().as_mut() {
            Some(NetDriver::Client(c)) => f(c),
            _ => panic!("not a client"),
        }
    }

    pub fn stats(&self) -> PredictionStats {
        self.client(|c| c.prediction().stats().clone())
    }

    pub fn mover(&self, entity: EntityId) -> Mover {
        *self.world.get::<Mover>(entity).unwrap()
    }
}

/// What a game adds to a new play world: its resources and its systems.
pub type Game = Arc<dyn Fn(&mut World, &Outside) -> Schedule>;

/// The mover game.
fn mover_game(world: &mut World, outside: &Outside) -> Schedule {
    PredictedStates::register(world, outside.clone());
    let mut schedule = Schedule::new();
    schedule.add_processor(mover(outside.clone()));
    schedule.add_in(Phase::PostPhysics, system("game.late", raise_late));
    schedule
}

/// A server and its clients, each over its own simulated link.
pub struct Session {
    game: Game,
    registry: TypeRegistry,
    /// What clients begin with (the scene both sides load).
    scene: World,
    pub hub: MemoryHub,
    pub server: Peer,
    pub clients: Vec<Peer>,
    links: Vec<Linked>,
    pub jobs: JobSystem,
    pub hashes: Vec<WorldHash>,
}

/// `[net.prediction]`, on, with every other value the default.
pub fn on() -> PredictionSection {
    PredictionSection {
        enabled: true,
        ..PredictionSection::default()
    }
}

impl Session {
    /// A server on `world`, with a checkpoint every tick.
    pub fn new(world: World) -> Self {
        Self::with(world, World::new(), registry(), Arc::new(mover_game))
    }

    /// The same for another game, whose clients begin with `scene`.
    pub fn with(world: World, scene: World, registry: TypeRegistry, game: Game) -> Self {
        let section = NetSection {
            role: NetRole::Server,
            checkpoint_every: 1,
            ..NetSection::default()
        };
        Self::start(world, scene, registry, game, section)
    }

    /// A server on `world` with its own `[net]`.
    pub fn with_section(world: World, section: NetSection) -> Self {
        let game = Arc::new(mover_game);
        Self::start(world, World::new(), registry(), game, section)
    }

    fn start(
        world: World,
        scene: World,
        registry: TypeRegistry,
        game: Game,
        section: NetSection,
    ) -> Self {
        let (hub, transport) = MemoryHub::new(channels().unwrap());
        let server = NetServer::new(
            Box::new(transport),
            section,
            &registry,
            ServerSecret::from_seed(7),
            build(),
            TickRate::HZ_60,
        )
        .unwrap();
        Self {
            hub,
            server: Peer::new(
                NetRole::Server,
                Some(NetDriver::Server(Box::new(server))),
                world,
                &game,
            ),
            game,
            registry,
            scene,
            clients: Vec::new(),
            links: Vec::new(),
            jobs: JobSystem::new(NonZeroUsize::MIN).unwrap(),
            hashes: Vec::new(),
        }
    }

    /// Connects a client over `link` predicting as `prediction` says; returns its index.
    pub fn connect(&mut self, link: PeerLink, prediction: PredictionSection) -> usize {
        self.connect_showing(link, prediction, 0, self.scene.clone())
    }

    /// [`connect`](Self::connect), showing remote entities `delay_ms` behind in `world`.
    pub fn connect_showing(
        &mut self,
        link: PeerLink,
        prediction: PredictionSection,
        delay_ms: u32,
        world: World,
    ) -> usize {
        let seed = 5 + self.clients.len() as u64;
        let simulator = LinkSimulator::with_link(self.hub.connect().unwrap(), seed, link).unwrap();
        let linked = Linked(Arc::new(Mutex::new(simulator)));
        self.links.push(linked.clone());
        let client = NetClient::new(Box::new(linked), &self.registry, build(), None)
            .unwrap()
            .with_prediction(prediction)
            .unwrap()
            .with_interpolation(delay_ms, TickRate::HZ_60);
        self.clients.push(Peer::new(
            NetRole::Client,
            Some(NetDriver::Client(Box::new(client))),
            world,
            &self.game,
        ));
        self.clients.len() - 1
    }

    /// One tick: the server, then every client.
    pub fn tick(&mut self) {
        self.server_tick();
        for (client, link) in self.clients.iter_mut().zip(&self.links) {
            let tick = Duration::from_nanos(1_000_000_000 / 60);
            link.0.lock().unwrap().advance(tick).unwrap();
            client.step(&self.jobs);
        }
    }

    pub fn server_tick(&mut self) {
        self.server.step(&self.jobs);
        self.hashes.push(self.server.world.state_hash().unwrap());
    }

    /// Changes client `i`'s link.
    pub fn set_link(&mut self, i: usize, link: PeerLink) {
        let mut simulator = self.links[i].0.lock().unwrap();
        simulator.set_default_link(link).unwrap();
    }

    pub fn ticks(&mut self, n: u32) {
        (0..n).for_each(|_| self.tick());
    }

    /// Client `i`'s copy of the server's `entity`.
    pub fn local(&self, i: usize, entity: EntityId) -> EntityId {
        let net = self.server.server(|s| s.map().net(entity)).unwrap();
        self.clients[i].client(|c| c.map().entity(net)).unwrap()
    }

    /// Ticks until client `i` predicts something and heard back from the server about it.
    pub fn until_predicting(&mut self, i: usize) {
        for _ in 0..200 {
            self.tick();
            let ready = self.clients[i].client(|c| {
                let p = c.prediction();
                p.entities().count() > 0 && c.player().is_some()
            });
            let player = self.clients[i].client(|c| c.player());
            let heard = player.is_some_and(|p| {
                self.server
                    .server(|s| s.inputs(p).is_some_and(|b| b.processed().is_some()))
            });
            if ready && heard {
                self.ticks(30);
                return;
            }
        }
        panic!("client {i} never predicted");
    }

    /// Raises `signal` on client `i`'s copy of `entity`, before its next tick.
    pub fn raise<S: concordia_terra::Component>(&mut self, i: usize, entity: EntityId, signal: S) {
        let local = self.local(i, entity);
        self.clients[i].world.signal(local, signal);
    }

    /// Mismatches the clients' checkpoints reported.
    pub fn mismatches(&self) -> u64 {
        self.server
            .world
            .resource::<concordia_net_engine::checks::NetMismatches>()
            .map_or(0, |m| m.total())
    }
}

/// Spawns a mover owned by `owner`, marked predicted or not.
pub fn spawn(
    world: &mut World,
    ids: &mut DeterministicIdGen,
    owner: u16,
    predicted: bool,
) -> EntityId {
    let e = world.spawn(ids).unwrap();
    world.insert(e, Mover::default()).unwrap();
    world.insert(e, Transform::default()).unwrap();
    world.insert(e, NetOwner { player: owner }).unwrap();
    if predicted {
        world.insert(e, NetPredicted::default()).unwrap();
    }
    e
}

/// A world with one predicted mover for player 0.
pub fn one_mover() -> (World, EntityId) {
    let mut world = World::new();
    let e = spawn(&mut world, &mut DeterministicIdGen::new(3), 0, true);
    (world, e)
}
