//! A server and two clients over memory, end to end through the drivers and the module's play
//! schedule (M22 22.2c).

#[path = "support/c.rs"]
mod c;

use c::{Flash, Heal, Health, Session, server_world};
use concordia_net::session::PlayerId;
use concordia_net_engine::NetEntity;
use concordia_net_engine::record::SnapshotLog;
use concordia_net_engine::rpc::{RpcLog, RpcOutcome};

/// Ticks generous enough for a join (connect, hello, welcome, snapshot) over memory.
const JOIN_TICKS: u32 = 6;

/// A server with its three entities and two joined clients.
fn joined() -> (Session, [concordia_core::id::EntityId; 3]) {
    let (world, entities) = server_world();
    let mut session = Session::new(world);
    session.connect(None);
    session.connect(None);
    session.run(JOIN_TICKS);
    (session, entities)
}

fn net_of(session: &Session, entity: concordia_core::id::EntityId) -> concordia_replication::NetId {
    session
        .server
        .server(|s| s.map().net(entity))
        .expect("the server gave the entity a network id")
}

fn hp_on(session: &Session, client: usize, entity: concordia_core::id::EntityId) -> Option<u32> {
    let peer = session.client(client);
    let local = peer.local(net_of(session, entity))?;
    peer.world.get::<Health>(local).map(|h| h.hp)
}

#[test]
fn both_clients_join_and_get_the_join_snapshot() {
    let (session, entities) = joined();
    assert_eq!(
        session.server.server(|s| s.players()),
        vec![PlayerId(0), PlayerId(1)]
    );
    for i in 0..2 {
        assert_eq!(
            session.client(i).client(|c| c.player()),
            Some(PlayerId(i as u16))
        );
        let log = session
            .client(i)
            .world
            .resource::<SnapshotLog>()
            .expect("the client logged its packets");
        assert!(
            log.iter().any(|s| s.sequence == 0),
            "the join snapshot is the connection's first packet"
        );
        for (e, hp) in entities.iter().zip([10, 20, 30]) {
            assert_eq!(hp_on(&session, i, *e), Some(hp));
        }
    }
    assert_eq!(session.seen(0, "NetPlayerJoined"), 2);
}

#[test]
fn a_replicated_field_converges_and_an_unreplicated_one_stays_home() {
    let (mut session, [a, _, _]) = joined();
    session
        .server
        .world
        .get_mut::<Health>(a)
        .map(|h| {
            h.hp = 77;
            h.local = 5;
        })
        .unwrap();
    session.run(4);
    for i in 0..2 {
        assert_eq!(hp_on(&session, i, a), Some(77));
        let local = session.client(i).local(net_of(&session, a)).unwrap();
        let health = session
            .client(i)
            .world
            .get::<Health>(local)
            .copied()
            .unwrap();
        assert_eq!(health.local, 0, "unmarked fields never replicate");
    }
}

#[test]
fn the_server_gives_replicated_entities_network_ids() {
    let (session, entities) = joined();
    let mut ids: Vec<u32> = entities
        .iter()
        .map(|e| session.server.world.get::<NetEntity>(*e).unwrap().id)
        .collect();
    ids.dedup();
    assert_eq!(ids.len(), 3, "each entity has its own id");
}

#[test]
fn a_server_rpc_from_the_owner_is_dispatched_under_its_player() {
    let (mut session, [a, _, _]) = joined();
    let net = net_of(&session, a);
    let local = session.client(0).local(net).unwrap();
    session
        .client_mut(0)
        .world
        .signal(local, Heal { amount: 3 });
    session.run(3);
    assert_eq!(session.seen(0, "Heal"), 1, "raised once on the server");
    let log = session.server.world.resource::<RpcLog>().unwrap();
    let entry = log.entries().find(|e| e.rpc == "Heal").unwrap();
    assert_eq!(entry.outcome, RpcOutcome::Ok);
    assert_eq!(entry.actor.to_string(), "player:0");
    assert_eq!(entry.target, net);
}

#[test]
fn a_server_rpc_on_another_players_entity_is_refused() {
    let (mut session, [a, _, _]) = joined();
    let local = session.client(1).local(net_of(&session, a)).unwrap();
    session
        .client_mut(1)
        .world
        .signal(local, Heal { amount: 3 });
    session.run(3);
    assert_eq!(session.seen(0, "Heal"), 0);
    let log = session.server.world.resource::<RpcLog>().unwrap();
    assert_eq!(log.refused().count(), 1);
}

#[test]
fn a_multicast_reaches_both_clients() {
    let (mut session, [_, _, c]) = joined();
    session.server.world.signal(c, Flash { strength: 2 });
    session.run(4);
    assert_eq!(session.seen(1, "Flash"), 1);
    assert_eq!(session.seen(2, "Flash"), 1);
}

#[test]
fn a_reconnect_gets_a_full_snapshot_and_keeps_its_player() {
    let (mut session, entities) = joined();
    let token = session.client(1).client(|c| c.token().cloned()).unwrap();
    session.drop_client(1);
    session.run(2);
    assert_eq!(session.server.server(|s| s.players()), vec![PlayerId(0)]);
    let again = session.connect(Some(token));
    session.run(JOIN_TICKS);
    assert_eq!(
        session.client(again).client(|c| c.player()),
        Some(PlayerId(1))
    );
    let log = session
        .client(again)
        .world
        .resource::<SnapshotLog>()
        .unwrap();
    assert!(log.iter().any(|s| s.sequence == 0));
    for (e, hp) in entities.iter().zip([10, 20, 30]) {
        assert_eq!(hp_on(&session, again, *e), Some(hp));
    }
    assert_eq!(
        session.seen(0, "NetPlayerJoined"),
        2,
        "a reconnect is not a new join"
    );
}

#[test]
fn a_leave_raises_net_player_left() {
    let (mut session, _) = joined();
    session.client(0).client(|c| c.leave()).unwrap();
    session.run(3);
    assert_eq!(session.seen(0, "NetPlayerLeft"), 1);
    assert_eq!(session.server.server(|s| s.players()), vec![PlayerId(1)]);
}

#[test]
fn a_mismatched_build_is_refused() {
    let (world, _) = server_world();
    let mut session = Session::new(world);
    let transport = session.hub.connect().unwrap();
    let other = concordia_net::session::BuildIdentity::new(
        "concordia-other",
        concordia_net_engine::config::PROTOCOL,
        &[("net", "fixture")],
    )
    .unwrap();
    let mut client = concordia_net_engine::driver::NetClient::new(
        Box::new(transport),
        &c::registry(),
        other,
        None,
    )
    .unwrap();
    let mut world = concordia_terra::World::new();
    for _ in 0..JOIN_TICKS {
        session.run(1);
        client.receive(&mut world).unwrap();
        client.send(&mut world).unwrap();
    }
    assert!(client.refused().is_some());
    assert_eq!(client.player(), None);
    assert!(session.server.server(|s| s.players()).is_empty());
}
