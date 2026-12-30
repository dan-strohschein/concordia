//! 22.2d: relevance in the engine. Distance relevance follows each player's view point, owners
//! always see their entities, still entities go dormant, and bandwidth is counted by entity and
//! property. A server and clients run in one process over memory.

#[path = "support/agent_d.rs"]
mod support;

use concordia_net_engine::NetMap;
use concordia_net_engine::relevance::{GridRelevance, NetViewer, viewer_of};
use concordia_net_engine::stats::NetStats;
use concordia_replication::snapshot::{
    EntityBytes, PacketBreakdown, PropertyBytes, RecordKind, Visibility,
};
use concordia_replication::{ConnectionId, NetId, PropertyId, Relevance, ReplicatedEntity};
use concordia_scene::builtin::Parent;
use concordia_terra::World;
use support::*;

fn explain(s: &Session, client: usize, net: NetId) -> Visibility {
    s.server
        .replicator()
        .explain(s.connection(client), net, s.server.relevance())
        .unwrap()
}

fn health_property(s: &Session) -> PropertyId {
    s.server
        .property_table()
        .properties()
        .iter()
        .find(|p| p.component.ends_with("Health") && p.field == "hp")
        .expect("Health.hp is replicated")
        .id
}

#[test]
fn distance_relevance_follows_the_player() {
    let mut s = Session::new(section(30.0, 0), 1);
    let player = s.clients[0].player();
    let hero = s.spawn_player(player, [0.0, 0.0, 0.0]);
    let goblin = s.spawn([50.0, 0.0, 0.0], 7);
    s.ticks(4);
    let (hero_net, goblin_net) = (s.net(hero), s.net(goblin));
    assert!(
        s.clients[0].entity(hero_net).is_some(),
        "the player's own entity"
    );
    assert_eq!(s.clients[0].health(goblin_net), None, "50 m is beyond 30 m");
    assert!(matches!(
        explain(&s, 0, goblin_net),
        Visibility::NotRelevant { distance, radius: Some(r) } if (distance - 50.0).abs() < 1e-3 && r == 30.0
    ));

    s.move_to(hero, [40.0, 0.0, 0.0]);
    s.ticks(4);
    assert_eq!(s.clients[0].health(goblin_net), Some(7), "10 m away now");
    assert_eq!(explain(&s, 0, goblin_net), Visibility::Sent);

    s.move_to(hero, [-40.0, 0.0, 0.0]);
    s.ticks(4);
    assert_eq!(
        s.clients[0].entity(goblin_net),
        None,
        "despawned on the client once the player walked away"
    );
    assert!(s.clients[0].entity(hero_net).is_some());
}

#[test]
fn each_player_sees_what_is_near_its_own_view_point() {
    let mut s = Session::new(section(20.0, 0), 2);
    let (p0, p1) = (s.clients[0].player(), s.clients[1].player());
    s.spawn_player(p0, [0.0, 0.0, 0.0]);
    s.spawn_player(p1, [500.0, 0.0, 0.0]);
    let near_p0 = s.spawn([5.0, 0.0, 0.0], 1);
    let near_p1 = s.spawn([505.0, 0.0, 0.0], 2);
    s.ticks(4);
    let (a, b) = (s.net(near_p0), s.net(near_p1));
    assert_eq!(s.clients[0].health(a), Some(1));
    assert_eq!(s.clients[0].health(b), None);
    assert_eq!(s.clients[1].health(a), None);
    assert_eq!(s.clients[1].health(b), Some(2));
}

#[test]
fn relevance_ignores_height_and_owners_always_see_their_entities() {
    let mut s = Session::new(section(30.0, 0), 1);
    let player = s.clients[0].player();
    s.spawn_player(player, [0.0, 0.0, 0.0]);
    let overhead = s.spawn([10.0, 200.0, 0.0], 3);
    let pet = s.spawn([900.0, 0.0, 0.0], 4);
    s.world
        .insert(pet, concordia_net_engine::NetOwner { player: player.0 })
        .unwrap();
    s.ticks(4);
    assert_eq!(
        s.clients[0].health(s.net(overhead)),
        Some(3),
        "200 m up but 10 m away on the ground plane"
    );
    assert_eq!(
        s.clients[0].health(s.net(pet)),
        Some(4),
        "owned, so relevant 900 m away"
    );
}

