//! Deterministic bytes, malformed packets and input validation (M22 22.1d).

mod common;

use common::*;
use concordia_net_wire::Quantize;
use concordia_replication::relevance::{AlwaysRelevant, Distance};
use concordia_replication::snapshot::{ClientReplica, FORMAT_VERSION, Replicator};
use concordia_replication::{Budget, ConnectionId, ReplicationError};

fn busy_world(tick: u64) -> Fixture {
    Fixture::new(
        tick,
        (0..25u32)
            .map(|i| {
                let v = (tick as u8).wrapping_mul(3) ^ i as u8;
                entity(
                    i,
                    at_x((i * 4) as f32 - (tick % 30) as f32),
                    i.is_multiple_of(4).then_some(i % 2),
                    vec![all(0, &[v; 6]), all(1, &[i as u8; 3])],
                )
            })
            .collect(),
    )
}

/// Runs a fixed scenario over two connections and returns every packet built.
fn run_scenario(use_build_all: bool) -> Vec<Vec<u8>> {
    let relevance = Distance::new(40.0).unwrap();
    let mut r = replicator(&[C0, C1], 96);
    r.set_viewer(C1, at_x(60.0)).unwrap();
    let mut rng = Rng::new(7);
    let mut out = Vec::new();
    for tick in 0..60 {
        let world = busy_world(tick);
        let packets: Vec<(ConnectionId, Vec<u8>)> = if use_build_all {
            r.build_all(&world, &relevance).unwrap()
        } else {
            [C0, C1]
                .into_iter()
                .map(|c| (c, r.build_packet(c, &world, &relevance).unwrap()))
                .collect()
        };
        for (c, p) in packets {
            if rng.chance(60) {
                r.ack(c, decode(&p).sequence).unwrap();
            }
            out.push(p);
        }
    }
    out
}

#[test]
fn identical_inputs_give_identical_bytes() {
    let a = run_scenario(false);
    let b = run_scenario(false);
    assert_eq!(a, b);
    assert_eq!(run_scenario(true), a, "build_all must match build_packet");
}

#[test]
fn source_order_does_not_change_the_bytes() {
    let world = busy_world(3);
    let mut reversed = world.clone();
    reversed.entities.reverse();
    let mut r1 = replicator(&[C0], 128);
    let mut r2 = replicator(&[C0], 128);
    for _ in 0..3 {
        assert_eq!(
            r1.build_packet(C0, &world, &AlwaysRelevant).unwrap(),
            r2.build_packet(C0, &reversed, &AlwaysRelevant).unwrap()
        );
    }
}

#[test]
fn packets_carry_the_sequence_and_server_tick() {
    let mut r = replicator(&[C0], 128);
    let p0 = decode(
        &r.build_packet(C0, &busy_world(40), &AlwaysRelevant)
            .unwrap(),
    );
    let p1 = decode(
        &r.build_packet(C0, &busy_world(41), &AlwaysRelevant)
            .unwrap(),
    );
    assert_eq!((p0.sequence, p0.tick), (0, 40));
    assert_eq!((p1.sequence, p1.tick), (1, 41));
    let mut client = ClientReplica::new();
    let applied = client
        .apply(
            &r.build_packet(C0, &busy_world(42), &AlwaysRelevant)
                .unwrap(),
        )
        .unwrap();
    assert_eq!((applied.sequence, applied.tick), (2, 42));
}

fn assert_refused(client: &mut ClientReplica, bytes: &[u8]) {
    let before = snapshot_of(client);
    let result = client.apply(bytes);
    assert!(
        matches!(result, Err(ReplicationError::Packet(_))),
        "{bytes:?} gave {result:?}"
    );
    assert_eq!(
        snapshot_of(client),
        before,
        "a refused packet changed the state"
    );
    assert!(client.take_acks().is_empty(), "a refused packet was acked");
}

#[test]
fn malformed_packets_are_refused_without_panicking_or_changing_state() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    tick_lossless(&mut r, C0, &mut client, &busy_world(0), &AlwaysRelevant);
    let valid = r.build_packet(C0, &busy_world(1), &AlwaysRelevant).unwrap();
    assert!(valid.len() > 10);

    for len in 0..valid.len() {
        assert_refused(&mut client, &valid[..len]);
    }
    let mut bad_version = valid.clone();
    bad_version[0] = FORMAT_VERSION.wrapping_add(1);
    assert_refused(&mut client, &bad_version);
    let mut trailing = valid.clone();
    trailing.push(0);
    assert_refused(&mut client, &trailing);
    assert_refused(&mut client, &[FORMAT_VERSION, 0, 0, 9]);
    // A property id above u16 and a net id above u32.
    assert_refused(
        &mut client,
        &[FORMAT_VERSION, 0, 0, 2, 1, 1, 0xff, 0xff, 0x7f, 0, 0],
    );
    assert_refused(
        &mut client,
        &[FORMAT_VERSION, 0, 0, 3, 0xff, 0xff, 0xff, 0xff, 0x7f, 0],
    );
    // A spawn whose archetype isn't UTF-8.
    assert_refused(&mut client, &[FORMAT_VERSION, 0, 0, 1, 1, 1, 0xff, 0, 0]);
    // A length far past the end.
    assert_refused(
        &mut client,
        &[FORMAT_VERSION, 0, 0, 2, 1, 1, 0, 0xff, 0xff, 0x03],
    );

    // Corrupted and random bytes: any result, but never a panic.
    let mut rng = Rng::new(99);
    for i in 0..valid.len() {
        let mut flipped = valid.clone();
        flipped[i] ^= 1 << rng.below(8);
        let _ = client.apply(&flipped);
    }
    for _ in 0..5000 {
        let len = rng.below(48) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
        if !bytes.is_empty() && rng.chance(50) {
            bytes[0] = FORMAT_VERSION;
        }
        let _ = client.apply(&bytes);
    }
}

