//! M22 22.2d: rule tables and bit-packing, cleared properties, bounded tombstones, the archetype
//! cap, `explain`, `acked_baseline`, `last_changes`, the grid and packet breakdowns.

mod common;

use bytes::Bytes;
use common::*;
use concordia_net_wire::{Quantize, codec};
use concordia_replication::grid::SpatialGrid;
use concordia_replication::relevance::{AlwaysRelevant, Distance};
use concordia_replication::snapshot::{
    ClientReplica, MAX_ARCHETYPE_BYTES, RecordKind, Replicator, STALE_WINDOW, Visibility,
};
use concordia_replication::{
    Budget, ConnectionId, NetId, PropertyCondition, PropertyId, ReplicatedEntity, ReplicationError,
    RuleTable,
};

const RULE: Quantize = Quantize::Range {
    min: -100.0,
    max: 100.0,
    bits: 10,
};

fn vec3(x: f32, y: f32, z: f32) -> Vec<u8> {
    [x, y, z].iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn packed_world(x: f32) -> Fixture {
    let mut p = all(0, &vec3(x, 1.5, -2.25));
    p.quantize = RULE;
    Fixture::new(0, vec![entity(1, at_x(0.0), None, vec![p, all(1, &[9])])])
}

fn ack_all(r: &mut Replicator, c: ConnectionId, client: &mut ClientReplica) {
    for seq in client.take_acks() {
        r.ack(c, seq).unwrap();
    }
}

#[test]
fn rules_bit_pack_quantized_values_and_the_client_unpacks_them() {
    let rules = [(PropertyId(0), RULE)];
    let mut packed = replicator(&[C0], 256).with_rules(rules).unwrap();
    let mut plain = replicator(&[C0], 256);
    let mut client = ClientReplica::new().with_rules(rules).unwrap();

    let world = packed_world(12.3);
    let small = packed.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    let large = plain.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    // 3 × 10 bits + 2 count bits fit 4 bytes; plain is a length byte and 12 bytes.
    assert_eq!(large.len() - small.len(), 9, "{small:?} vs {large:?}");

    client.apply(&small).unwrap();
    let e = client.entity(NetId(1)).unwrap();
    let expected = codec::round_trip(&vec3(12.3, 1.5, -2.25), RULE).unwrap();
    assert_eq!(e.property(PropertyId(0)).unwrap().as_ref(), &expected[..]);
    assert_eq!(e.property(PropertyId(1)).unwrap().as_ref(), &[9]);
    ack_all(&mut packed, C0, &mut client);

    let moved = packed
        .build_packet(C0, &packed_world(-40.0), &AlwaysRelevant)
        .unwrap();
    client.apply(&moved).unwrap();
    let expected = codec::round_trip(&vec3(-40.0, 1.5, -2.25), RULE).unwrap();
    let got = client.entity(NetId(1)).unwrap().property(PropertyId(0));
    assert_eq!(got.unwrap().as_ref(), &expected[..]);
}

#[test]
fn a_truncated_packed_value_is_refused_without_changing_the_client() {
    let rules = [(PropertyId(0), RULE)];
    let mut r = replicator(&[C0], 256).with_rules(rules).unwrap();
    let mut client = ClientReplica::new().with_rules(rules).unwrap();
    let packet = r
        .build_packet(C0, &packed_world(1.0), &AlwaysRelevant)
        .unwrap();
    for len in 0..packet.len() {
        assert!(matches!(
            client.apply(&packet[..len]),
            Err(ReplicationError::Packet(_))
        ));
    }
    assert!(client.is_empty());
    assert!(client.take_acks().is_empty());
}

#[test]
fn invalid_rule_tables_are_refused() {
    let bad = Quantize::Range {
        min: 1.0,
        max: 0.0,
        bits: 8,
    };
    assert!(
        Replicator::new()
            .with_rules([(PropertyId(0), bad)])
            .is_err()
    );
    assert!(
        ClientReplica::new()
            .with_rules([(PropertyId(0), Quantize::Unit { bits: 0 })])
            .is_err()
    );
    let twice = [(PropertyId(3), RULE), (PropertyId(3), RULE)];
    assert!(matches!(
        RuleTable::new(twice),
        Err(ReplicationError::Invalid(_))
    ));
    let table = RuleTable::new([(PropertyId(1), Quantize::Exact), (PropertyId(2), RULE)]).unwrap();
    assert_eq!(table.packed(PropertyId(1)), None, "Exact travels plain");
    assert_eq!(table.packed(PropertyId(2)), Some(RULE));
    assert_eq!(table.len(), 2);
}

#[test]
fn a_property_quantized_unlike_the_rule_table_is_refused() {
    let mut r = replicator(&[C0], 256)
        .with_rules([(PropertyId(0), RULE)])
        .unwrap();
    let world = Fixture::new(0, vec![entity(1, at_x(0.0), None, vec![all(0, &[1, 2])])]);
    assert!(matches!(
        r.build_packet(C0, &world, &AlwaysRelevant),
        Err(ReplicationError::Invalid(_))
    ));
}

fn three(props: &[u16]) -> Fixture {
    let props = props.iter().map(|&p| all(p, &[p as u8 + 10])).collect();
    Fixture::new(0, vec![entity(1, at_x(0.0), None, props)])
}

#[test]
fn a_property_that_stops_being_sent_is_cleared_on_the_client() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    tick_lossless(&mut r, C0, &mut client, &three(&[0, 1, 2]), &AlwaysRelevant);

    let removed = tick_lossless(&mut r, C0, &mut client, &three(&[0, 2]), &AlwaysRelevant);
    assert_eq!(
        decode(&removed).records,
        vec![Rec::UpdateClearing {
            id: 1,
            cleared: vec![1],
            props: vec![],
        }]
    );
    let e = client.entity(NetId(1)).unwrap();
    assert!(e.property(PropertyId(1)).is_none());
    assert_eq!(
        e.property_sequence(PropertyId(1)),
        Some(decode(&removed).sequence),
        "a clear is stamped"
    );
    assert_eq!(e.properties().count(), 2);

    let quiet = tick_lossless(&mut r, C0, &mut client, &three(&[0, 2]), &AlwaysRelevant);
    assert!(
        decode(&quiet).records.is_empty(),
        "the clear was acknowledged"
    );

    let back = tick_lossless(&mut r, C0, &mut client, &three(&[0, 1, 2]), &AlwaysRelevant);
    assert_eq!(
        decode(&back).records,
        vec![Rec::Update {
            id: 1,
            props: vec![(1, vec![11])],
        }],
        "the same value returns, so it is sent again"
    );
    let e = client.entity(NetId(1)).unwrap();
    assert_eq!(e.property(PropertyId(1)).unwrap().as_ref(), &[11]);
}

