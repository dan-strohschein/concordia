//! 22.2b: RPCs. Server RPCs are validated (type, channel, ownership, arguments, hook) and run
//! under `player:<n>`; client and multicast RPCs reach their audience; the call wire format
//! refuses malformed bytes. The session tests run a server and clients over memory.

use std::num::NonZeroUsize;

use bytes::Bytes;
use concordia_command::{Actor, PlayLog};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_net::memory::MemoryHub;
use concordia_net::session::{BuildIdentity, PlayerId, ServerSecret};
use concordia_net_engine::driver::{NetClient, NetServer};
use concordia_net_engine::rpc::{
    Audience, MAX_RPC_ARGS, MAX_RPC_NAME, MAX_WAITING_RPCS, RPC_WIRE_VERSION, RaisedRpc, RpcCall,
    RpcLog, RpcLogEntry, RpcOutcome, RpcPlays, RpcRegistry, RpcWorld, WaitingRpcs, caller,
    client_deliver, client_outgoing, decode_call, encode_call, prepare, server_dispatch,
    server_outgoing,
};
use concordia_net_engine::{NetMap, NetOwner, NetReplicated, NetRole, NetSection};
use concordia_reflect::{DynamicValue, Reflect, RpcKind, TypeRegistry};
use concordia_replication::NetId;
use concordia_scene::builtin::Transform;
use concordia_terra::{Schedule, SimLoop, World};
use serde::{Deserialize, Serialize};

/// A server RPC: fire with some power (the hook allows at most 10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server))]
pub struct Fire {
    /// How hard.
    pub power: u32,
}

/// Another server RPC, named to sort before `Fire`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(server))]
pub struct Aim {
    /// Where.
    pub angle: u32,
}

/// A multicast RPC that may drop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(multicast, unreliable))]
pub struct Boom {
    /// Blast size.
    pub size: f32,
}

/// A client RPC (to the owner).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(rpc(client))]
pub struct Ping {
    /// A number to echo.
    pub n: u32,
}

/// A plain signal, not an RPC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal)]
pub struct Local {
    /// Anything.
    pub n: u32,
}

fn registry() -> TypeRegistry {
    let mut reg = TypeRegistry::new();
    concordia_net_engine::register_types(&mut reg).unwrap();
    concordia_terra::register_component::<Fire>(&mut reg).unwrap();
    concordia_terra::register_component::<Aim>(&mut reg).unwrap();
    concordia_terra::register_component::<Boom>(&mut reg).unwrap();
    concordia_terra::register_component::<Ping>(&mut reg).unwrap();
    concordia_terra::register_component::<Local>(&mut reg).unwrap();
    concordia_terra::register_component::<Transform>(&mut reg).unwrap();
    reg
}

fn rpcs() -> RpcRegistry {
    let mut rpcs = RpcRegistry::from_registry(&registry()).unwrap();
    rpcs.validate_typed::<Fire>(|_, _, _, fire| match fire.power {
        0..=10 => Ok(()),
        p => Err(format!("power {p} is over 10")),
    })
    .unwrap();
    rpcs
}

fn jobs() -> JobSystem {
    JobSystem::new(NonZeroUsize::new(1).unwrap()).unwrap()
}

fn args<T: Reflect + Serialize>(value: &T) -> Bytes {
    Bytes::from(concordia_reflect::wire::encode(value, T::type_info()).unwrap())
}

fn fire_call(target: u32, power: u32) -> RpcCall {
    RpcCall {
        rpc: "Fire".into(),
        target: NetId(target),
        args: args(&Fire { power }),
        reliable: true,
    }
}

/// One world (server or client side) with a loop and a single mapped entity.
struct Side {
    world: World,
    sim: SimLoop,
    map: NetMap,
    entity: EntityId,
}

