//! 22.2e: network replays. The server records joins, leaves and RPCs as external inputs; a replay
//! of them reproduces the session's world hashes. Clients log the packets they receive.

#[path = "support/e.rs"]
mod support;

use std::cell::Cell;

use bytes::Bytes;
use concordia_core::external::{ExternalInputs, ExternalRecord};
use concordia_net::session::PlayerId;
use concordia_net_engine::record::{
    self, NET_SOURCE, NetInput, NetPlayerJoined, NetPlayerLeft, NetSession, SnapshotLog,
};
use concordia_net_engine::rpc::RpcCall;
use concordia_replication::NetId;
use concordia_replication::snapshot::AppliedPacket;
use concordia_terra::World;
use support::{Push, Session, TestResult, pawn_of, section};

const TICKS: usize = 40;

fn rpc(player: u16, args: &[u8]) -> NetInput {
    NetInput::Rpc {
        player: PlayerId(player),
        call: RpcCall {
            rpc: "Push".into(),
            target: NetId(4),
            args: Bytes::copy_from_slice(args),
            reliable: true,
        },
    }
}

fn net_records(world: &World) -> Vec<ExternalRecord> {
    world
        .resource::<ExternalInputs>()
        .map(|log| {
            log.applied
                .iter()
                .filter(|r| r.source == NET_SOURCE)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// A world playing back `payload` as the network inputs of `tick`.
fn playing(tick: u64, payload: &str) -> World {
    let mut world = World::new();
    world.insert_resource(ExternalInputs::playing([ExternalRecord {
        tick,
        source: NET_SOURCE.into(),
        payload: payload.into(),
    }]));
    world
}

/// Two players join, both push their pawns, one leaves; returns the session.
fn run_live_session() -> Session {
    let mut s = Session::new(section(10), World::new());
    s.connect();
    s.connect();
    s.until_pawns(20);
    let mut left = false;
    while s.hashes.len() < TICKS {
        let tick = s.hashes.len();
        if tick >= 30 && !left {
            s.clients[1].driver.leave().expect("leave");
            left = true;
        }
        s.tick(|i, c| {
            let Some(pawn) = c.pawn() else { return };
            if tick % 3 == i {
                c.sim.world.signal(pawn, Push { dx: 1.0 + i as f32 });
            }
        });
    }
    s
}

#[test]
fn a_server_replay_reproduces_the_session_hashes() -> TestResult {
    let live = run_live_session();
    let records = net_records(&live.sim.world);
    let inputs: Vec<NetInput> = records
        .iter()
        .flat_map(|r| {
            let mut w = playing(r.tick, &r.payload);
            record::server_inputs(&mut w, r.tick, || panic!("live called in playback")).unwrap()
        })
        .collect();
    let joins = inputs
        .iter()
        .filter(|i| matches!(i, NetInput::Joined { .. }))
        .count();
    assert_eq!(joins, 2, "both joins were recorded: {inputs:?}");
    assert!(inputs.iter().any(|i| matches!(i, NetInput::Left { .. })));
    assert!(inputs.iter().any(|i| matches!(i, NetInput::Rpc { .. })));
    let moved = live
        .sim
        .world
        .iter::<support::Pos>()
        .any(|(_, p)| p.x > 0.0);
    assert!(moved, "the recorded RPCs moved a pawn");

    let mut world = World::new();
    world.insert_resource(ExternalInputs::playing(records));
    let mut replay = Session::new(section(10), world);
    for _ in 0..live.hashes.len() {
        replay.server_tick();
    }
    for (tick, (a, b)) in live.hashes.iter().zip(&replay.hashes).enumerate() {
        assert_eq!(a, b, "the replay diverged at tick {tick}");
    }
    assert_eq!(live.hashes.len(), replay.hashes.len());
    Ok(())
}

#[test]
fn live_inputs_are_recorded_and_returned_in_order() -> TestResult {
    let mut world = World::new();
    let inputs = vec![
        NetInput::Joined {
            player: PlayerId(1),
        },
        rpc(1, &[0x00, 0xab, 0xff]),
        NetInput::Left {
            player: PlayerId(1),
        },
    ];
    let given = inputs.clone();
    let got = record::server_inputs(&mut world, 5, move || given)?;
    assert_eq!(got, inputs);
    let records = net_records(&world);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].tick, 5);
    let mut replay = playing(5, &records[0].payload);
    let played = record::server_inputs(&mut replay, 5, || panic!("live called in playback"))?;
    assert_eq!(played, inputs, "the payload round-trips, RPC args included");
    Ok(())
}

#[test]
fn a_quiet_tick_records_nothing() -> TestResult {
    let mut world = World::new();
    assert!(record::server_inputs(&mut world, 1, Vec::new)?.is_empty());
    assert!(net_records(&world).is_empty());
    Ok(())
}

#[test]
fn a_second_call_in_the_same_tick_is_refused() -> TestResult {
    let mut world = World::new();
    record::server_inputs(&mut world, 3, || {
        vec![NetInput::Joined {
            player: PlayerId(2),
        }]
    })?;
    let again = record::server_inputs(&mut world, 3, Vec::new);
    assert!(again.is_err(), "a second take of tick 3 must fail");
    assert!(record::server_inputs(&mut world, 4, Vec::new).is_ok());
    Ok(())
}

#[test]
fn playback_never_calls_live() -> TestResult {
    let called = Cell::new(false);
    let mut world = playing(2, r#"[{"joined":{"player":3}}]"#);
    let live = || {
        called.set(true);
        vec![rpc(9, &[])]
    };
    let got = record::server_inputs(&mut world, 2, live)?;
    assert_eq!(
        got,
        vec![NetInput::Joined {
            player: PlayerId(3)
        }]
    );
    let none = record::server_inputs(&mut world, 3, || {
        called.set(true);
        vec![rpc(9, &[])]
    })?;
    assert!(none.is_empty(), "a tick with no recording plays nothing");
    assert!(!called.get(), "live must never run in playback");
    Ok(())
}

#[test]
fn uppercase_hex_args_are_accepted() -> TestResult {
    let payload = r#"[{"rpc":{"player":1,"rpc":"Push","target":4,"args":"0AbF","reliable":true}}]"#;
    let got = record::server_inputs(&mut playing(1, payload), 1, Vec::new)?;
    assert_eq!(got, vec![rpc(1, &[0x0a, 0xbf])]);
    Ok(())
}

#[test]
fn malformed_recordings_are_refused() {
    let bad = [
        "not json",
        r#"{"joined":{"player":1}}"#,
        r#"[{"joined":{"player":1,"extra":2}}]"#,
        r#"[{"teleported":{"player":1}}]"#,
        r#"[{"joined":{"player":70000}}]"#,
        r#"[{"rpc":{"player":1,"rpc":"","target":4,"args":"","reliable":true}}]"#,
        r#"[{"rpc":{"player":1,"rpc":"Push","target":4,"args":"abc","reliable":true}}]"#,
        r#"[{"rpc":{"player":1,"rpc":"Push","target":4,"args":"zz","reliable":true}}]"#,
    ];
    for payload in bad {
        let result = record::server_inputs(&mut playing(1, payload), 1, Vec::new);
        assert!(result.is_err(), "{payload} should be refused");
    }
}

#[test]
fn joins_and_leaves_signal_the_session_entity() -> TestResult {
    let mut s = Session::new(section(0), World::new());
    let session = record::session_entity(&mut s.sim.world)?;
    assert_eq!(record::session_entity(&mut s.sim.world)?, session, "stable");
    assert!(s.sim.world.get::<NetSession>(session).is_some());
    let joined = NetInput::Joined {
        player: PlayerId(4),
    };
    record::announce(&mut s.sim.world, &joined)?;
    record::announce(&mut s.sim.world, &rpc(4, &[]))?;
    record::announce(
        &mut s.sim.world,
        &NetInput::Left {
            player: PlayerId(4),
        },
    )?;
    s.sim.step(&s.jobs);
    assert_eq!(
        s.sim.world.signals::<NetPlayerJoined>(),
        &[(session, NetPlayerJoined { player: 4 })]
    );
    assert_eq!(
        s.sim.world.signals::<NetPlayerLeft>(),
        &[(session, NetPlayerLeft { player: 4 })]
    );
    Ok(())
}

#[test]
fn a_joined_player_gets_a_pawn_through_the_signal() {
    let mut s = Session::new(section(0), World::new());
    s.connect();
    s.until_pawns(20);
    let player = s.clients[0].player().expect("joined").0;
    assert!(pawn_of(&s.sim.world, player).is_some(), "server pawn");
}

#[test]
fn clients_log_received_packets() {
    let mut s = Session::new(section(0), World::new());
    s.connect();
    s.until_pawns(20);
    for _ in 0..5 {
        s.tick(|_, _| {});
    }
    let log = s.clients[0]
        .sim
        .world
        .resource::<SnapshotLog>()
        .expect("a client keeps a snapshot log");
    assert!(log.len() >= 5);
    let sequences: Vec<u64> = log.iter().map(|p| p.sequence).collect();
    assert!(sequences.windows(2).all(|w| w[0] < w[1]), "{sequences:?}");
    assert!(log.iter().all(|p| !p.bytes.is_empty()));
}

#[test]
fn the_snapshot_log_is_bounded() -> TestResult {
    assert!(SnapshotLog::new(0).is_err());
    let mut log = SnapshotLog::new(2)?;
    for sequence in 0..3 {
        let applied = AppliedPacket {
            sequence,
            tick: 10 + sequence,
        };
        log.record(sequence, applied, Bytes::from_static(b"p"));
    }
    assert_eq!(log.len(), 2);
    let kept: Vec<(u64, u64)> = log.iter().map(|p| (p.sequence, p.server_tick)).collect();
    assert_eq!(kept, vec![(1, 11), (2, 12)], "the oldest is dropped");
    Ok(())
}
