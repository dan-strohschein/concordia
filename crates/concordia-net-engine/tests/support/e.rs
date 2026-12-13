//! Agent E's helpers (22.2e): a test game (a replicated `Pos`, a server `Push` RPC), a session of
//! drivers over `concordia_net::memory`, and a transport-free replication pipe.
#![allow(dead_code)]

use std::num::NonZeroUsize;

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_net::memory::MemoryHub;
use concordia_net::session::{BuildIdentity, PlayerId, ServerSecret};
use concordia_net_engine::bridge::{PropertyTable, TerraSource};
use concordia_net_engine::checks::{self, MismatchReport};
use concordia_net_engine::driver::{NetClient, NetServer};
use concordia_net_engine::record::{NetPlayerJoined, NetPlayerLeft};
use concordia_net_engine::{NetMap, NetOwner, NetRole, NetSection};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_replication::relevance::AlwaysRelevant;
use concordia_replication::snapshot::{ClientReplica, Replicator};
use concordia_replication::{Budget, ConnectionId};
use concordia_terra::{Schedule, SimLoop, World, WorldHash};
use serde::{Deserialize, Serialize};

/// A replicated position.
#[derive(Debug, Clone, Copy, PartialEq, Reflect, Serialize, Deserialize)]
pub struct Pos {
    /// Metres along x.
    #[reflect(replicated)]
    pub x: f32,
}

/// A server RPC moving the caller's pawn.
#[derive(Debug, Clone, Copy, PartialEq, Reflect, Serialize, Deserialize)]
#[reflect(rpc(server))]
pub struct Push {
    /// Metres to move.
    pub dx: f32,
}

pub type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The registry every world here shares.
pub fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_net_engine::register_types(&mut registry).expect("net types");
    concordia_terra::register_component::<Pos>(&mut registry).expect("Pos");
    concordia_terra::register_component::<Push>(&mut registry).expect("Push");
    registry
}

pub fn rate() -> TickRate {
    TickRate::from_hz(30).expect("rate")
}

fn build() -> BuildIdentity {
    BuildIdentity::new("concordia-test", 1, &[("game", "e")]).expect("build identity")
}

fn jobs() -> JobSystem {
    JobSystem::new(NonZeroUsize::MIN).expect("jobs")
}

/// `[net]` for a server checkpointing every `every` ticks.
pub fn section(every: u32) -> NetSection {
    NetSection {
        role: NetRole::Server,
        checkpoint_every: every,
        ..NetSection::default()
    }
}

/// A world on a simulation loop with an empty schedule.
pub struct Sim {
    pub world: World,
    pub sim: SimLoop,
}

impl Sim {
    pub fn new(mut world: World) -> Self {
        let sim = SimLoop::new(rate(), Schedule::new(), &mut world).expect("sim loop");
        Self { world, sim }
    }

    pub fn step(&mut self, jobs: &JobSystem) {
        self.sim.step(&mut self.world, jobs, 1);
    }
}

/// The server's gameplay: a pawn per joined player, removed when it leaves; `Push` moves it.
pub struct Game {
    ids: DeterministicIdGen,
}

impl Default for Game {
    fn default() -> Self {
        Self {
            ids: DeterministicIdGen::new(7),
        }
    }
}

impl Game {
    /// Reacts to the signals delivered this tick.
    pub fn run(&mut self, world: &mut World) {
        let joined: Vec<u16> = world
            .signals::<NetPlayerJoined>()
            .iter()
            .map(|(_, s)| s.player)
            .collect();
        for player in joined {
            let pawn = world.spawn(&mut self.ids).expect("spawn pawn");
            world.insert(pawn, NetOwner { player }).expect("owner");
            world.insert(pawn, Pos { x: 0.0 }).expect("pos");
        }
        let left: Vec<u16> = world
            .signals::<NetPlayerLeft>()
            .iter()
            .map(|(_, s)| s.player)
            .collect();
        for player in left {
            if let Some(pawn) = pawn_of(world, player) {
                world.despawn(pawn).expect("despawn pawn");
            }
        }
        let pushes: Vec<(EntityId, f32)> = world
            .signals::<Push>()
            .iter()
            .map(|(e, p)| (*e, p.dx))
            .collect();
        for (pawn, dx) in pushes {
            if let Some(pos) = world.get_mut::<Pos>(pawn) {
                pos.x += dx;
            }
        }
    }
}

/// The entity `player` owns, if any.
pub fn pawn_of(world: &World, player: u16) -> Option<EntityId> {
    world
        .iter::<NetOwner>()
        .find(|(_, o)| o.player == player)
        .map(|(e, _)| e)
}

/// One client: its driver and its world.
pub struct Client {
    pub driver: NetClient,
    pub sim: Sim,
}

impl Client {
    pub fn player(&self) -> Option<PlayerId> {
        self.driver.player()
    }

    /// The pawn this client owns, once replicated.
    pub fn pawn(&self) -> Option<EntityId> {
        pawn_of(&self.sim.world, self.player()?.0)
    }
}

/// A server and its clients over one memory hub.
pub struct Session {
    pub hub: MemoryHub,
    pub server: NetServer,
    pub sim: Sim,
    pub game: Game,
    pub clients: Vec<Client>,
    pub jobs: JobSystem,
    pub hashes: Vec<WorldHash>,
}