impl Side {
    /// A world whose entity has `NetId(7)`, owned by `owner` (if any), prepared for `role`.
    fn new(role: NetRole, owner: Option<u16>, seed: u64) -> Self {
        let mut world = World::new();
        let mut ids = DeterministicIdGen::new(seed);
        let entity = world.spawn(&mut ids).unwrap();
        if let Some(player) = owner {
            world.insert(entity, NetOwner { player }).unwrap();
        }
        let mut map = NetMap::default();
        map.insert(NetId(7), entity);
        prepare(&mut world, &rpcs(), role);
        let sim = SimLoop::new(TickRate::HZ_60, Schedule::new(), &mut world).unwrap();
        Self {
            world,
            sim,
            map,
            entity,
        }
    }

    fn step(&mut self) {
        self.sim.step(&mut self.world, &jobs(), 1);
    }

    fn tick(&self) -> u64 {
        concordia_net_engine::driver::world_tick(&self.world)
    }

    fn log(&self) -> Vec<RpcLogEntry> {
        self.world
            .resource::<RpcLog>()
            .map(|l| l.entries().cloned().collect())
            .unwrap_or_default()
    }
}

fn hash(world: &World) -> String {
    world.state_hash().unwrap().to_string()
}

// ---- the session over memory ----

/// A client and its world.
struct Peer {
    driver: NetClient,
    world: World,
    sim: SimLoop,
}

/// A server and clients over `concordia_net::memory`, ticking in lockstep.
struct Session {
    _hub: MemoryHub,
    server: NetServer,
    world: World,
    sim: SimLoop,
    peers: Vec<Peer>,
    ids: DeterministicIdGen,
}

fn build() -> BuildIdentity {
    BuildIdentity::new("concordia-test", 1, &[("code", "rpc-v1")]).unwrap()
}

impl Session {
    /// A server and `clients` clients, ticked until every client has joined.
    fn start(clients: usize) -> Self {
        let mut session = Self::open(clients, &World::new());
        for _ in 0..30 {
            if session.peers.iter().all(|p| p.driver.player().is_some()) {
                return session;
            }
            session.tick();
        }
        panic!("not every client joined within 30 ticks");
    }

    /// A server and `clients` clients that all loaded `scene`, before the first tick.
    fn open(clients: usize, scene: &World) -> Self {
        let reg = registry();
        let channels = concordia_net_engine::config::channels().unwrap();
        let (mut hub, transport) = MemoryHub::new(channels);
        let section = NetSection {
            role: NetRole::Server,
            ..NetSection::default()
        };
        let server = NetServer::new(
            Box::new(transport),
            section,
            &reg,
            ServerSecret::from_seed(7),
            build(),
            TickRate::HZ_60,
        )
        .unwrap();
        let mut world = scene.clone();
        server.prepare(&mut world);
        let sim = SimLoop::new(TickRate::HZ_60, Schedule::new(), &mut world).unwrap();
        let peers = (0..clients)
            .map(|_| {
                let driver =
                    NetClient::new(Box::new(hub.connect().unwrap()), &reg, build(), None).unwrap();
                let mut world = scene.clone();
                driver.prepare(&mut world);
                let sim = SimLoop::new(TickRate::HZ_60, Schedule::new(), &mut world).unwrap();
                Peer { driver, world, sim }
            })
            .collect();
        Self {
            _hub: hub,
            server,
            world,
            sim,
            peers,
            ids: DeterministicIdGen::new(99),
        }
    }

    /// The server RPCs the server saw so far, by name, with their outcomes.
    fn heard(&self) -> Vec<(String, RpcOutcome)> {
        let log = self.world.resource::<RpcLog>();
        log.into_iter()
            .flat_map(|l| l.entries())
            .map(|e| (e.rpc.clone(), e.outcome.clone()))
            .collect()
    }

    /// One tick: the server, then every client, each receive → step → send.
    fn tick(&mut self) {
        let jobs = jobs();
        self.server.receive(&mut self.world).unwrap();
        self.sim.step(&mut self.world, &jobs, 1);
        self.server.send(&mut self.world).unwrap();
        for peer in &mut self.peers {
            peer.driver.receive(&mut peer.world).unwrap();
            peer.sim.step(&mut peer.world, &jobs, 1);
            peer.driver.send(&mut peer.world).unwrap();
        }
    }

