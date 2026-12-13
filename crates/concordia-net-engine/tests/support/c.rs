//! Agent C's (22.2c) shared fixtures: test components and RPCs, and in-process sessions of a
//! server and clients over `concordia_net::memory`, each driven by its own `SimLoop`.
#![allow(dead_code)]

use std::num::NonZeroUsize;

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_net::memory::{MemoryHub, MemoryTransport};
use concordia_net::session::{BuildIdentity, ServerSecret, SessionToken};
use concordia_net_engine::config::{PROTOCOL, channels};
use concordia_net_engine::driver::{NetClient, NetDriver, NetServer};
use concordia_net_engine::module::{NetHandle, play_schedule};
use concordia_net_engine::{NetOwner, NetRole, NetSection};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_terra::{SimLoop, World, register_component};
use serde::{Deserialize, Serialize};

/// Hit points: `hp` replicates, `local` doesn't.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default)]
pub struct Health {
    /// Replicated.
    #[reflect(replicated)]
    pub hp: u32,
    /// Server-only.
    pub local: u32,
}

/// A server RPC: heal the target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server))]
pub struct Heal {
    /// Hit points.
    pub amount: u32,
}

/// A multicast: flash the target on every client that sees it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(multicast))]
pub struct Flash {
    /// Strength.
    pub strength: u32,
}

/// The net module's types plus the fixtures.
pub fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_net_engine::register_types(&mut registry).unwrap();
    register_component::<Health>(&mut registry).unwrap();
    register_component::<Heal>(&mut registry).unwrap();
    register_component::<Flash>(&mut registry).unwrap();
    registry
}

/// The build both sides run.
pub fn build() -> BuildIdentity {
    BuildIdentity::new("concordia-test", PROTOCOL, &[("net", "fixture")]).unwrap()
}

/// `[net]` for a server.
pub fn server_section() -> NetSection {
    NetSection {
        role: NetRole::Server,
        checkpoint_every: 0,
        ..NetSection::default()
    }
}

/// A world driven by a play schedule sharing `handle` with the test.
pub struct Peer {
    /// The world.
    pub world: World,
    /// Its loop.
    pub sim: SimLoop,
    /// The driver slot.
    pub handle: NetHandle,
}

impl Peer {
    fn new(role: NetRole, driver: NetDriver, mut world: World) -> Self {
        match &driver {
            NetDriver::Server(s) => s.prepare(&mut world),
            NetDriver::Client(c) => c.prepare(&mut world),
        }
        let handle = NetHandle::new(server_section());
        handle.set(driver);
        let schedule = play_schedule(role, &handle);
        let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
        Self { world, sim, handle }
    }

    /// Runs one tick.
    pub fn step(&mut self, jobs: &JobSystem) {
        self.sim.step(&mut self.world, jobs, 1);
    }

    /// Runs `f` on the server driver.
    pub fn server<R>(&self, f: impl FnOnce(&mut NetServer) -> R) -> R {
        let mut guard = self.handle.lock();
        match guard.as_mut() {
            Some(NetDriver::Server(s)) => f(s),
            _ => panic!("not a server"),
        }
    }

    /// Runs `f` on the client driver.
    pub fn client<R>(&self, f: impl FnOnce(&mut NetClient) -> R) -> R {
        let mut guard = self.handle.lock();
        match guard.as_mut() {
            Some(NetDriver::Client(c)) => f(c),
            _ => panic!("not a client"),
        }
    }

    /// The local entity for the server entity `net` id.
    pub fn local(&self, net: concordia_replication::NetId) -> Option<EntityId> {
        self.client(|c| c.map().entity(net))
    }
}

/// A server and its clients in one process.
pub struct Session {
    /// Hands out client transports.
    pub hub: MemoryHub,
    /// The server.
    pub server: Peer,
    /// The clients, in connect order (`None` once dropped).
    pub clients: Vec<Option<Peer>>,
    /// The jobs every loop uses.
    pub jobs: JobSystem,
    /// Signals seen pending after each step, by (peer, signal name): peer 0 is the server.
    pub seen: std::collections::BTreeMap<(usize, &'static str), usize>,
}

/// Signals the session counts after every step.
const WATCHED: [&str; 4] = ["Heal", "Flash", "NetPlayerJoined", "NetPlayerLeft"];

impl Session {
    /// A server whose world is `world` (one tick already run, so ids exist), no clients yet.
    pub fn new(world: World) -> Self {
        let registry = registry();
        let (hub, transport) = MemoryHub::new(channels().unwrap());
        let server = NetServer::new(
            Box::new(transport),
            server_section(),
            &registry,
            ServerSecret::from_seed(7),
            build(),
            TickRate::HZ_60,
        )
        .unwrap();
        let mut session = Self {
            hub,
            server: Peer::new(NetRole::Server, NetDriver::Server(Box::new(server)), world),
            clients: Vec::new(),
            jobs: JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap(),
            seen: Default::default(),
        };
        session.server.step(&session.jobs);
        session
    }

    /// Connects a client (rejoining with `token` if given); returns its index.
    pub fn connect(&mut self, token: Option<SessionToken>) -> usize {
        let transport: MemoryTransport = self.hub.connect().unwrap();
        let client = NetClient::new(Box::new(transport), &registry(), build(), token).unwrap();
        let peer = Peer::new(
            NetRole::Client,
            NetDriver::Client(Box::new(client)),
            World::new(),
        );
        self.clients.push(Some(peer));
        self.clients.len() - 1
    }

    /// Client `i`.
    pub fn client(&self, i: usize) -> &Peer {
        self.clients[i].as_ref().expect("client dropped")
    }

    /// Client `i`, mutable.
    pub fn client_mut(&mut self, i: usize) -> &mut Peer {
        self.clients[i].as_mut().expect("client dropped")
    }

    /// Drops client `i` without leaving (its transport closes).
    pub fn drop_client(&mut self, i: usize) {
        self.clients[i] = None;
    }

    /// Runs `ticks` ticks: the server first, then every client, counting watched signals.
    pub fn run(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.server.step(&self.jobs);
            count(&mut self.seen, 0, &self.server.world);
            for (i, client) in self.clients.iter_mut().enumerate() {
                if let Some(client) = client {
                    client.step(&self.jobs);
                    count(&mut self.seen, i + 1, &client.world);
                }
            }
        }
    }

    /// How many `signal`s were raised on `peer` (0: the server, i + 1: client i).
    pub fn seen(&self, peer: usize, signal: &str) -> usize {
        self.seen
            .iter()
            .filter(|((p, s), _)| *p == peer && *s == signal)
            .map(|(_, n)| *n)
            .sum()
    }
}

fn count(
    seen: &mut std::collections::BTreeMap<(usize, &'static str), usize>,
    peer: usize,
    world: &World,
) {
    for name in WATCHED {
        *seen.entry((peer, name)).or_default() += world.pending_signal_count(name);
    }
}

/// A server world: one entity per player (owned by players 0 and 1) and one unowned, all with
/// `Health`. Returns the world and the entities in that order.
pub fn server_world() -> (World, [EntityId; 3]) {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(11);
    let mut spawn = |world: &mut World, owner: Option<u16>, hp: u32| {
        let e = world.spawn(&mut ids).unwrap();
        world.insert(e, Health { hp, local: 9 }).unwrap();
        if let Some(player) = owner {
            world.insert(e, NetOwner { player }).unwrap();
        }
        e
    };
    let a = spawn(&mut world, Some(0), 10);
    let b = spawn(&mut world, Some(1), 20);
    let c = spawn(&mut world, None, 30);
    (world, [a, b, c])
}
