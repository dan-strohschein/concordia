//! Relevance: built-in rules, spawning on entering and despawning on leaving (M22 22.1d).

mod common;

use common::*;
use concordia_replication::relevance::{
    AlwaysRelevant, AnyOf, CustomRelevance, Distance, OwnerOnly,
};
use concordia_replication::snapshot::ClientReplica;
use concordia_replication::{
    ConnectionId, NetId, PropertyCondition, PropertyId, Relevance, ReplicatedEntity,
    ReplicationError,
};

fn two_entities(x1: f32, x2: f32) -> Fixture {
    Fixture::new(
        0,
        vec![
            entity(1, at_x(x1), None, vec![all(0, &[1])]),
            entity(2, at_x(x2), None, vec![all(0, &[2])]),
        ],
    )
}

fn client_ids(client: &ClientReplica) -> Vec<u32> {
    client.entities().map(|(id, _)| id.0).collect()
}

fn sorted(mut recs: Vec<Rec>) -> Vec<Rec> {
    recs.sort_by_key(Rec::id);
    recs
}

#[test]
fn irrelevant_entities_are_not_sent_and_are_despawned_on_leaving_relevance() {
    let near = Distance::new(50.0).unwrap();
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();

    let first = tick_lossless(&mut r, C0, &mut client, &two_entities(10.0, 200.0), &near);
    assert_eq!(record_ids(&first), vec![1], "the far entity was sent");
    assert_eq!(client_ids(&client), vec![1]);
    assert_eq!(r.relevant_entities(C0).unwrap(), vec![NetId(1)]);

    let swapped = two_entities(300.0, 20.0);
    let second = tick_lossless(&mut r, C0, &mut client, &swapped, &near);
    assert_eq!(
        sorted(decode(&second).records),
        vec![
            Rec::Despawn { id: 1 },
            Rec::Spawn {
                id: 2,
                archetype: "Goblin".into(),
                props: vec![(0, vec![2])],
            },
        ]
    );
    assert_eq!(client_ids(&client), vec![2]);
    assert_eq!(r.relevant_entities(C0).unwrap(), vec![NetId(2)]);

    let quiet = tick_lossless(&mut r, C0, &mut client, &swapped, &near);
    assert!(
        decode(&quiet).records.is_empty(),
        "the despawn was resent after its ack"
    );

    r.set_viewer(C0, at_x(300.0)).unwrap();
    let moved = tick_lossless(&mut r, C0, &mut client, &swapped, &near);
    let kinds: Vec<(u32, bool)> = sorted(decode(&moved).records)
        .iter()
        .map(|rec| (rec.id(), matches!(rec, Rec::Spawn { .. })))
        .collect();
    assert_eq!(kinds, vec![(1, true), (2, false)]);
    assert_eq!(client_ids(&client), vec![1]);
}

#[test]
fn a_despawn_is_resent_until_acknowledged() {
    let near = Distance::new(50.0).unwrap();
    let mut r = replicator(&[C0], 256);
    r.build_packet(C0, &two_entities(0.0, 500.0), &near)
        .unwrap();
    r.ack(C0, 0).unwrap();

    let away = two_entities(500.0, 500.0);
    let lost = decode(&r.build_packet(C0, &away, &near).unwrap());
    let again = decode(&r.build_packet(C0, &away, &near).unwrap());
    assert_eq!(lost.records, vec![Rec::Despawn { id: 1 }]);
    assert_eq!(again.records, vec![Rec::Despawn { id: 1 }]);
    assert!(r.relevant_entities(C0).unwrap().is_empty());

    r.ack(C0, again.sequence).unwrap();
    let after = decode(&r.build_packet(C0, &away, &near).unwrap());
    assert!(after.records.is_empty());
}

#[test]
fn removed_entities_are_despawned() {
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    tick_lossless(
        &mut r,
        C0,
        &mut client,
        &two_entities(0.0, 0.0),
        &AlwaysRelevant,
    );
    assert_eq!(client_ids(&client), vec![1, 2]);

    let mut world = two_entities(0.0, 0.0);
    world.entities.retain(|e| e.id != NetId(1));
    let packet = tick_lossless(&mut r, C0, &mut client, &world, &AlwaysRelevant);
    assert_eq!(decode(&packet).records, vec![Rec::Despawn { id: 1 }]);
    assert_eq!(client_ids(&client), vec![2]);
}