    fn player(&self, peer: usize) -> PlayerId {
        self.peers[peer].driver.player().unwrap()
    }

    /// Spawns a server entity owned by `peer`'s player at `x`; returns it.
    fn spawn_owned(&mut self, peer: usize, x: f32) -> EntityId {
        let player = self.player(peer).0;
        let e = self.world.spawn(&mut self.ids).unwrap();
        self.world.insert(e, NetOwner { player }).unwrap();
        self.world
            .insert(
                e,
                Transform {
                    translation: [x, 0.0, 0.0].into(),
                    ..Transform::default()
                },
            )
            .unwrap();
        e
    }

    /// The server entity's network id (assigned at the server's tick end).
    fn net(&self, server_entity: EntityId) -> NetId {
        self.server.map().net(server_entity).expect("assigned")
    }

    /// `peer`'s local copy of the server entity, if replicated to it.
    fn local(&self, peer: usize, server_entity: EntityId) -> Option<EntityId> {
        let net = self.server.map().net(server_entity)?;
        self.peers[peer].driver.map().entity(net)
    }

    /// Ticks until `peer` has a copy of `server_entity`.
    fn replicate_to(&mut self, peer: usize, server_entity: EntityId) -> EntityId {
        for _ in 0..30 {
            if let Some(local) = self.local(peer, server_entity) {
                return local;
            }
            self.tick();
        }
        panic!("entity never replicated to client {peer}");
    }
}

// ---- the plan's tests ----

#[test]
fn a_server_rpc_runs_as_the_calling_players_commands() {
    let mut s = Session::start(1);
    let player = s.player(0);
    let ship = s.spawn_owned(0, 0.0);
    let local = s.replicate_to(0, ship);
    let mut plays = RpcPlays::default();
    plays.0.set_recording(true);
    s.world.insert_resource(plays);

    s.peers[0].world.signal(local, Fire { power: 4 });
    // Tick 1: the client withholds and sends it; tick 2: the server dispatches and delivers.
    s.tick();
    assert!(
        s.peers[0].world.signals::<Fire>().is_empty(),
        "a server RPC never takes effect on the client"
    );
    let mut delivered = false;
    for _ in 0..5 {
        s.tick();
        if !s.world.signals::<Fire>().is_empty() {
            delivered = true;
            break;
        }
    }
    assert!(delivered, "the server never delivered the RPC");
    assert_eq!(s.world.signals::<Fire>(), &[(ship, Fire { power: 4 })]);

    let actor = Actor::player(u32::from(player.0));
    let tick = concordia_net_engine::driver::world_tick(&s.world) - 1;
    assert_eq!(caller(&s.world, tick, "Fire", ship), Some(actor.clone()));
    let log: Vec<_> = s
        .world
        .resource::<RpcLog>()
        .unwrap()
        .entries()
        .cloned()
        .collect();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].actor, actor);
    assert_eq!(log[0].outcome, RpcOutcome::Ok);
    assert_eq!(log[0].target, s.net(ship));
    assert_eq!(log[0].tick, tick);
    let plays = &s.world.resource::<RpcPlays>().unwrap().0;
    let entry = &plays.entries()[0];
    assert_eq!(
        entry.stamp.actor, actor,
        "the play command runs as player:<n>"
    );
    assert_eq!(entry.stamp.seq, log[0].seq.unwrap());
    assert_eq!(entry.op.target, ship);
}

#[test]
fn an_rpc_failing_validation_changes_nothing_and_is_logged() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    let before = hash(&server.world);
    let err = server_dispatch(
        &mut server.world,
        &rpcs,
        PlayerId(2),
        &fire_call(7, 50),
        &server.map,
    )
    .unwrap_err();
    assert!(err.to_string().contains("power 50 is over 10"), "{err}");
    assert_eq!(hash(&server.world), before, "a refused RPC raises nothing");
    assert_eq!(server.world.pending_signal_count("Fire"), 0);

    let log = server.log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].actor, Actor::player(2));
    assert_eq!(log[0].seq, None);
    assert!(
        matches!(&log[0].outcome, RpcOutcome::Refused(why) if why.contains("failed validation")),
        "{log:?}"
    );
    server.step();
    assert!(server.world.signals::<Fire>().is_empty());

    // The same call within bounds goes through and changes the world.
    server_dispatch(
        &mut server.world,
        &rpcs,
        PlayerId(2),
        &fire_call(7, 10),
        &server.map,
    )
    .unwrap();
    assert_eq!(server.world.pending_signal_count("Fire"), 1);
}