#[test]
fn a_net_viewer_marker_moves_the_view_point() {
    let mut s = Session::new(section(30.0, 0), 1);
    let player = s.clients[0].player();
    s.spawn_player(player, [0.0, 0.0, 0.0]);
    let camera = s.spawn_player(player, [300.0, 0.0, 0.0]);
    s.world.insert(camera, NetViewer).unwrap();
    let by_camera = s.spawn([310.0, 0.0, 0.0], 5);
    let by_hero = s.spawn([10.0, 0.0, 0.0], 6);
    s.ticks(4);
    assert_eq!(s.clients[0].health(s.net(by_camera)), Some(5));
    assert_eq!(
        s.clients[0].health(s.net(by_hero)),
        None,
        "the marked viewer wins over the other owned entity"
    );
}

#[test]
fn the_view_point_is_the_lowest_owned_entity_with_a_transform() {
    let mut world = World::new();
    let mut map = NetMap::default();
    let mut ids = concordia_core::id::DeterministicIdGen::new(3);
    let mut local = |world: &mut World, transform: bool| {
        let id = world.spawn(&mut ids).unwrap();
        if transform {
            world.insert(id, support::transform([0.0; 3])).unwrap();
        }
        id
    };
    let bare = local(&mut world, false);
    let placed = local(&mut world, true);
    map.insert(NetId(1), bare);
    map.insert(NetId(2), placed);
    let entity = |id: u32, at: [f32; 3], owner: Option<u32>| ReplicatedEntity {
        id: NetId(id),
        owner: owner.map(ConnectionId),
        position: at,
        archetype: String::new(),
        properties: Vec::new(),
    };
    let entities = [
        entity(1, [1.0, 0.0, 0.0], Some(4)),
        entity(2, [2.0, 0.0, 0.0], Some(4)),
    ];
    assert_eq!(
        viewer_of(&world, &map, &entities, ConnectionId(4)),
        Some([2.0, 0.0, 0.0]),
        "the entity without a transform is skipped"
    );
    assert_eq!(viewer_of(&world, &map, &entities, ConnectionId(5)), None);
    world.insert(bare, NetViewer).unwrap();
    assert_eq!(
        viewer_of(&world, &map, &entities, ConnectionId(4)),
        Some([1.0, 0.0, 0.0])
    );
}

#[test]
fn grid_relevance_measures_on_the_ground_and_validates_its_radius() {
    let rule = GridRelevance::new(20.0).unwrap();
    assert_eq!(rule.radius(), Some(20.0));
    assert_eq!(rule.distance([0.0, 0.0, 0.0], [3.0, 50.0, 4.0]), 5.0);
    let at = |position: [f32; 3], owner: Option<u32>| ReplicatedEntity {
        id: NetId(1),
        owner: owner.map(ConnectionId),
        position,
        archetype: String::new(),
        properties: Vec::new(),
    };
    let c = ConnectionId(1);
    assert!(rule.is_relevant(c, [0.0; 3], &at([20.0, 0.0, 0.0], None)));
    assert!(!rule.is_relevant(c, [0.0; 3], &at([20.1, 0.0, 0.0], None)));
    assert!(!rule.is_relevant(c, [0.0; 3], &at([f32::NAN, 0.0, 0.0], None)));
    assert!(rule.is_relevant(c, [0.0; 3], &at([1e6, 0.0, 0.0], Some(1))));
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(GridRelevance::new(bad).is_err(), "{bad}");
    }
    let from = GridRelevance::from_section(&section(45.0, 0)).unwrap();
    assert_eq!(from.radius_m(), 45.0);
}