#[test]
fn an_ownership_change_clears_owner_only_properties() {
    let world = |owner: u32| {
        Fixture::new(
            0,
            vec![entity(
                1,
                at_x(0.0),
                Some(owner),
                vec![all(0, &[1]), prop(1, &[2], PropertyCondition::OwnerOnly)],
            )],
        )
    };
    let mut r = replicator(&[C0, C1], 256);
    let (mut c0, mut c1) = (ClientReplica::new(), ClientReplica::new());
    tick_lossless(&mut r, C0, &mut c0, &world(0), &AlwaysRelevant);
    tick_lossless(&mut r, C1, &mut c1, &world(0), &AlwaysRelevant);
    assert!(
        c0.entity(NetId(1))
            .unwrap()
            .property(PropertyId(1))
            .is_some()
    );

    tick_lossless(&mut r, C0, &mut c0, &world(1), &AlwaysRelevant);
    tick_lossless(&mut r, C1, &mut c1, &world(1), &AlwaysRelevant);
    assert!(
        c0.entity(NetId(1))
            .unwrap()
            .property(PropertyId(1))
            .is_none()
    );
    assert_eq!(
        c1.entity(NetId(1))
            .unwrap()
            .property(PropertyId(1))
            .unwrap()
            .as_ref(),
        &[2]
    );
}

