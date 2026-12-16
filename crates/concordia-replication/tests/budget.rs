//! The byte budget, priority and accumulated starvation (M22 22.1d).

mod common;

use bytes::Bytes;
use common::*;
use concordia_replication::priority::{Candidate, PriorityWeights, order_by_priority};
use concordia_replication::relevance::AlwaysRelevant;
use concordia_replication::snapshot::{ClientReplica, Replicator};
use concordia_replication::{Budget, NetId, PropertyId, ReplicationError};

/// A random world: `n` entities with values of random size.
fn random_world(rng: &mut Rng, tick: u64, n: u32) -> Fixture {
    let entities = (0..n)
        .map(|i| {
            let props = (0..rng.below(4) as u16)
                .map(|p| {
                    let len = rng.below(40) as usize;
                    all(p, &vec![(tick as u8).wrapping_add(i as u8); len])
                })
                .collect();
            let owner = i.is_multiple_of(7).then_some(0);
            entity(i, at_x(rng.below(300) as f32), owner, props)
        })
        .collect();
    Fixture::new(tick, entities)
}

fn starvation_world(tick: u64) -> Fixture {
    let value = [tick as u8; 30];
    Fixture::new(
        tick,
        vec![
            entity(1, at_x(0.0), None, vec![all(0, &value)]),
            entity(2, at_x(1000.0), None, vec![all(0, &value)]),
        ],
    )
}

#[test]
fn the_budget_is_never_exceeded_and_starved_entities_rise_in_priority() {
    // Never exceeded: random worlds, budgets and acks.
    for seed in 0..16 {
        let mut rng = Rng::new(seed);
        let budget = 64 + rng.below(337) as u32;
        let n = 1 + rng.below(40) as u32;
        let mut r = replicator(&[C0], budget);
        let mut client = ClientReplica::new();
        for tick in 0..100 {
            let world = random_world(&mut rng, tick, n);
            let packet = r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
            assert!(
                packet.len() <= budget as usize,
                "seed {seed} tick {tick}: {} bytes over a {budget}-byte budget",
                packet.len()
            );
            decode(&packet);
            client.apply(&packet).unwrap();
            for seq in client.take_acks() {
                if rng.chance(70) {
                    r.ack(C0, seq).unwrap();
                }
            }
        }
    }

    // Starvation: only one 30-byte update fits per packet; both entities change every tick.
    let mut r = replicator(&[C0], 64);
    let mut client = ClientReplica::new();
    let spawned = tick_lossless(
        &mut r,
        C0,
        &mut client,
        &starvation_world(0),
        &AlwaysRelevant,
    );
    assert_eq!(
        record_ids(&spawned),
        vec![1, 2],
        "the near entity goes first"
    );
    let mut sent_far = Vec::new();
    let mut near_count = 0;
    for tick in 1..=100 {
        let world = starvation_world(tick);
        let packet = tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
        assert!(packet.len() <= 64);
        let ids = record_ids(&packet);
        assert_eq!(ids.len(), 1, "tick {tick}: only one update fits");
        match ids[0] {
            1 => near_count += 1,
            _ => sent_far.push(tick),
        }
    }
    assert!(
        near_count > sent_far.len(),
        "the near entity should win most ticks"
    );
    assert!(
        sent_far.len() >= 5,
        "the far entity starved: sent at {sent_far:?}"
    );
    let mut last = 0;
    for &t in &sent_far {
        assert!(t - last <= 15, "the far entity waited {} ticks", t - last);
        last = t;
    }
    assert!(
        100 - last <= 15,
        "the far entity waited too long at the end"
    );
}

#[test]
fn owned_then_near_entities_are_written_first() {
    let mut r = replicator(&[C0], 512);
    let world = Fixture::new(
        0,
        vec![
            entity(1, at_x(0.0), None, vec![all(0, &[1])]),
            entity(2, at_x(500.0), None, vec![all(0, &[2])]),
            entity(3, at_x(1000.0), Some(0), vec![all(0, &[3])]),
        ],
    );
    let packet = r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    assert_eq!(record_ids(&packet), vec![3, 1, 2]);
}

