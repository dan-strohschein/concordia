//! Deltas against the acknowledged baseline, quantized baselines and property conditions
//! (M22 22.1d).

mod common;

use bytes::Bytes;
use common::*;
use concordia_net_wire::{Quantize, codec};
use concordia_replication::relevance::AlwaysRelevant;
use concordia_replication::snapshot::ClientReplica;
use concordia_replication::{NetId, PropertyCondition, PropertyId};

fn three_props() -> Fixture {
    Fixture::new(
        0,
        vec![entity(
            1,
            at_x(0.0),
            None,
            vec![all(0, &[1; 4]), all(1, &[2; 4]), all(2, &[3; 4])],
        )],
    )
}

fn set(world: &mut Fixture, id: u32, prop: usize, value: &[u8]) {
    world.entity_mut(id).properties[prop].value = Bytes::copy_from_slice(value);
}

#[test]
fn only_changed_properties_are_sent() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    let mut world = three_props();

    let first = decode(&tick_lossless(
        &mut r,
        C0,
        &mut client,
        &world,
        &AlwaysRelevant,
    ));
    assert_eq!(
        first.records,
        vec![Rec::Spawn {
            id: 1,
            archetype: "Goblin".into(),
            props: vec![(0, vec![1; 4]), (1, vec![2; 4]), (2, vec![3; 4])],
        }]
    );

    world.tick = 1;
    let quiet = decode(&tick_lossless(
        &mut r,
        C0,
        &mut client,
        &world,
        &AlwaysRelevant,
    ));
    assert!(quiet.records.is_empty(), "nothing changed: {quiet:?}");

    world.tick = 2;
    set(&mut world, 1, 1, &[9; 4]);
    let delta = decode(&tick_lossless(
        &mut r,
        C0,
        &mut client,
        &world,
        &AlwaysRelevant,
    ));
    assert_eq!(
        delta.records,
        vec![Rec::Update {
            id: 1,
            props: vec![(1, vec![9; 4])],
        }]
    );
    let e = client.entity(NetId(1)).unwrap();
    assert_eq!(e.property(PropertyId(0)).unwrap().as_ref(), &[1; 4]);
    assert_eq!(e.property(PropertyId(1)).unwrap().as_ref(), &[9; 4]);
    assert_eq!(e.property(PropertyId(2)).unwrap().as_ref(), &[3; 4]);
}

#[test]
fn unacknowledged_changes_are_resent_until_acknowledged() {
    let mut r = replicator(&[C0], 256);
    let mut world = three_props();
    r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    r.ack(C0, 0).unwrap();

    set(&mut world, 1, 0, &[5; 4]);
    let lost = decode(&r.build_packet(C0, &world, &AlwaysRelevant).unwrap());
    let again = decode(&r.build_packet(C0, &world, &AlwaysRelevant).unwrap());
    let change = vec![Rec::Update {
        id: 1,
        props: vec![(0, vec![5; 4])],
    }];
    assert_eq!(lost.records, change);
    assert_eq!(again.records, change);
    assert_eq!((lost.sequence, again.sequence), (1, 2));

    r.ack(C0, again.sequence).unwrap();
    r.ack(C0, lost.sequence).unwrap();
    let after = decode(&r.build_packet(C0, &world, &AlwaysRelevant).unwrap());
    assert!(after.records.is_empty(), "{after:?}");
}

#[test]
fn an_unacknowledged_spawn_is_resent_whole() {
    let mut r = replicator(&[C0], 256);
    let world = three_props();
    let a = decode(&r.build_packet(C0, &world, &AlwaysRelevant).unwrap());
    let b = decode(&r.build_packet(C0, &world, &AlwaysRelevant).unwrap());
    assert!(matches!(a.records[..], [Rec::Spawn { .. }]));
    assert_eq!(a.records, b.records);
}

fn float_world(value: f32, rule: Quantize) -> Fixture {
    let mut p = all(0, &value.to_le_bytes());
    p.quantize = rule;
    Fixture::new(0, vec![entity(1, at_x(0.0), None, vec![p])])
}

#[test]
fn quantized_jitter_is_not_resent() {
    let rule = Quantize::Range {
        min: 0.0,
        max: 10.0,
        bits: 8,
    };
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    tick_lossless(
        &mut r,
        C0,
        &mut client,
        &float_world(4.0, rule),
        &AlwaysRelevant,
    );

    let jitter = tick_lossless(
        &mut r,
        C0,
        &mut client,
        &float_world(4.001, rule),
        &AlwaysRelevant,
    );
    assert!(
        decode(&jitter).records.is_empty(),
        "jitter inside one step was resent"
    );

    let moved = tick_lossless(
        &mut r,
        C0,
        &mut client,
        &float_world(7.0, rule),
        &AlwaysRelevant,
    );
    let quantized = codec::round_trip(&7.0f32.to_le_bytes(), rule).unwrap();
    assert_eq!(
        decode(&moved).records,
        vec![Rec::Update {
            id: 1,
            props: vec![(0, quantized.clone())],
        }]
    );
    let got = client
        .entity(NetId(1))
        .unwrap()
        .property(PropertyId(0))
        .unwrap();
    assert_eq!(got.as_ref(), quantized.as_slice());
}