#[test]
fn dormant_entities_cost_nothing() {
    let mut s = Session::new(section(1000.0, 5), 1);
    let player = s.clients[0].player();
    s.spawn_player(player, [0.0; 3]);
    let goblins: Vec<_> = (0..50).map(|i| s.spawn([i as f32, 0.0, 0.0], i)).collect();
    s.ticks(30);
    let nets: Vec<NetId> = goblins.iter().map(|g| s.net(*g)).collect();
    for (i, net) in nets.iter().enumerate() {
        assert_eq!(s.clients[0].health(*net), Some(i as u32));
        assert_eq!(explain(&s, 0, *net), Visibility::Dormant, "goblin {i}");
    }
    let conn = s.connection(0);
    let still = s.server.replicator().last_breakdown(conn).unwrap().unwrap();
    assert!(still.entities.is_empty(), "{still:?}");
    assert_eq!(
        still.total_bytes, still.overhead_bytes,
        "a header-only packet"
    );

    s.set_hp(goblins[3], 99);
    s.tick();
    let woke = s.server.replicator().last_breakdown(conn).unwrap().unwrap();
    let sent: Vec<_> = woke.entities.iter().map(|e| (e.id, e.kind)).collect();
    assert_eq!(
        sent,
        vec![(nets[3], RecordKind::Update)],
        "only the changed one"
    );
    assert_ne!(explain(&s, 0, nets[3]), Visibility::Dormant);
    s.ticks(2);
    assert_eq!(s.clients[0].health(nets[3]), Some(99));
    s.ticks(10);
    assert_eq!(explain(&s, 0, nets[3]), Visibility::Dormant, "asleep again");
}

#[test]
fn dormancy_off_still_sends_nothing_unchanged_but_never_reports_dormant() {
    let mut s = Session::new(section(1000.0, 0), 1);
    let player = s.clients[0].player();
    s.spawn_player(player, [0.0; 3]);
    let goblin = s.spawn([1.0, 0.0, 0.0], 1);
    s.ticks(20);
    let net = s.net(goblin);
    assert_eq!(explain(&s, 0, net), Visibility::Sent);
    let last = s
        .server
        .replicator()
        .last_breakdown(s.connection(0))
        .unwrap()
        .unwrap();
    assert!(last.entities.is_empty());
}

#[test]
fn a_dormant_entity_still_spawns_for_a_player_who_walks_up() {
    let mut s = Session::new(section(30.0, 3), 1);
    let player = s.clients[0].player();
    let hero = s.spawn_player(player, [0.0; 3]);
    let statue = s.spawn([100.0, 0.0, 0.0], 9);
    s.ticks(20);
    let net = s.net(statue);
    assert_eq!(s.clients[0].health(net), None);
    s.move_to(hero, [90.0, 0.0, 0.0]);
    s.ticks(4);
    assert_eq!(s.clients[0].health(net), Some(9));
}

#[test]
fn server_stats_count_bytes_by_entity_and_property() {
    let mut s = Session::new(section(100.0, 0), 1);
    let player = s.clients[0].player();
    s.spawn_player(player, [0.0; 3]);
    let goblin = s.spawn([1.0, 0.0, 0.0], 1);
    s.ticks(3);
    for hp in 2..6 {
        s.set_hp(goblin, hp);
        s.tick();
    }
    let net = s.net(goblin);
    let conn = s.connection(0);
    let stats = s.server.stats().connection(conn).expect("stats for player");
    assert_eq!(stats.tick, Some(s.now()));
    let total = &stats.total;
    assert!(total.packets >= 7, "{}", total.packets);
    let entity = total.entities.get(&net).expect("the goblin's bytes");
    assert!(entity.records >= 5, "a spawn and four updates");
    let hp = health_property(&s);
    assert!(entity.properties.get(&hp).copied().unwrap_or(0) > 0);
    let by_property: u64 = total.by_property().values().sum();
    let by_entity: u64 = total.entities.values().map(|e| e.bytes).sum();
    assert!(by_property <= by_entity && by_entity <= total.bytes);
    assert!(stats.last_tick.bytes <= total.bytes);
    let budget = s.server.replicator().budget(conn).unwrap().bytes_per_tick;
    assert!(
        (64..=s.server.section().budget_bytes_per_tick).contains(&budget),
        "the [net] budget (capped to one datagram): {budget}"
    );
}