#[test]
fn a_client_cannot_call_another_players_owned_entity() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    let before = hash(&server.world);
    let err = server_dispatch(
        &mut server.world,
        &rpcs,
        PlayerId(3),
        &fire_call(7, 1),
        &server.map,
    )
    .unwrap_err();
    assert!(err.to_string().contains("does not own"), "{err}");
    assert_eq!(hash(&server.world), before);
    let log = server.log();
    assert_eq!(log[0].actor, Actor::player(3));
    assert!(matches!(log[0].outcome, RpcOutcome::Refused(_)));
    server.step();
    assert!(server.world.signals::<Fire>().is_empty());

    // An entity nobody owns can't be called either.
    let mut unowned = Side::new(NetRole::Server, None, 2);
    assert!(
        server_dispatch(
            &mut unowned.world,
            &rpcs,
            PlayerId(2),
            &fire_call(7, 1),
            &unowned.map
        )
        .is_err()
    );
}

#[test]
fn multicast_reaches_every_relevant_client() {
    let mut s = Session::start(3);
    let blast = s.spawn_owned(0, 0.0);
    let near = s.spawn_owned(1, 5.0);
    let far = s.spawn_owned(2, 1000.0);
    let at_owner = s.replicate_to(0, blast);
    let at_near = s.replicate_to(1, blast);
    s.replicate_to(1, near);
    s.replicate_to(2, far);
    assert_eq!(
        s.local(2, blast),
        None,
        "the blast is out of client 2's range"
    );

    s.world.signal(blast, Boom { size: 3.0 });
    s.tick();
    assert_eq!(
        s.world.signals::<Boom>(),
        &[(blast, Boom { size: 3.0 })],
        "a multicast still delivers on the server"
    );
    assert_eq!(
        s.peers[0].world.signals::<Boom>(),
        &[(at_owner, Boom { size: 3.0 })]
    );
    assert_eq!(
        s.peers[1].world.signals::<Boom>(),
        &[(at_near, Boom { size: 3.0 })]
    );
    assert!(s.peers[2].world.signals::<Boom>().is_empty());

    // Sent once: the next tick carries nothing more.
    s.tick();
    for peer in &s.peers {
        assert!(peer.world.signals::<Boom>().is_empty());
    }
}

// ---- dispatch refusals ----

#[test]
fn server_dispatch_refuses_each_bad_call_and_logs_why() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    let before = hash(&server.world);
    let ping = RpcCall {
        rpc: "Ping".into(),
        target: NetId(7),
        args: args(&Ping { n: 1 }),
        reliable: true,
    };
    let cases = [
        (
            RpcCall {
                rpc: "Nope".into(),
                ..fire_call(7, 1)
            },
            "not an rpc type",
        ),
        (
            RpcCall {
                rpc: "Local".into(),
                args: args(&Local { n: 1 }),
                ..fire_call(7, 1)
            },
            "not an rpc type",
        ),
        (ping, "Client rpc"),
        (
            RpcCall {
                reliable: false,
                ..fire_call(7, 1)
            },
            "unreliable channel",
        ),
        (fire_call(8, 1), "not a mapped entity"),
        (
            RpcCall {
                args: Bytes::from_static(&[1, 2]),
                ..fire_call(7, 1)
            },
            "arguments are invalid",
        ),
        (
            RpcCall {
                args: {
                    let mut b = args(&Fire { power: 1 }).to_vec();
                    b.push(0);
                    Bytes::from(b)
                },
                ..fire_call(7, 1)
            },
            "arguments are invalid",
        ),
    ];
    for (call, why) in &cases {
        let err =
            server_dispatch(&mut server.world, &rpcs, PlayerId(2), call, &server.map).unwrap_err();
        assert!(err.to_string().contains(why), "{call:?}: {err}");
    }
    assert_eq!(hash(&server.world), before);
    let log = server.log();
    assert_eq!(log.len(), cases.len());
    assert!(
        log.iter()
            .all(|e| matches!(e.outcome, RpcOutcome::Refused(_)))
    );
}