fn conditioned(owner: Option<u32>) -> Fixture {
    Fixture::new(
        0,
        vec![entity(
            1,
            at_x(0.0),
            owner,
            vec![
                all(0, &[0]),
                prop(1, &[1], PropertyCondition::OwnerOnly),
                prop(2, &[2], PropertyCondition::SkipOwner),
                prop(3, &[3], PropertyCondition::InitialOnly),
            ],
        )],
    )
}

fn spawn_props(packet: &[u8]) -> Vec<u16> {
    match &decode(packet).records[..] {
        [Rec::Spawn { props, .. }] => props.iter().map(|(id, _)| *id).collect(),
        other => panic!("expected one spawn, got {other:?}"),
    }
}

#[test]
fn owner_only_and_skip_owner_properties_reach_the_right_connections() {
    let mut r = replicator(&[C0, C1], 256);
    let world = conditioned(Some(0));
    let owner = r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
    let other = r.build_packet(C1, &world, &AlwaysRelevant).unwrap();
    assert_eq!(spawn_props(&owner), vec![0, 1, 3]);
    assert_eq!(spawn_props(&other), vec![0, 2, 3]);

    let mut unowned = replicator(&[C0], 256);
    let p = unowned
        .build_packet(C0, &conditioned(None), &AlwaysRelevant)
        .unwrap();
    assert_eq!(spawn_props(&p), vec![0, 2, 3]);
}

#[test]
fn owner_only_and_skip_owner_changes_follow_their_conditions() {
    let mut r = replicator(&[C0, C1], 256);
    let mut c0 = ClientReplica::new();
    let mut c1 = ClientReplica::new();
    let mut world = conditioned(Some(0));
    tick_lossless(&mut r, C0, &mut c0, &world, &AlwaysRelevant);
    tick_lossless(&mut r, C1, &mut c1, &world, &AlwaysRelevant);

    set(&mut world, 1, 1, &[11]);
    set(&mut world, 1, 2, &[22]);
    let to_owner = tick_lossless(&mut r, C0, &mut c0, &world, &AlwaysRelevant);
    let to_other = tick_lossless(&mut r, C1, &mut c1, &world, &AlwaysRelevant);
    assert_eq!(
        decode(&to_owner).records,
        vec![Rec::Update {
            id: 1,
            props: vec![(1, vec![11])]
        }]
    );
    assert_eq!(
        decode(&to_other).records,
        vec![Rec::Update {
            id: 1,
            props: vec![(2, vec![22])]
        }]
    );
    assert!(
        c0.entity(NetId(1))
            .unwrap()
            .property(PropertyId(2))
            .is_none()
    );
    assert!(
        c1.entity(NetId(1))
            .unwrap()
            .property(PropertyId(1))
            .is_none()
    );
}

#[test]
fn initial_only_properties_are_sent_only_in_the_spawn() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    let mut world = conditioned(None);
    tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);

    set(&mut world, 1, 3, &[33]);
    let after = tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
    assert!(
        decode(&after).records.is_empty(),
        "initial-only change was sent"
    );
    let e = client.entity(NetId(1)).unwrap();
    assert_eq!(e.property(PropertyId(3)).unwrap().as_ref(), &[3]);
}

#[test]
fn a_value_that_changes_back_replaces_the_one_in_between() {
    // The client took the middle value, and its ack is late or lost.
    for ack_arrives in [false, true] {
        let mut r = replicator(&[C0], 256);
        let mut client = ClientReplica::new();
        let mut world = three_props();
        tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
        set(&mut world, 1, 0, &[9; 4]);
        client
            .apply(&r.build_packet(C0, &world, &AlwaysRelevant).unwrap())
            .unwrap();
        let late = client.take_acks();
        set(&mut world, 1, 0, &[1; 4]);
        // Lost, then delivered: it is sent until acknowledged.
        r.build_packet(C0, &world, &AlwaysRelevant).unwrap();
        if ack_arrives {
            late.iter().for_each(|s| r.ack(C0, *s).unwrap());
        }
        tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
        let entity = client.entity(NetId(1)).unwrap();
        assert_eq!(entity.property(PropertyId(0)).unwrap().as_ref(), [1; 4]);
        let quiet = decode(&r.build_packet(C0, &world, &AlwaysRelevant).unwrap());
        assert!(quiet.records.is_empty(), "acknowledged: {quiet:?}");
    }
}