#[test]
fn a_lost_clear_is_resent_and_a_late_value_does_not_undo_it() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    tick_lossless(&mut r, C0, &mut client, &three(&[0, 1]), &AlwaysRelevant);
    let mut changed = three(&[0, 1]);
    changed.entity_mut(1).properties[1].value = Bytes::from_static(&[77]);
    let late_value = r.build_packet(C0, &changed, &AlwaysRelevant).unwrap();
    let lost_clear = r.build_packet(C0, &three(&[0]), &AlwaysRelevant).unwrap();
    assert!(matches!(
        &decode(&lost_clear).records[..],
        [Rec::UpdateClearing { cleared, .. }] if cleared == &vec![1]
    ));
    let resent = r.build_packet(C0, &three(&[0]), &AlwaysRelevant).unwrap();
    assert!(matches!(
        &decode(&resent).records[..],
        [Rec::UpdateClearing { cleared, .. }] if cleared == &vec![1]
    ));
    client.apply(&resent).unwrap();
    client.apply(&late_value).unwrap();
    assert!(
        client
            .entity(NetId(1))
            .unwrap()
            .property(PropertyId(1))
            .is_none(),
        "an older value never resurrects a cleared property"
    );
}

#[test]
fn despawn_tombstones_stay_bounded_and_stale_packets_are_ignored() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    let first = r
        .build_packet(
            C0,
            &Fixture::new(0, vec![entity(0, at_x(0.0), None, vec![all(0, &[1])])]),
            &AlwaysRelevant,
        )
        .unwrap();
    client.apply(&first).unwrap();
    ack_all(&mut r, C0, &mut client);
    // A new entity each tick: the one before it leaves, so every tick despawns one.
    for i in 1..3000u32 {
        let world = Fixture::new(
            u64::from(i),
            vec![entity(i, at_x(0.0), None, vec![all(0, &[1])])],
        );
        tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
    }
    assert!(
        client.tombstones() <= STALE_WINDOW as usize + 1,
        "{} tombstones",
        client.tombstones()
    );
    assert_eq!(client.despawned_at(NetId(0)), None, "long forgotten");
    assert!(client.despawned_at(NetId(2997)).is_some());

    let before = snapshot_of(&client);
    client.apply(&first).unwrap();
    assert_eq!(
        snapshot_of(&client),
        before,
        "a stale packet changes nothing"
    );
    assert!(client.take_acks().is_empty(), "and is not acknowledged");
    assert!(client.last_changes().spawned.is_empty());
}

fn named(
    id: u32,
    archetype: String,
    props: Vec<concordia_replication::ReplicatedProperty>,
) -> ReplicatedEntity {
    ReplicatedEntity {
        archetype,
        ..entity(id, at_x(0.0), Some(0), props)
    }
}