#[test]
fn a_despawned_target_is_refused() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    server.world.despawn(server.entity).unwrap();
    let err = server_dispatch(
        &mut server.world,
        &rpcs,
        PlayerId(2),
        &fire_call(7, 1),
        &server.map,
    )
    .unwrap_err();
    assert!(err.to_string().contains("not a mapped entity"), "{err}");
}

#[test]
fn calls_dispatch_in_arrival_order_and_callers_are_per_tick() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    for power in [3, 1, 2] {
        server_dispatch(
            &mut server.world,
            &rpcs,
            PlayerId(2),
            &fire_call(7, power),
            &server.map,
        )
        .unwrap();
    }
    let tick = server.tick();
    server.step();
    let powers: Vec<u32> = server
        .world
        .signals::<Fire>()
        .iter()
        .map(|(_, f)| f.power)
        .collect();
    assert_eq!(powers, [3, 1, 2]);
    let seqs: Vec<_> = server.log().iter().map(|e| e.seq).collect();
    assert_eq!(seqs, [Some(0), Some(1), Some(2)]);
    assert_eq!(
        caller(&server.world, tick, "Fire", server.entity),
        Some(Actor::player(2))
    );
    assert_eq!(caller(&server.world, tick + 1, "Fire", server.entity), None);

    // A signal the server raises itself has no caller.
    server.world.signal(server.entity, Fire { power: 9 });
    let next = server.tick();
    server.step();
    assert_eq!(caller(&server.world, next, "Fire", server.entity), None);
}

#[test]
fn recorded_server_rpcs_replay_with_their_player() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    let mut plays = RpcPlays::default();
    plays.0.set_recording(true);
    server.world.insert_resource(plays);
    server_dispatch(
        &mut server.world,
        &rpcs,
        PlayerId(2),
        &fire_call(7, 5),
        &server.map,
    )
    .unwrap();
    let entries = server
        .world
        .resource::<RpcPlays>()
        .unwrap()
        .0
        .entries()
        .to_vec();
    assert_eq!(entries.len(), 1);

    let mut replay = Side::new(NetRole::Server, Some(2), 1);
    assert_eq!(replay.entity, server.entity, "same seed, same ids");
    PlayLog::replay(
        &entries,
        &mut RpcWorld {
            world: &mut replay.world,
            rpcs: &rpcs,
        },
    )
    .unwrap();
    replay.step();
    assert_eq!(
        replay.world.signals::<Fire>(),
        &[(replay.entity, Fire { power: 5 })]
    );
    assert_eq!(
        caller(&replay.world, entries[0].stamp.tick, "Fire", replay.entity),
        Some(Actor::player(2))
    );
}

// ---- outgoing and delivery ----

#[test]
fn client_server_rpcs_are_withheld_locally_and_sent_once() {
    let rpcs = rpcs();
    let mut client = Side::new(NetRole::Client, Some(2), 1);
    let unmapped = client
        .world
        .spawn(&mut DeterministicIdGen::new(50))
        .unwrap();
    client.world.signal(client.entity, Fire { power: 1 });
    client.world.signal(unmapped, Fire { power: 2 });
    client.world.signal(client.entity, Local { n: 1 });
    client.step();
    assert!(client.world.signals::<Fire>().is_empty(), "withheld");
    assert_eq!(
        client.world.signals::<Local>().len(),
        1,
        "other signals deliver"
    );
    client.world.signal(client.entity, Fire { power: 3 });

    let calls = client_outgoing(&mut client.world, &rpcs, &client.map).unwrap();
    assert_eq!(
        calls,
        [fire_call(7, 1), fire_call(7, 3)],
        "unmapped target dropped"
    );
    assert!(
        client_outgoing(&mut client.world, &rpcs, &client.map)
            .unwrap()
            .is_empty()
    );
    client.step();
    assert!(client.world.signals::<Fire>().is_empty());
}