#[test]
fn an_entity_that_returns_is_spawned_again_with_its_initial_properties() {
    let near = Distance::new(50.0).unwrap();
    let mut r = replicator(&[C0], 256);
    let mut client = ClientReplica::new();
    let world_at = |x: f32| {
        Fixture::new(
            0,
            vec![entity(
                1,
                at_x(x),
                None,
                vec![all(0, &[1]), prop(1, &[9], PropertyCondition::InitialOnly)],
            )],
        )
    };
    tick_lossless(&mut r, C0, &mut client, &world_at(0.0), &near);
    tick_lossless(&mut r, C0, &mut client, &world_at(500.0), &near);
    assert!(client.is_empty());

    let back = tick_lossless(&mut r, C0, &mut client, &world_at(5.0), &near);
    assert_eq!(
        decode(&back).records,
        vec![Rec::Spawn {
            id: 1,
            archetype: "Goblin".into(),
            props: vec![(0, vec![1]), (1, vec![9])],
        }]
    );
    let e = client.entity(NetId(1)).unwrap();
    assert_eq!(e.property(PropertyId(1)).unwrap().as_ref(), &[9]);
}

#[test]
fn owner_only_relevance_sends_entities_only_to_their_owner() {
    let mut r = replicator(&[C0, C1], 256);
    let world = Fixture::new(
        0,
        vec![
            entity(1, at_x(0.0), Some(0), vec![all(0, &[1])]),
            entity(2, at_x(0.0), Some(1), vec![all(0, &[2])]),
            entity(3, at_x(0.0), None, vec![all(0, &[3])]),
        ],
    );
    assert_eq!(
        record_ids(&r.build_packet(C0, &world, &OwnerOnly).unwrap()),
        vec![1]
    );
    assert_eq!(
        record_ids(&r.build_packet(C1, &world, &OwnerOnly).unwrap()),
        vec![2]
    );
}

#[test]
fn distance_relevance_includes_the_owner_and_skips_non_finite_positions() {
    let rule = Distance::new(10.0).unwrap();
    assert_eq!(rule.radius(), 10.0);
    let far_owned = entity(1, at_x(1000.0), Some(0), vec![]);
    let far = entity(2, at_x(1000.0), None, vec![]);
    let edge = entity(3, at_x(10.0), None, vec![]);
    let nan = entity(4, [f32::NAN, 0.0, 0.0], None, vec![]);
    assert!(rule.is_relevant(C0, [0.0; 3], &far_owned));
    assert!(!rule.is_relevant(C1, [0.0; 3], &far_owned));
    assert!(!rule.is_relevant(C0, [0.0; 3], &far));
    assert!(rule.is_relevant(C0, [0.0; 3], &edge));
    assert!(!rule.is_relevant(C0, [0.0; 3], &nan));
}

#[test]
fn a_distance_radius_must_be_finite_and_above_zero() {
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            matches!(Distance::new(bad), Err(ReplicationError::Invalid(_))),
            "radius {bad} was accepted"
        );
    }
}

#[test]
fn any_of_and_custom_rules_combine() {
    let even = CustomRelevance::new(|_: ConnectionId, _: [f32; 3], e: &ReplicatedEntity| {
        e.id.0.is_multiple_of(2)
    });
    let rule = AnyOf::new(vec![Box::new(even), Box::new(OwnerOnly)]);
    let owned_odd = entity(1, at_x(0.0), Some(0), vec![]);
    let even_unowned = entity(2, at_x(0.0), None, vec![]);
    let odd_unowned = entity(3, at_x(0.0), None, vec![]);
    assert!(rule.is_relevant(C0, [0.0; 3], &owned_odd));
    assert!(rule.is_relevant(C0, [0.0; 3], &even_unowned));
    assert!(!rule.is_relevant(C0, [0.0; 3], &odd_unowned));
    assert!(!AnyOf::new(vec![]).is_relevant(C0, [0.0; 3], &even_unowned));
}