#[test]
fn archetypes_over_the_cap_are_refused_with_the_entity_named() {
    let mut r = replicator(&[C0], 1200);
    let ok = Fixture::new(0, vec![named(1, "a".repeat(MAX_ARCHETYPE_BYTES), vec![])]);
    assert!(r.build_packet(C0, &ok, &AlwaysRelevant).is_ok());
    let long = Fixture::new(
        0,
        vec![named(2, "a".repeat(MAX_ARCHETYPE_BYTES + 1), vec![])],
    );
    match r.build_packet(C0, &long, &AlwaysRelevant) {
        Err(ReplicationError::Invalid(message)) => {
            assert!(
                message.contains("NetId(2)") && message.contains("255"),
                "{message}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_long_archetype_on_a_small_budget_spawns_alone_then_its_properties_follow() {
    let mut r = replicator(&[C0], 64);
    let mut client = ClientReplica::new();
    let long = "prefabs/enemies/".to_owned() + &"x".repeat(120);
    let world = Fixture::new(
        0,
        vec![
            named(1, long.clone(), vec![all(0, &[1; 10]), all(1, &[2; 10])]),
            entity(2, at_x(500.0), None, vec![all(0, &[3])]),
        ],
    );
    let first = tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
    assert!(first.len() > 64, "only a lone spawn may exceed the budget");
    assert_eq!(
        decode(&first).records,
        vec![Rec::Spawn {
            id: 1,
            archetype: long.clone(),
            props: vec![],
        }]
    );
    for _ in 0..4 {
        let p = tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
        assert!(p.len() <= 64, "{} bytes", p.len());
    }
    let e = client.entity(NetId(1)).unwrap();
    assert_eq!(e.archetype(), long);
    assert_eq!(e.property(PropertyId(1)).unwrap().as_ref(), &[2; 10]);
    assert!(client.entity(NetId(2)).is_some());
}

#[test]
fn explain_says_why_an_entity_is_or_is_not_sent() {
    let rule = Distance::new(10.0).unwrap();
    let world = Fixture::new(
        0,
        vec![
            entity(1, at_x(3.0), None, vec![all(0, &[1])]),
            entity(2, at_x(40.0), None, vec![all(0, &[2])]),
        ],
    );
    let mut r = replicator(&[C0], 256);
    assert_eq!(r.explain(C0, NetId(1), &rule).unwrap(), Visibility::Unknown);
    let mut client = ClientReplica::new();
    tick_lossless(&mut r, C0, &mut client, &world, &rule);
    assert_eq!(r.explain(C0, NetId(1), &rule).unwrap(), Visibility::Sent);
    assert_eq!(
        r.explain(C0, NetId(2), &rule).unwrap(),
        Visibility::NotRelevant {
            distance: 40.0,
            radius: Some(10.0)
        }
    );
    assert_eq!(r.explain(C0, NetId(9), &rule).unwrap(), Visibility::Unknown);
    assert!(matches!(
        r.explain(ConnectionId(7), NetId(1), &rule),
        Err(ReplicationError::UnknownConnection(_))
    ));
    assert_eq!(
        r.explain(C0, NetId(2), &AlwaysRelevant).unwrap(),
        Visibility::NotRelevant {
            distance: 40.0,
            radius: None
        },
        "a rule without a radius reports none"
    );
}

#[test]
fn explain_reports_starved_and_over_budget_entities() {
    let world = |tick: u64| {
        let v = [tick as u8; 30];
        Fixture::new(
            tick,
            vec![
                entity(1, at_x(0.0), None, vec![all(0, &v)]),
                entity(2, at_x(1000.0), None, vec![all(0, &v)]),
                entity(3, at_x(0.0), None, vec![all(0, &[0; 4])]),
            ],
        )
    };
    let mut r = replicator(&[C0], 64);
    let mut client = ClientReplica::new();
    for t in 0..6 {
        tick_lossless(&mut r, C0, &mut client, &world(t), &AlwaysRelevant);
    }
    let mut starved = 0;
    for t in 6..12 {
        tick_lossless(&mut r, C0, &mut client, &world(t), &AlwaysRelevant);
        for id in [1, 2] {
            if let Visibility::Starved { priority } =
                r.explain(C0, NetId(id), &AlwaysRelevant).unwrap()
            {
                assert!(priority > 0.0);
                starved += 1;
            }
        }
    }
    assert!(starved >= 6, "one of the two waits every tick: {starved}");

    // A value bigger than the whole budget can never be sent once the entity is live.
    let mut huge = world(12);
    huge.entity_mut(3).properties[0].value = Bytes::from(vec![5; 100]);
    tick_lossless(&mut r, C0, &mut client, &huge, &AlwaysRelevant);
    assert_eq!(
        r.explain(C0, NetId(3), &AlwaysRelevant).unwrap(),
        Visibility::OverBudget
    );
}

#[test]
fn explain_reports_dormant_entities_once_their_changes_are_acknowledged() {
    let mut r = replicator(&[C0], 256).with_dormancy(3);
    assert_eq!(r.dormancy(), 3);
    let mut client = ClientReplica::new();
    let world = |tick| Fixture::new(tick, vec![entity(1, at_x(0.0), None, vec![all(0, &[1])])]);
    for t in 0..2 {
        tick_lossless(&mut r, C0, &mut client, &world(t), &AlwaysRelevant);
    }
    assert_eq!(
        r.explain(C0, NetId(1), &AlwaysRelevant).unwrap(),
        Visibility::Sent
    );
    for t in 2..6 {
        let p = tick_lossless(&mut r, C0, &mut client, &world(t), &AlwaysRelevant);
        assert!(decode(&p).records.is_empty());
    }
    assert_eq!(
        r.explain(C0, NetId(1), &AlwaysRelevant).unwrap(),
        Visibility::Dormant
    );
    let mut woke = world(6);
    woke.entity_mut(1).properties[0].value = Bytes::from_static(&[2]);
    let p = tick_lossless(&mut r, C0, &mut client, &woke, &AlwaysRelevant);
    assert_eq!(record_ids(&p), vec![1], "a change wakes it");
    r.set_dormancy(0);
    for t in 7..20 {
        tick_lossless(&mut r, C0, &mut client, &woke_at(t), &AlwaysRelevant);
    }
    assert_eq!(
        r.explain(C0, NetId(1), &AlwaysRelevant).unwrap(),
        Visibility::Sent
    );
}

fn woke_at(tick: u64) -> Fixture {
    Fixture::new(tick, vec![entity(1, at_x(0.0), None, vec![all(0, &[2])])])
}

#[test]
fn a_dormant_entity_still_spawns_for_a_new_connection() {
    let mut r = replicator(&[C0], 256).with_dormancy(2);
    let mut c0 = ClientReplica::new();
    let world = |tick| Fixture::new(tick, vec![entity(1, at_x(0.0), None, vec![all(0, &[1])])]);
    for t in 0..10 {
        tick_lossless(&mut r, C0, &mut c0, &world(t), &AlwaysRelevant);
    }
    r.add_connection(C1, Budget::new(256).unwrap(), [0.0; 3])
        .unwrap();
    let mut c1 = ClientReplica::new();
    let p = tick_lossless(&mut r, C1, &mut c1, &world(10), &AlwaysRelevant);
    assert_eq!(record_ids(&p), vec![1]);
    assert_eq!(
        c1.entity(NetId(1))
            .unwrap()
            .property(PropertyId(0))
            .unwrap()
            .as_ref(),
        &[1]
    );
}

#[test]
fn acked_baseline_lists_only_live_entities_in_order() {
    let world = Fixture::new(
        0,
        vec![
            entity(2, at_x(0.0), None, vec![all(0, &[20]), all(1, &[21])]),
            entity(1, at_x(0.0), None, vec![all(0, &[10])]),
        ],
    );
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    let p = r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    assert!(
        r.acked_baseline(C0).unwrap().is_empty(),
        "nothing acknowledged yet"
    );
    let seq = client.apply(&p).unwrap().sequence;
    ack_all(&mut r, C0, &mut client);
    let baseline: Vec<_> = r
        .acked_baseline(C0)
        .unwrap()
        .into_iter()
        .map(|(n, p, s, v)| (n.0, p.0, s, v.to_vec()))
        .collect();
    assert_eq!(
        baseline,
        vec![
            (1, 0, seq, vec![10]),
            (2, 0, seq, vec![20]),
            (2, 1, seq, vec![21]),
        ]
    );
    assert!(r.acked_baseline(ConnectionId(9)).is_err());
}

#[test]
fn last_changes_list_what_each_packet_did() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    let two = Fixture::new(
        0,
        vec![
            entity(1, at_x(0.0), None, vec![all(0, &[1])]),
            entity(2, at_x(0.0), None, vec![all(0, &[2])]),
        ],
    );
    tick_lossless(&mut r, C0, &mut client, &two, &AlwaysRelevant);
    assert_eq!(client.last_changes().spawned, vec![NetId(1), NetId(2)]);

    let mut changed = two.clone();
    changed.entity_mut(1).properties[0].value = Bytes::from_static(&[9]);
    let update = tick_lossless(&mut r, C0, &mut client, &changed, &AlwaysRelevant);
    let c = client.last_changes();
    assert_eq!((c.spawned.len(), c.updated.clone()), (0, vec![NetId(1)]));
    client.apply(&update).unwrap();
    assert!(
        client.last_changes().updated.is_empty(),
        "a repeat changes nothing"
    );

    let one = Fixture::new(0, vec![changed.entities[0].clone()]);
    let gone = tick_lossless(&mut r, C0, &mut client, &one, &AlwaysRelevant);
    assert_eq!(client.last_changes().despawned, vec![NetId(2)]);
    assert_eq!(client.despawned_at(NetId(2)), Some(decode(&gone).sequence));
}

#[test]
fn the_last_breakdown_adds_up_to_the_packet() {
    let mut r = replicator(&[C0], 256);
    assert!(r.last_breakdown(C0).unwrap().is_none());
    let world = Fixture::new(
        4,
        vec![
            entity(1, at_x(0.0), None, vec![all(0, &[1; 5]), all(1, &[2; 7])]),
            entity(2, at_x(1.0), None, vec![all(0, &[3])]),
        ],
    );
    let packet = r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    let b = r.last_breakdown(C0).unwrap().unwrap().clone();
    assert_eq!((b.tick, b.total_bytes as usize), (4, packet.len()));
    let records: u32 = b.entities.iter().map(|e| e.bytes).sum();
    assert_eq!(b.overhead_bytes + records, b.total_bytes);
    assert_eq!(b.entities[0].kind, RecordKind::Spawn);
    assert_eq!(b.entities[0].archetype, "Goblin");
    let props: Vec<(u16, u32)> = b.entities[0]
        .properties
        .iter()
        .map(|p| (p.id.0, p.bytes))
        .collect();
    assert_eq!(props, vec![(0, 7), (1, 9)], "id, length and value bytes");
    assert!(r.last_breakdown(ConnectionId(5)).is_err());
}

#[test]
fn the_grid_finds_nearby_ids_and_matches_a_full_scan() {
    assert!(SpatialGrid::new(0.0).is_err());
    assert!(SpatialGrid::new(f32::NAN).is_err());
    let mut grid = SpatialGrid::new(10.0).unwrap();
    grid.insert(NetId(1), [1.0, 99.0, 1.0]);
    grid.insert(NetId(2), [15.0, 0.0, 0.0]);
    grid.insert(NetId(3), [-15.0, 0.0, -15.0]);
    grid.insert(NetId(4), [f32::NAN, 0.0, 0.0]);
    let near: Vec<u32> = grid
        .around([0.0; 3], 5.0)
        .into_iter()
        .map(|n| n.0)
        .collect();
    assert_eq!(near, vec![1]);
    let wider: Vec<u32> = grid
        .around([0.0; 3], 16.0)
        .into_iter()
        .map(|n| n.0)
        .collect();
    assert_eq!(
        wider,
        vec![1, 2, 3],
        "cells overlapping the square, a superset"
    );
    assert!(grid.around([f32::NAN, 0.0, 0.0], 5.0).is_empty());

    // The replicator's grid path gives exactly what the distance rule says.
    let mut rng = Rng::new(5);
    let entities: Vec<ReplicatedEntity> = (0..300)
        .map(|i| {
            let at = [
                rng.below(400) as f32 - 200.0,
                0.0,
                rng.below(400) as f32 - 200.0,
            ];
            let owner = (i % 50 == 0).then_some(0);
            entity(i, at, owner, vec![all(0, &[1])])
        })
        .collect();
    let rule = Distance::new(30.0).unwrap();
    let mut r = Replicator::new();
    r.add_connection(C0, Budget::new(100_000).unwrap(), [10.0, 0.0, -20.0])
        .unwrap();
    r.build_packet(C0, &Fixture::new(0, entities.clone()), &rule)
        .unwrap();
    let expected: Vec<NetId> = entities
        .iter()
        .filter(|e| concordia_replication::Relevance::is_relevant(&rule, C0, [10.0, 0.0, -20.0], e))
        .map(|e| e.id)
        .collect();
    assert_eq!(r.relevant_entities(C0).unwrap(), expected);
}
