//! Convergence under loss, reordering, duplication and lost acks (M22 22.1d).

mod common;

use common::*;
use concordia_replication::relevance::{AlwaysRelevant, Distance};
use concordia_replication::snapshot::ClientReplica;
use concordia_replication::{
    ConnectionId, NetId, PropertyCondition, PropertyId, Relevance, ReplicatedEntity,
};

/// An entity as compared: id, archetype and properties.
type EntityView = (NetId, String, Vec<(PropertyId, Vec<u8>)>);

const SETTLE_TICK: u64 = 120;
const LAST_TICK: u64 = 420;

/// The world at `tick`: moving, changing, despawning and newly spawning entities, frozen
/// from `SETTLE_TICK` on.
fn scenario(tick: u64) -> Fixture {
    let t = tick.min(SETTLE_TICK);
    let mut entities: Vec<ReplicatedEntity> = (0..12u32)
        .filter(|i| !(t > 60 && i.is_multiple_of(5)))
        .map(|i| moving_entity(i, t))
        .collect();
    if t > 40 {
        entities.extend((100..104u32).map(|i| moving_entity(i, t)));
    }
    Fixture::new(tick, entities)
}

fn moving_entity(i: u32, t: u64) -> ReplicatedEntity {
    let sway = ((t + u64::from(i)) % 40) as f32 * 2.0;
    let owner = match i {
        1 => Some(0),
        2 => Some(1),
        _ => None,
    };
    let v = (t / 3) as u8 ^ i as u8;
    entity(
        i,
        at_x(i as f32 * 6.0 + sway - 20.0),
        owner,
        vec![
            all(0, &[v; 8]),
            prop(1, &[i as u8, 7], PropertyCondition::InitialOnly),
            prop(2, &[v, 1], PropertyCondition::OwnerOnly),
            prop(3, &[v, 2], PropertyCondition::SkipOwner),
        ],
    )
}

/// What `connection` should end up holding: relevant entities, visible properties only.
fn expected(
    world: &Fixture,
    connection: ConnectionId,
    relevance: &dyn Relevance,
) -> Vec<EntityView> {
    world
        .entities
        .iter()
        .filter(|e| relevance.is_relevant(connection, [0.0; 3], e))
        .map(|e| {
            let is_owner = e.owner == Some(connection);
            let props = e
                .properties
                .iter()
                .filter(|p| match p.condition {
                    PropertyCondition::OwnerOnly => is_owner,
                    PropertyCondition::SkipOwner => !is_owner,
                    _ => true,
                })
                .map(|p| (p.id, p.value.to_vec()))
                .collect();
            (e.id, e.archetype.clone(), props)
        })
        .collect()
}

fn actual(client: &ClientReplica) -> Vec<EntityView> {
    client
        .entities()
        .map(|(id, e)| {
            let props = e.properties().map(|(p, v)| (p, v.to_vec())).collect();
            (id, e.archetype().to_string(), props)
        })
        .collect()
}

/// Runs the lossy link for one seed and returns the client.
fn run_lossy(seed: u64, relevance: &dyn Relevance) -> ClientReplica {
    let mut rng = Rng::new(seed);
    let mut r = replicator(&[C0], 200);
    let mut client = ClientReplica::new();
    let mut in_flight: Vec<Vec<u8>> = Vec::new();
    for tick in 0..=LAST_TICK {
        let world = scenario(tick);
        let packet = r.build_packet(C0, &world, relevance).unwrap();
        assert!(packet.len() <= 200);
        if !rng.chance(30) {
            if rng.chance(5) {
                in_flight.push(packet.clone());
            }
            in_flight.push(packet);
        }
        deliver_some(&mut rng, &mut in_flight, &mut client);
        for seq in client.take_acks() {
            if !rng.chance(30) {
                r.ack(C0, seq).unwrap();
            }
        }
    }
    // Whatever is still in flight is stale; it must not undo the newer state.
    in_flight.reverse();
    for p in in_flight {
        client.apply(&p).unwrap();
    }
    client
}

/// Delivers each in-flight packet with even odds, in a shuffled order (late packets reorder).
fn deliver_some(rng: &mut Rng, in_flight: &mut Vec<Vec<u8>>, client: &mut ClientReplica) {
    let mut kept = Vec::new();
    let mut delivered = Vec::new();
    for p in in_flight.drain(..) {
        if rng.chance(50) {
            delivered.push(p);
        } else {
            kept.push(p);
        }
    }
    while !delivered.is_empty() {
        let i = rng.below(delivered.len() as u64) as usize;
        client.apply(&delivered.swap_remove(i)).unwrap();
    }
    *in_flight = kept;
}

#[test]
fn a_client_converges_to_the_server_state_under_loss() {
    let relevance = Distance::new(50.0).unwrap();
    let final_world = scenario(LAST_TICK);
    let want = expected(&final_world, C0, &relevance);
    assert!(want.len() >= 5, "the scenario should keep several entities");
    for seed in 0..8 {
        let client = run_lossy(seed, &relevance);
        assert_eq!(actual(&client), want, "seed {seed} did not converge");
    }
}

#[test]
fn a_client_converges_with_every_entity_relevant_under_loss() {
    let final_world = scenario(LAST_TICK);
    let want = expected(&final_world, C0, &AlwaysRelevant);
    for seed in 100..104 {
        let client = run_lossy(seed, &AlwaysRelevant);
        assert_eq!(actual(&client), want, "seed {seed} did not converge");
    }
}

#[test]
fn duplicated_and_reordered_packets_end_in_the_newest_state() {
    let mut r = replicator(&[C0], 512);
    let packets: Vec<Vec<u8>> = (0..20u64)
        .map(|t| {
            let world = Fixture::new(
                t,
                vec![entity(1, at_x(0.0), None, vec![all(0, &[t as u8])])],
            );
            r.build_packet(C0, &world, &AlwaysRelevant).unwrap()
        })
        .collect();
    let mut forward = ClientReplica::new();
    for p in &packets {
        forward.apply(p).unwrap();
    }
    let mut shuffled = ClientReplica::new();
    for p in packets
        .iter()
        .rev()
        .chain(packets.iter())
        .chain(packets.iter().rev())
    {
        shuffled.apply(p).unwrap();
    }
    assert_eq!(snapshot_of(&shuffled), snapshot_of(&forward));
    let e = forward.entity(NetId(1)).unwrap();
    assert_eq!(e.property(PropertyId(0)).unwrap().as_ref(), &[19u8]);
    assert_eq!(forward.newest().unwrap().sequence, 19);
    assert_eq!(shuffled.newest().unwrap().tick, 19);
}

#[test]
fn a_late_spawn_does_not_resurrect_a_despawned_entity() {
    let mut r = replicator(&[C0], 512);
    let present = Fixture::new(0, vec![entity(1, at_x(0.0), None, vec![all(0, &[1])])]);
    let spawn = r.build_packet(C0, &present, &AlwaysRelevant).unwrap();
    r.ack(C0, 0).unwrap();
    let gone = Fixture::new(1, vec![]);
    let despawn = r.build_packet(C0, &gone, &AlwaysRelevant).unwrap();
    assert_eq!(decode(&despawn).records, vec![Rec::Despawn { id: 1 }]);

    let mut client = ClientReplica::new();
    client.apply(&despawn).unwrap();
    client.apply(&spawn).unwrap();
    assert!(client.entity(NetId(1)).is_none());
    assert_eq!(client.take_acks(), vec![1, 0]);
}
