//! Agent D's fixtures (22.2d): a server and clients over `concordia_net::memory`, ticked by hand,
//! with a replicated `Health` component and the engine's `Transform` for positions.
#![allow(dead_code, missing_docs)]

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Quat, Vec3};
use concordia_core::time::{Tick, TickRate};
use concordia_net::memory::MemoryHub;
use concordia_net::session::{BuildIdentity, PlayerId, ServerSecret};
use concordia_net_engine::driver::{NetClient, NetServer, connection_of};
use concordia_net_engine::{NetOwner, NetRole, NetSection};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_replication::{ConnectionId, NetId};
use concordia_scene::builtin::Transform;
use concordia_terra::{ReplicatedComponents, SimClock, World};
use serde::{Deserialize, Serialize};

/// A replicated test component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(category = "Test")]
pub struct Health {
    /// Hit points.
    #[reflect(replicated)]
    pub hp: u32,
}

/// The registry every side shares: built-ins, the net types and `Health`.
pub fn registry() -> TypeRegistry {
    let mut r = TypeRegistry::default();
    concordia_scene::builtin::register(&mut r).unwrap();
    concordia_net_engine::register_types(&mut r).unwrap();
    concordia_terra::register_component::<Health>(&mut r).unwrap();
    r
}

/// The build identity both sides present.
pub fn build() -> BuildIdentity {
    BuildIdentity::new(
        "test",
        concordia_net_engine::config::PROTOCOL,
        &[("t", "0")],
    )
    .unwrap()
}

/// A server section with the given relevance radius and dormancy.
pub fn section(radius: f32, dormant_after_ticks: u32) -> NetSection {
    NetSection {
        role: NetRole::Server,
        bind: "127.0.0.1:7777".into(),
        relevance_radius: radius,
        dormant_after_ticks,
        checkpoint_every: 0,
        ..NetSection::default()
    }
}

/// A transform at `at`.
pub fn transform(at: [f32; 3]) -> Transform {
    Transform {
        translation: Vec3::from_array(at),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    }
}

/// One client and its world.
pub struct Client {
    pub driver: NetClient,
    pub world: World,
}

impl Client {
    /// The client's player number (after joining).
    pub fn player(&self) -> PlayerId {
        self.driver.player().expect("joined")
    }

    /// The local entity linked to `net`, if the client has it.
    pub fn entity(&self, net: NetId) -> Option<EntityId> {
        self.driver.map().entity(net)
    }

    /// The client's `Health` for `net`, if it has the entity.
    pub fn health(&self, net: NetId) -> Option<u32> {
        self.entity(net)
            .and_then(|e| self.world.get::<Health>(e))
            .map(|h| h.hp)
    }
}

/// A server world and its clients, ticked by hand.
pub struct Session {
    pub server: NetServer,
    pub world: World,
    pub clients: Vec<Client>,
    ids: DeterministicIdGen,
}

impl Session {
    /// A server for `section` with `clients` joined clients.
    pub fn new(section: NetSection, clients: usize) -> Self {
        Self::in_scene(section, &registry(), &World::new(), clients, |_| {})
    }

    /// As [`Session::new`], every side having loaded `scene`, with the types of `registry`;
    /// `change` then edits the server's world before anyone joins.
    pub fn in_scene(
        section: NetSection,
        registry: &TypeRegistry,
        scene: &World,
        clients: usize,
        change: impl FnOnce(&mut World),
    ) -> Self {
        let (mut hub, transport) =
            MemoryHub::new(concordia_net_engine::config::channels().unwrap());
        let server = NetServer::new(
            Box::new(transport),
            section,
            registry,
            ServerSecret::from_seed(7),
            build(),
            TickRate::HZ_60,
        )
        .unwrap();
        let mut world = server_world_from(scene.clone());
        change(&mut world);
        server.prepare(&mut world);
        let clients = (0..clients)
            .map(|_| {
                let transport = hub.connect().unwrap();
                let driver = NetClient::new(Box::new(transport), registry, build(), None).unwrap();
                let mut world = scene.clone();
                driver.prepare(&mut world);
                Client { driver, world }
            })
            .collect();
        let mut session = Self {
            server,
            world,
            clients,
            ids: DeterministicIdGen::new(11),
        };
        for _ in 0..20 {
            if session.clients.iter().all(|c| c.driver.player().is_some()) {
                break;
            }
            session.tick();
        }
        assert!(
            session.clients.iter().all(|c| c.driver.player().is_some()),
            "every client joined"
        );
        session
    }

    /// One tick: receive everywhere, advance the server clock, send everywhere.
    pub fn tick(&mut self) {
        self.server.receive(&mut self.world).unwrap();
        for c in &mut self.clients {
            c.driver.receive(&mut c.world).unwrap();
        }
        if let Some(clock) = self.world.resource_mut::<SimClock>() {
            clock.tick = Tick(clock.tick.0 + 1);
        }
        self.server.send(&mut self.world).unwrap();
        for c in &mut self.clients {
            c.driver.send(&mut c.world).unwrap();
        }
    }

    /// `n` ticks.
    pub fn ticks(&mut self, n: usize) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// The server's tick.
    pub fn now(&self) -> u64 {
        concordia_net_engine::driver::world_tick(&self.world)
    }

    /// Spawns an entity with a transform at `at` and `Health { hp }` on the server.
    pub fn spawn(&mut self, at: [f32; 3], hp: u32) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        self.world.insert(id, transform(at)).unwrap();
        self.world.insert(id, Health { hp }).unwrap();
        id
    }

    /// Spawns an entity with only a transform (nothing replicated).
    pub fn spawn_unreplicated(&mut self, at: [f32; 3]) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        self.world.insert(id, transform(at)).unwrap();
        id
    }

    /// Spawns `player`'s character at `at`.
    pub fn spawn_player(&mut self, player: PlayerId, at: [f32; 3]) -> EntityId {
        let id = self.spawn(at, 100);
        self.world
            .insert(id, NetOwner { player: player.0 })
            .unwrap();
        id
    }

    /// Moves `entity` to `at`.
    pub fn move_to(&mut self, entity: EntityId, at: [f32; 3]) {
        self.world.insert(entity, transform(at)).unwrap();
    }

    /// Sets `entity`'s hit points.
    pub fn set_hp(&mut self, entity: EntityId, hp: u32) {
        self.world.insert(entity, Health { hp }).unwrap();
    }

    /// `entity`'s network id on the server.
    pub fn net(&self, entity: EntityId) -> NetId {
        self.server.map().net(entity).expect("a network id")
    }

    /// Client `i`'s replication connection.
    pub fn connection(&self, i: usize) -> ConnectionId {
        connection_of(self.clients[i].player())
    }
}

/// A server world with a clock and the replicated-components resource the module inserts.
pub fn server_world() -> World {
    server_world_from(World::new())
}

fn server_world_from(mut world: World) -> World {
    world.insert_resource(SimClock::new(TickRate::HZ_60));
    let table = concordia_net_engine::bridge::PropertyTable::build(&registry()).unwrap();
    world.insert_resource(ReplicatedComponents(
        table.component_names().map(str::to_owned).collect(),
    ));
    world
}