#[test]
fn a_source_with_duplicate_net_ids_is_refused() {
    let mut r = replicator(&[C0], 128);
    let world = Fixture::new(
        0,
        vec![
            entity(1, at_x(0.0), None, vec![]),
            entity(1, at_x(1.0), None, vec![]),
        ],
    );
    assert!(matches!(
        r.build_packet(C0, &world, &AlwaysRelevant),
        Err(ReplicationError::Invalid(_))
    ));
    assert!(matches!(
        r.build_all(&world, &AlwaysRelevant),
        Err(ReplicationError::Invalid(_))
    ));
}

#[test]
fn unsorted_or_duplicate_property_ids_are_refused() {
    let mut r = replicator(&[C0], 128);
    for props in [
        vec![all(2, &[1]), all(1, &[1])],
        vec![all(1, &[1]), all(1, &[2])],
    ] {
        let world = Fixture::new(0, vec![entity(1, at_x(0.0), None, props)]);
        assert!(matches!(
            r.build_packet(C0, &world, &AlwaysRelevant),
            Err(ReplicationError::Invalid(_))
        ));
    }
}

#[test]
fn a_value_its_quantize_rule_cannot_take_is_refused() {
    let mut r = replicator(&[C0], 128);
    let mut bad_rule = all(0, &1.0f32.to_le_bytes());
    bad_rule.quantize = Quantize::Range {
        min: 0.0,
        max: 1.0,
        bits: 0,
    };
    let world = Fixture::new(0, vec![entity(1, at_x(0.0), None, vec![bad_rule])]);
    assert!(matches!(
        r.build_packet(C0, &world, &AlwaysRelevant),
        Err(ReplicationError::Packet(_))
    ));
}

#[test]
fn unknown_connections_are_refused() {
    let ghost = ConnectionId(42);
    let mut r = replicator(&[C0], 128);
    let world = busy_world(0);
    let unknown = |e: Result<_, ReplicationError>| matches!(e, Err(ReplicationError::UnknownConnection(id)) if id == ghost);
    assert!(unknown(
        r.build_packet(ghost, &world, &AlwaysRelevant).map(|_| ())
    ));
    assert!(unknown(r.ack(ghost, 0)));
    assert!(unknown(r.set_viewer(ghost, [0.0; 3])));
    assert!(unknown(r.set_budget(ghost, Budget::new(64).unwrap())));
    assert!(unknown(r.relevant_entities(ghost).map(|_| ())));
    assert!(unknown(r.remove_connection(ghost)));

    r.remove_connection(C0).unwrap();
    assert!(r.connections().is_empty());
    assert!(matches!(
        r.build_packet(C0, &world, &AlwaysRelevant),
        Err(ReplicationError::UnknownConnection(_))
    ));
}

#[test]
fn connection_settings_are_validated() {
    let mut r = Replicator::new();
    let budget = Budget::new(64).unwrap();
    assert!(matches!(
        r.add_connection(C0, budget, [f32::NAN, 0.0, 0.0]),
        Err(ReplicationError::Invalid(_))
    ));
    r.add_connection(C0, budget, [0.0; 3]).unwrap();
    r.add_connection(C1, budget, [0.0; 3]).unwrap();
    assert!(matches!(
        r.add_connection(C0, budget, [0.0; 3]),
        Err(ReplicationError::Invalid(_))
    ));
    assert!(matches!(
        r.set_viewer(C0, [0.0, f32::INFINITY, 0.0]),
        Err(ReplicationError::Invalid(_))
    ));
    assert_eq!(r.connections(), vec![C0, C1]);
}

#[test]
fn acks_for_packets_never_sent_are_refused_and_repeats_are_harmless() {
    let mut r = replicator(&[C0], 128);
    assert!(matches!(r.ack(C0, 0), Err(ReplicationError::Invalid(_))));
    let world = busy_world(0);
    r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    assert!(matches!(r.ack(C0, 1), Err(ReplicationError::Invalid(_))));
    assert!(matches!(
        r.ack(C0, u64::MAX),
        Err(ReplicationError::Invalid(_))
    ));
    r.ack(C0, 0).unwrap();
    r.ack(C0, 0).unwrap();
}