#[test]
fn server_client_and_multicast_rpcs_go_out_with_their_audience() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    server.world.signal(server.entity, Ping { n: 4 });
    server.world.signal(server.entity, Boom { size: 1.0 });
    server.world.signal(server.entity, Fire { power: 1 });
    server.step();
    assert_eq!(
        server.world.signals::<Ping>().len(),
        1,
        "still delivered locally"
    );
    assert_eq!(server.world.signals::<Boom>().len(), 1);

    let out = server_outgoing(&mut server.world, &rpcs, &server.map).unwrap();
    let mut got: Vec<(String, Audience, bool)> = out
        .iter()
        .map(|(c, a)| (c.rpc.clone(), *a, c.reliable))
        .collect();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        got,
        [
            ("Boom".to_owned(), Audience::Relevant, false),
            ("Ping".to_owned(), Audience::Owner, true),
        ],
        "server RPCs raised on the server are not sent"
    );
    assert!(out.iter().all(|(c, _)| c.target == NetId(7)));
    assert!(
        server_outgoing(&mut server.world, &rpcs, &server.map)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn client_deliver_raises_client_rpcs_and_refuses_the_rest() {
    let rpcs = rpcs();
    let mut client = Side::new(NetRole::Client, Some(2), 1);
    let ping = RpcCall {
        rpc: "Ping".into(),
        target: NetId(7),
        args: args(&Ping { n: 9 }),
        reliable: true,
    };
    client_deliver(&mut client.world, &rpcs, &ping, &client.map).unwrap();
    for bad in [
        fire_call(7, 1),
        RpcCall {
            target: NetId(99),
            ..ping.clone()
        },
        RpcCall {
            args: Bytes::from_static(&[0xff]),
            ..ping.clone()
        },
    ] {
        assert!(client_deliver(&mut client.world, &rpcs, &bad, &client.map).is_err());
    }
    client.step();
    assert_eq!(
        client.world.signals::<Ping>(),
        &[(client.entity, Ping { n: 9 })]
    );
}

// ---- registry ----

fn allow(_: &World, _: &Actor, _: EntityId, _: &DynamicValue) -> Result<(), String> {
    Ok(())
}

#[test]
fn the_registry_collects_rpc_types_and_checks_hooks() {
    let rpcs = RpcRegistry::from_registry(&registry()).unwrap();
    let names: Vec<_> = rpcs.iter().map(|e| e.name()).collect();
    assert_eq!(
        names,
        ["Aim", "Boom", "Fire", "Ping", "StartAction"],
        "plain signals are not rpcs"
    );
    assert_eq!(rpcs.of_kind(RpcKind::Server).count(), 3);
    assert!(!rpcs.get("Boom").unwrap().rpc().reliable);

    let mut rpcs = rpcs;
    assert!(rpcs.validate_with("Nope", allow).is_err());
    let err = rpcs.validate_with("Boom", allow).unwrap_err();
    assert!(err.to_string().contains("only server rpcs"), "{err}");
    assert!(rpcs.hook("Fire").is_none());
    rpcs.validate_with("Fire", allow).unwrap();
    assert!(rpcs.hook("Fire").is_some());
}

#[test]
fn the_rpc_log_is_bounded() {
    let mut log = RpcLog::with_capacity(NonZeroUsize::new(2).unwrap());
    for n in 0..3 {
        log.push(RpcLogEntry {
            tick: n,
            actor: Actor::player(1),
            rpc: "Fire".into(),
            target: NetId(0),
            seq: Some(n),
            outcome: RpcOutcome::Ok,
        });
    }
    assert_eq!(log.len(), 2);
    assert_eq!(log.dropped(), 1);
    let ticks: Vec<_> = log.entries().map(|e| e.tick).collect();
    assert_eq!(ticks, [1, 2], "the oldest drops first");
}

// ---- wire format ----

#[test]
fn calls_round_trip_on_the_wire() {
    for call in [
        fire_call(7, 3),
        RpcCall {
            rpc: "Boom".into(),
            target: NetId(u32::MAX),
            args: args(&Boom { size: -2.5 }),
            reliable: false,
        },
        RpcCall {
            rpc: "x".repeat(MAX_RPC_NAME),
            target: NetId(0),
            args: Bytes::from(vec![7u8; MAX_RPC_ARGS]),
            reliable: true,
        },
        RpcCall {
            rpc: "Empty".into(),
            target: NetId(300),
            args: Bytes::new(),
            reliable: true,
        },
    ] {
        let bytes = encode_call(&call).unwrap();
        assert_eq!(bytes[0], RPC_WIRE_VERSION);
        assert_eq!(decode_call(&bytes).unwrap(), call);
    }
}

#[test]
fn decoding_refuses_truncated_trailing_and_unknown_bytes() {
    let bytes = encode_call(&fire_call(300, 3)).unwrap().to_vec();
    for len in 0..bytes.len() {
        assert!(decode_call(&bytes[..len]).is_err(), "prefix of {len} bytes");
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(decode_call(&trailing).is_err(), "trailing byte");
    for version in [0, RPC_WIRE_VERSION + 1, 0xff] {
        let mut b = bytes.clone();
        b[0] = version;
        let err = decode_call(&b).unwrap_err();
        assert!(err.to_string().contains("version"), "{err}");
    }
    let mut flags = bytes.clone();
    flags[1] = 0b10;
    assert!(decode_call(&flags).is_err(), "unknown flag bit");
}

/// Hand-built call bytes: version, flags, then raw varint-prefixed fields.
fn raw(name: &[u8], target: u64, args: &[u8]) -> Vec<u8> {
    let mut w = concordia_net_wire::BitWriter::new();
    w.write_bytes(&[RPC_WIRE_VERSION, 1]);
    w.write_varint(name.len() as u64);
    w.write_bytes(name);
    w.write_varint(target);
    w.write_varint(args.len() as u64);
    w.write_bytes(args);
    w.finish()
}

#[test]
fn decoding_checks_every_field() {
    assert!(decode_call(&raw(b"Fire", 7, &[1, 0, 0, 0])).is_ok());
    assert!(decode_call(&raw(b"", 7, &[])).is_err(), "empty name");
    assert!(
        decode_call(&raw(&vec![b'a'; MAX_RPC_NAME + 1], 7, &[])).is_err(),
        "over-long name"
    );
    assert!(
        decode_call(&raw(&[0xff, 0xfe], 7, &[])).is_err(),
        "not UTF-8"
    );
    assert!(
        decode_call(&raw(b"Fire", u64::from(u32::MAX) + 1, &[])).is_err(),
        "target over u32"
    );
    assert!(
        decode_call(&raw(b"Fire", 7, &vec![0; MAX_RPC_ARGS + 1])).is_err(),
        "over-large args"
    );
    // A length prefix far past the input must fail cleanly, not allocate or panic.
    let mut huge = vec![RPC_WIRE_VERSION, 0];
    huge.extend([0xff, 0xff, 0xff, 0xff, 0x0f]);
    assert!(decode_call(&huge).is_err());
}

#[test]
fn encoding_refuses_out_of_range_calls() {
    for call in [
        RpcCall {
            rpc: String::new(),
            ..fire_call(7, 1)
        },
        RpcCall {
            rpc: "a".repeat(MAX_RPC_NAME + 1),
            ..fire_call(7, 1)
        },
        RpcCall {
            args: Bytes::from(vec![0; MAX_RPC_ARGS + 1]),
            ..fire_call(7, 1)
        },
    ] {
        assert!(encode_call(&call).is_err(), "{}", call.rpc.len());
    }
}

// ---- order and the join (22.3-pre-c) ----

/// `names` as heard and accepted.
fn accepted(names: &[&str]) -> Vec<(String, RpcOutcome)> {
    let ok = |n: &&str| ((*n).to_owned(), RpcOutcome::Ok);
    names.iter().map(ok).collect()
}

#[test]
fn rpcs_of_two_types_arrive_in_the_order_raised() {
    let mut s = Session::start(1);
    let (hero, pet) = (s.spawn_owned(0, 0.0), s.spawn_owned(0, 1.0));
    let (hero, pet) = (s.replicate_to(0, hero), s.replicate_to(0, pet));
    let world = &mut s.peers[0].world;
    world.signal(pet, Fire { power: 1 });
    world.signal(hero, Aim { angle: 1 });
    world.signal(hero, Fire { power: 2 });
    world.signal(pet, Aim { angle: 2 });
    s.tick();
    s.tick();
    assert_eq!(s.heard(), accepted(&["Fire", "Aim", "Fire", "Aim"]));
}

#[test]
fn server_sent_rpcs_go_out_in_the_order_raised() {
    let rpcs = rpcs();
    let mut server = Side::new(NetRole::Server, Some(2), 1);
    server.world.signal(server.entity, Ping { n: 1 });
    server.world.signal(server.entity, Boom { size: 1.0 });
    server.world.signal(server.entity, Ping { n: 2 });
    server.step();
    let out = server_outgoing(&mut server.world, &rpcs, &server.map).unwrap();
    let names: Vec<&str> = out.iter().map(|(c, _)| c.rpc.as_str()).collect();
    assert_eq!(names, ["Ping", "Boom", "Ping"]);
}

/// A scene with a hero for player 0, which every side loads; its id.
fn hero_scene() -> (World, EntityId) {
    let mut scene = World::new();
    let hero = scene.spawn(&mut DeterministicIdGen::new(5)).unwrap();
    scene.insert(hero, Transform::default()).unwrap();
    scene.insert(hero, NetReplicated).unwrap();
    scene.insert(hero, NetOwner { player: 0 }).unwrap();
    (scene, hero)
}

#[test]
fn rpcs_raised_before_joining_arrive_after_it() {
    let (scene, hero) = hero_scene();
    let mut s = Session::open(1, &scene);
    let world = &mut s.peers[0].world;
    let unshared = world.spawn(&mut DeterministicIdGen::new(6)).unwrap();
    world.signal(hero, Fire { power: 1 });
    world.signal(unshared, Fire { power: 9 });
    world.signal(hero, Aim { angle: 1 });
    s.tick();
    assert!(s.peers[0].driver.player().is_none(), "not joined yet");
    assert_eq!(s.peers[0].driver.waiting_rpcs().len(), 3);
    assert!(s.heard().is_empty());
    s.peers[0].world.signal(hero, Fire { power: 2 });
    for _ in 0..10 {
        s.tick();
    }
    assert!(s.peers[0].driver.waiting_rpcs().is_empty());
    assert_eq!(
        s.heard(),
        accepted(&["Fire", "Aim", "Fire"]),
        "in order, once each, without the one the server has no entity for"
    );
}

#[test]
fn too_many_rpcs_before_joining_are_refused() {
    let (scene, hero) = hero_scene();
    let mut s = Session::open(1, &scene);
    let limit = MAX_WAITING_RPCS as u32;
    for power in 0..limit + 5 {
        s.peers[0].world.signal(hero, Fire { power });
    }
    s.tick();
    assert_eq!(s.peers[0].driver.waiting_rpcs().len(), MAX_WAITING_RPCS);
    let mut powers = Vec::new();
    for _ in 0..10 {
        s.tick();
        powers.extend(s.world.signals::<Fire>().iter().map(|(_, f)| f.power));
    }
    assert_eq!(
        powers,
        (0..limit).collect::<Vec<_>>(),
        "the oldest are kept"
    );

    let mut waiting = WaitingRpcs::default();
    let rpc = RaisedRpc {
        rpc: "Fire",
        kind: RpcKind::Server,
        target: hero,
        args: args(&Fire { power: 1 }),
        reliable: true,
    };
    for _ in 0..MAX_WAITING_RPCS {
        waiting.push(rpc.clone()).unwrap();
    }
    let refused = waiting.push(rpc).unwrap_err().to_string();
    assert!(refused.contains("Fire"), "{refused}");
}