impl Session {
    /// A server over a fresh hub on `world` (no clients yet).
    pub fn new(section: NetSection, world: World) -> Self {
        let (hub, transport) = MemoryHub::new(concordia_net_engine::config::channels().unwrap());
        let server = NetServer::new(
            Box::new(transport),
            section,
            &registry(),
            ServerSecret::from_seed(3),
            build(),
            rate(),
        )
        .expect("server");
        let mut sim = Sim::new(world);
        server.prepare(&mut sim.world);
        Self {
            hub,
            server,
            sim,
            game: Game::default(),
            clients: Vec::new(),
            jobs: jobs(),
            hashes: Vec::new(),
        }
    }

    /// Connects a client; returns its index.
    pub fn connect(&mut self) -> usize {
        let transport = self.hub.connect().expect("connect");
        let driver =
            NetClient::new(Box::new(transport), &registry(), build(), None).expect("client");
        let mut sim = Sim::new(World::new());
        driver.prepare(&mut sim.world);
        self.clients.push(Client { driver, sim });
        self.clients.len() - 1
    }

    /// One server tick, then one tick of each client; `act` runs on each client before its step.
    pub fn tick(&mut self, mut act: impl FnMut(usize, &mut Client)) {
        self.server_tick();
        for (i, c) in self.clients.iter_mut().enumerate() {
            c.driver.receive(&mut c.sim.world).expect("client receive");
            act(i, c);
            c.sim.step(&self.jobs);
            c.driver.send(&mut c.sim.world).expect("client send");
        }
    }

    /// The server's half of a tick, recording the world hash at its end.
    pub fn server_tick(&mut self) {
        self.server
            .receive(&mut self.sim.world)
            .expect("server receive");
        self.sim.step(&self.jobs);
        self.game.run(&mut self.sim.world);
        self.server.send(&mut self.sim.world).expect("server send");
        self.hashes
            .push(self.sim.world.state_hash().expect("world hash"));
    }

    /// Ticks until every client has its pawn (at most `limit` ticks).
    pub fn until_pawns(&mut self, limit: u32) {
        for _ in 0..limit {
            if self.clients.iter().all(|c| c.pawn().is_some()) {
                return;
            }
            self.tick(|_, _| {});
        }
        panic!("clients never received their pawns in {limit} ticks");
    }
}

/// The server side of replication and one client, wired directly (no transport).
pub struct Pipe {
    pub server: World,
    pub client: World,
    pub table: PropertyTable,
    pub replicator: Replicator,
    pub replica: ClientReplica,
    pub server_map: NetMap,
    pub client_map: NetMap,
    ids: DeterministicIdGen,
}

/// The pipe's one connection.
pub const CONN: ConnectionId = ConnectionId(1);

impl Pipe {
    pub fn new() -> Self {
        let table = PropertyTable::build(&registry()).expect("table");
        let mut replicator =
            concordia_net_engine::relevance::replicator_for(&NetSection::default(), &table)
                .expect("replicator");
        replicator
            .add_connection(CONN, Budget::new(4096).expect("budget"), [0.0; 3])
            .expect("connection");
        let replica = concordia_net_engine::relevance::replica_for(&table).expect("replica");
        Self {
            server: World::new(),
            client: World::new(),
            table,
            replicator,
            replica,
            server_map: NetMap::default(),
            client_map: NetMap::default(),
            ids: DeterministicIdGen::new(11),
        }
    }

    /// Spawns a replicated entity at `x` on the server.
    pub fn spawn(&mut self, x: f32) -> EntityId {
        let e = self.server.spawn(&mut self.ids).expect("spawn");
        self.server.insert(e, Pos { x }).expect("pos");
        e
    }

    /// Builds one packet, applies it on the client and delivers the acks.
    pub fn sync(&mut self) {
        let packet = self.build();
        self.deliver(&packet);
        self.ack();
    }

    /// Assigns ids and builds this tick's packet.
    pub fn build(&mut self) -> Vec<u8> {
        concordia_net_engine::bridge::assign_net_ids(
            &mut self.server,
            &self.table,
            &mut self.server_map,
        )
        .expect("ids");
        let source = TerraSource {
            world: &self.server,
            table: &self.table,
            map: &self.server_map,
        };
        self.replicator
            .build_packet(CONN, &source, &AlwaysRelevant)
            .expect("packet")
    }

    /// Applies a packet to the replica and the client world.
    pub fn deliver(&mut self, packet: &[u8]) {
        let applied = self.replica.apply(packet).expect("apply");
        concordia_net_engine::bridge::apply_to_world(
            &mut self.client,
            &self.table,
            &self.replica,
            &applied,
            &mut self.client_map,
        )
        .expect("apply to world");
    }

    /// Delivers the client's acks to the server.
    pub fn ack(&mut self) {
        for s in self.replica.take_acks() {
            self.replicator.ack(CONN, s).expect("ack");
        }
    }

    /// The server's checkpoint now (always due).
    pub fn checkpoint(&self) -> bytes::Bytes {
        checks::checkpoint_for(&self.replicator, CONN, 0, 1)
            .expect("checkpoint")
            .expect("something acknowledged")
    }

    /// The client's verdict on `bytes`, decoded.
    pub fn check(&self, bytes: &[u8]) -> Option<MismatchReport> {
        checks::on_checkpoint(
            &self.client,
            &self.replica,
            &self.table,
            &self.client_map,
            bytes,
        )
        .expect("checkpoint decodes")
        .map(|b| checks::decode_report(&b).expect("report decodes"))
    }

    /// The client entity mirroring server entity `e`.
    pub fn mirror(&self, e: EntityId) -> EntityId {
        let net = self.server_map.net(e).expect("server net id");
        self.client_map.entity(net).expect("client mirror")
    }
}