#[test]
fn equal_priorities_are_written_in_net_id_order() {
    let mut r = replicator(&[C0], 512);
    let world = Fixture::new(
        0,
        [5, 3, 4]
            .into_iter()
            .map(|i| entity(i, at_x(7.0), None, vec![all(0, &[1])]))
            .collect(),
    );
    let packet = r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    assert_eq!(record_ids(&packet), vec![3, 4, 5]);

    let mut candidates = vec![
        Candidate {
            id: NetId(9),
            priority: 1.0,
        },
        Candidate {
            id: NetId(2),
            priority: f32::NAN,
        },
        Candidate {
            id: NetId(4),
            priority: 1.0,
        },
        Candidate {
            id: NetId(1),
            priority: 3.0,
        },
    ];
    order_by_priority(&mut candidates);
    let order: Vec<u32> = candidates.iter().map(|c| c.id.0).collect();
    assert_eq!(order, vec![1, 4, 9, 2]);
}

#[test]
fn a_record_too_big_for_the_room_sends_its_leading_properties_and_the_rest_later() {
    let mut r = replicator(&[C0], 64);
    let mut client = ClientReplica::new();
    let world = Fixture::new(
        0,
        vec![entity(
            1,
            at_x(0.0),
            None,
            vec![all(0, &[1; 25]), all(1, &[2; 25]), all(2, &[3; 25])],
        )],
    );
    let first = tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
    assert!(first.len() <= 64);
    match &decode(&first).records[..] {
        [Rec::Spawn { props, .. }] => assert!(props.len() < 3, "all three cannot fit"),
        other => panic!("expected a spawn, got {other:?}"),
    }
    for _ in 0..3 {
        let p = tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
        assert!(p.len() <= 64);
    }
    let e = client.entity(NetId(1)).unwrap();
    for (id, v) in [(0u16, 1u8), (1, 2), (2, 3)] {
        assert_eq!(
            e.property(PropertyId(id)).unwrap(),
            &Bytes::from(vec![v; 25])
        );
    }
}

#[test]
fn starvation_raises_priority_and_weights_are_validated() {
    let w = PriorityWeights::default();
    assert!(w.validate().is_ok());
    assert!(w.priority(false, 1000.0, 20) > w.priority(false, 0.0, 0));
    assert!(w.base_weight(true, 1000.0) > w.base_weight(false, 0.0));
    assert!(w.base_weight(false, 1.0) > w.base_weight(false, 100.0));
    assert_eq!(w.base_weight(false, f32::NAN), 0.0);

    let bad = [
        PriorityWeights {
            falloff_distance: 0.0,
            ..w
        },
        PriorityWeights { owned: -1.0, ..w },
        PriorityWeights {
            near: f32::NAN,
            ..w
        },
        PriorityWeights {
            starvation_per_tick: f32::INFINITY,
            ..w
        },
    ];
    for b in bad {
        assert!(
            matches!(b.validate(), Err(ReplicationError::Invalid(_))),
            "{b:?}"
        );
        assert!(Replicator::with_weights(b).is_err());
    }
}

#[test]
fn a_budget_below_64_bytes_is_refused() {
    assert!(matches!(Budget::new(63), Err(ReplicationError::Invalid(_))));
    assert!(matches!(Budget::new(0), Err(ReplicationError::Invalid(_))));
    assert_eq!(Budget::new(64).unwrap().bytes_per_tick, 64);
    let mut r = Replicator::new();
    let tiny = Budget { bytes_per_tick: 10 };
    assert!(matches!(
        r.add_connection(C0, tiny, [0.0; 3]),
        Err(ReplicationError::Invalid(_))
    ));
    r.add_connection(C0, Budget::new(64).unwrap(), [0.0; 3])
        .unwrap();
    assert!(matches!(
        r.set_budget(C0, tiny),
        Err(ReplicationError::Invalid(_))
    ));
}