#[test]
fn stats_keep_the_last_tick_apart_from_the_session() {
    let c = ConnectionId(2);
    let mut stats = NetStats::new();
    let breakdown = |tick: u64| PacketBreakdown {
        sequence: tick,
        tick,
        total_bytes: 40,
        overhead_bytes: 10,
        entities: vec![EntityBytes {
            id: NetId(5),
            archetype: "Goblin".into(),
            kind: RecordKind::Update,
            bytes: 30,
            properties: vec![PropertyBytes {
                id: PropertyId(3),
                bytes: 20,
            }],
        }],
    };
    stats.record_packet(c, &breakdown(1));
    stats.record_rpc(c, 1, "Hit", 12);
    stats.record_packet(c, &breakdown(2));
    stats.record_bytes(c, 2, 7);
    let s = stats.connection(c).unwrap();
    assert_eq!(s.tick, Some(2));
    assert_eq!((s.last_tick.bytes, s.last_tick.packets), (47, 2));
    assert_eq!(s.last_tick.rpcs, 0, "the RPC was on tick 1");
    assert_eq!((s.total.bytes, s.total.packets, s.total.rpcs), (87, 3, 1));
    assert_eq!(s.total.rpc_types["Hit"].bytes, 12);
    let goblin = &s.total.entities[&NetId(5)];
    assert_eq!((goblin.bytes, goblin.records), (60, 2));
    assert_eq!(goblin.archetype, "Goblin");
    assert_eq!(s.total.by_property()[&PropertyId(3)], 40);
    stats.remove(c);
    assert!(stats.connection(c).is_none());
}

#[test]
fn a_child_entity_is_relevant_where_it_stands() {
    let mut s = Session::new(section(20.0, 0), 2);
    let (p0, p1) = (s.clients[0].player(), s.clients[1].player());
    s.spawn_player(p0, [0.0; 3]);
    s.spawn_player(p1, [500.0, 0.0, 0.0]);
    let cart = s.spawn([500.0, 0.0, 0.0], 1);
    let lantern = s.spawn([2.0, 0.0, 0.0], 2);
    s.world.insert(lantern, Parent(cart)).unwrap();
    s.ticks(4);
    let net = s.net(lantern);
    assert_eq!(s.clients[0].health(net), None, "2 m is from its cart");
    assert_eq!(s.clients[1].health(net), Some(2));
    s.move_to(cart, [5.0, 0.0, 0.0]);
    s.ticks(4);
    assert_eq!(s.clients[0].health(net), Some(2), "it came with its cart");
    assert_eq!(s.clients[1].health(net), None);
}

#[test]
fn a_child_view_point_sees_from_where_it_stands() {
    let mut s = Session::new(section(20.0, 0), 1);
    let player = s.clients[0].player();
    let ship = s.spawn_unreplicated([300.0, 0.0, 0.0]);
    let camera = s.spawn_player(player, [1.0, 0.0, 0.0]);
    s.world.insert(camera, Parent(ship)).unwrap();
    s.world.insert(camera, NetViewer).unwrap();
    let by_ship = s.spawn([310.0, 0.0, 0.0], 5);
    let by_origin = s.spawn([2.0, 0.0, 0.0], 6);
    s.ticks(4);
    assert_eq!(s.clients[0].health(s.net(by_ship)), Some(5));
    assert_eq!(s.clients[0].health(s.net(by_origin)), None);
}
