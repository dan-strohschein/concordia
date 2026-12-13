//! 22.2e: world-hash checkpoints across the network. A client checks its replica against what the
//! server says it acknowledged, and its world against its replica; the first difference goes
//! back to the server, which keeps it in `NetMismatches`.

#[path = "support/e.rs"]
mod support;

use concordia_net::session::PlayerId;
use concordia_net_engine::checks::{
    self, CheckEntry, Checkpoint, MAX_COMPONENT_NAME, MismatchKind, MismatchRecord, MismatchReport,
    NetMismatches,
};
use concordia_net_wire::BitWriter;
use concordia_replication::{NetId, PropertyId};
use concordia_terra::World;
use support::{CONN, Pipe, Pos, Session, TestResult, section};

fn report(entity: u32, component: &str) -> MismatchReport {
    MismatchReport {
        tick: 12,
        kind: MismatchKind::World,
        entity: NetId(entity),
        property: PropertyId(3),
        component: component.into(),
        differing: 2,
    }
}

fn entry(entity: u32, property: u16) -> CheckEntry {
    CheckEntry {
        entity: NetId(entity),
        property: PropertyId(property),
        sequence: 300,
        digest: 0x0123_4567_89ab_cdef,
    }
}

/// A pipe with two replicated entities, synced and acknowledged.
fn synced_pipe() -> (
    Pipe,
    concordia_core::id::EntityId,
    concordia_core::id::EntityId,
) {
    let mut pipe = Pipe::new();
    let a = pipe.spawn(1.0);
    let b = pipe.spawn(2.0);
    pipe.sync();
    pipe.sync();
    (pipe, a, b)
}

/// The checkpoint the pipe's server sends, with `edit` applied to its entries.
fn edited(pipe: &Pipe, edit: impl FnOnce(&mut Vec<CheckEntry>)) -> Vec<u8> {
    let mut checkpoint = checks::decode_checkpoint(&pipe.checkpoint()).expect("decodes");
    edit(&mut checkpoint.entries);
    checks::encode_checkpoint(&checkpoint)
        .expect("encodes")
        .to_vec()
}

#[test]
fn a_planted_mismatch_is_reported_with_the_component() {
    let mut s = Session::new(section(4), World::new());
    s.connect();
    s.until_pawns(20);
    for _ in 0..12 {
        s.tick(|_, _| {});
    }
    assert!(
        s.sim
            .world
            .resource::<NetMismatches>()
            .is_none_or(|m| m.is_empty()),
        "an honest client agrees with the server"
    );
    let player = s.clients[0].player().expect("joined");
    let pawn = s.clients[0].pawn().expect("pawn");
    let net = s.clients[0].driver.map().net(pawn).expect("pawn net id");
    s.clients[0]
        .sim
        .world
        .get_mut::<Pos>(pawn)
        .expect("client pos")
        .x = 99.0;
    for _ in 0..10 {
        s.tick(|_, _| {});
    }
    let mismatches = s
        .sim
        .world
        .resource::<NetMismatches>()
        .expect("the server stored the report");
    let first = mismatches.iter().next().expect("a report");
    assert_eq!(first.player, player);
    assert_eq!(first.report.kind, MismatchKind::World);
    assert_eq!(first.report.entity, net);
    assert!(
        first.report.component.contains("Pos"),
        "names the component: {:?}",
        first.report.component
    );
}

#[test]
fn an_agreeing_client_reports_nothing() {
    let (pipe, _, _) = synced_pipe();
    let checkpoint = checks::decode_checkpoint(&pipe.checkpoint()).expect("decodes");
    assert!(!checkpoint.entries.is_empty());
    assert_eq!(pipe.check(&pipe.checkpoint()), None);
}

#[test]
fn a_world_value_written_after_the_last_apply_is_reported() {
    let (mut pipe, a, _) = synced_pipe();
    let mirror = pipe.mirror(a);
    pipe.client.get_mut::<Pos>(mirror).expect("pos").x = -5.0;
    let found = pipe.check(&pipe.checkpoint()).expect("a mismatch");
    assert_eq!(found.kind, MismatchKind::World);
    assert_eq!(found.entity, pipe.server_map.net(a).expect("net"));
    assert!(found.component.contains("Pos"), "{:?}", found.component);
    assert_eq!(found.differing, 1);
}

#[test]
fn the_first_difference_is_the_lowest_entity_and_all_are_counted() {
    let (mut pipe, a, b) = synced_pipe();
    for e in [b, a] {
        let mirror = pipe.mirror(e);
        pipe.client.get_mut::<Pos>(mirror).expect("pos").x = 42.0;
    }
    let found = pipe.check(&pipe.checkpoint()).expect("a mismatch");
    let lowest = pipe
        .server_map
        .net(a)
        .min(pipe.server_map.net(b))
        .expect("net");
    assert_eq!(found.entity, lowest);
    assert_eq!(found.differing, 2);
}

#[test]
fn a_replica_value_with_another_digest_is_a_value_mismatch() {
    let (pipe, _, _) = synced_pipe();
    let bytes = edited(&pipe, |entries| entries[0].digest ^= 1);
    let found = pipe.check(&bytes).expect("a mismatch");
    assert_eq!(found.kind, MismatchKind::Value);
}

#[test]
fn an_acknowledged_value_the_replica_lacks_is_stale() {
    let (pipe, _, _) = synced_pipe();
    let bytes = edited(&pipe, |entries| entries[0].sequence += 1000);
    let found = pipe.check(&bytes).expect("a mismatch");
    assert_eq!(found.kind, MismatchKind::Stale);
}

#[test]
fn an_acknowledged_entity_the_replica_lacks_is_missing() {
    let (pipe, _, _) = synced_pipe();
    let bytes = edited(&pipe, |entries| {
        let mut ghost = entries[entries.len() - 1];
        ghost.entity = NetId(ghost.entity.0 + 100);
        entries.push(ghost);
    });
    let found = pipe.check(&bytes).expect("a mismatch");
    assert_eq!(found.kind, MismatchKind::MissingEntity);
    assert!(found.entity.0 >= 100);
}

#[test]
fn values_from_newer_packets_are_not_mismatches() {
    let (mut pipe, a, _) = synced_pipe();
    let old = pipe.checkpoint();
    pipe.server.get_mut::<Pos>(a).expect("pos").x = 8.0;
    let packet = pipe.build();
    pipe.deliver(&packet);
    // The ack is lost: the server's baseline is older than the client's replica.
    pipe.replica.take_acks();
    assert_eq!(pipe.check(&old), None);
    assert_eq!(pipe.check(&pipe.checkpoint()), None);
}

#[test]
fn an_entity_despawned_since_the_checkpoint_is_not_a_mismatch() {
    let (mut pipe, a, _) = synced_pipe();
    let old = pipe.checkpoint();
    pipe.server.despawn(a).expect("despawn");
    let packet = pipe.build();
    pipe.deliver(&packet);
    assert_eq!(pipe.check(&old), None);
}

#[test]
fn a_replicated_entity_missing_from_the_world_is_reported() {
    let (mut pipe, a, _) = synced_pipe();
    let mirror = pipe.mirror(a);
    pipe.client.despawn(mirror).expect("despawn mirror");
    let found = pipe.check(&pipe.checkpoint()).expect("a mismatch");
    assert_eq!(found.kind, MismatchKind::MissingInWorld);
}

#[test]
fn checkpoints_follow_the_schedule_and_need_an_acknowledgement() -> TestResult {
    let mut pipe = Pipe::new();
    pipe.spawn(1.0);
    assert_eq!(checks::checkpoint_for(&pipe.replicator, CONN, 0, 1)?, None);
    pipe.sync();
    pipe.sync();
    assert!(checks::checkpoint_for(&pipe.replicator, CONN, 10, 5)?.is_some());
    assert_eq!(checks::checkpoint_for(&pipe.replicator, CONN, 11, 5)?, None);
    assert_eq!(checks::checkpoint_for(&pipe.replicator, CONN, 10, 0)?, None);
    let unknown = concordia_replication::ConnectionId(77);
    assert!(checks::checkpoint_for(&pipe.replicator, unknown, 10, 5).is_err());
    assert!(!checks::is_due(0, 0));
    assert!(checks::is_due(0, 7));
    Ok(())
}

#[test]
fn the_server_stores_reports_and_refuses_malformed_ones() -> TestResult {
    let mut world = World::new();
    let bytes = checks::encode_report(&report(5, "Pos"))?;
    checks::on_report(&mut world, PlayerId(2), &bytes)?;
    assert!(checks::on_report(&mut world, PlayerId(2), &bytes[..bytes.len() - 1]).is_err());
    assert!(checks::on_report(&mut world, PlayerId(2), b"junk").is_err());
    let log = world.resource::<NetMismatches>().expect("stored");
    let kept: Vec<&MismatchRecord> = log.iter().collect();
    assert_eq!(
        kept,
        vec![&MismatchRecord {
            player: PlayerId(2),
            report: report(5, "Pos")
        }]
    );
    assert_eq!(log.total(), 1);
    Ok(())
}

#[test]
fn the_mismatch_log_is_bounded_but_counts_everything() -> TestResult {
    assert!(NetMismatches::new(0).is_err());
    let mut log = NetMismatches::new(2)?;
    for e in 0..5 {
        log.push(MismatchRecord {
            player: PlayerId(1),
            report: report(e, "Pos"),
        });
    }
    let kept: Vec<u32> = log.iter().map(|r| r.report.entity.0).collect();
    assert_eq!(kept, vec![3, 4]);
    assert_eq!(log.total(), 5);
    Ok(())
}

#[test]
fn checkpoints_and_reports_round_trip() -> TestResult {
    let checkpoint = Checkpoint {
        tick: 1 << 40,
        entries: vec![entry(0, 0), entry(0, 9), entry(70_000, 2)],
    };
    let bytes = checks::encode_checkpoint(&checkpoint)?;
    assert_eq!(checks::decode_checkpoint(&bytes)?, checkpoint);
    let empty = Checkpoint {
        tick: 0,
        entries: Vec::new(),
    };
    assert_eq!(
        checks::decode_checkpoint(&checks::encode_checkpoint(&empty)?)?,
        empty
    );
    for kind in [
        MismatchKind::Value,
        MismatchKind::Stale,
        MismatchKind::MissingEntity,
        MismatchKind::World,
        MismatchKind::MissingInWorld,
    ] {
        let r = MismatchReport {
            kind,
            ..report(u32::MAX, "Pos")
        };
        assert_eq!(checks::decode_report(&checks::encode_report(&r)?)?, r);
    }
    Ok(())
}

#[test]
fn truncated_or_trailing_bytes_are_refused() -> TestResult {
    let checkpoint = checks::encode_checkpoint(&Checkpoint {
        tick: 3,
        entries: vec![entry(1, 1), entry(2, 1)],
    })?;
    let report = checks::encode_report(&report(4, "Pos"))?;
    for len in 0..checkpoint.len() {
        assert!(
            checks::decode_checkpoint(&checkpoint[..len]).is_err(),
            "{len}"
        );
    }
    for len in 0..report.len() {
        assert!(checks::decode_report(&report[..len]).is_err(), "{len}");
    }
    let mut long = checkpoint.to_vec();
    long.push(0);
    assert!(checks::decode_checkpoint(&long).is_err());
    let mut long = report.to_vec();
    long.push(0);
    assert!(checks::decode_report(&long).is_err());
    Ok(())
}

#[test]
fn unordered_or_repeated_entries_are_refused() {
    for entries in [
        vec![entry(2, 0), entry(1, 0)],
        vec![entry(1, 3), entry(1, 2)],
        vec![entry(1, 1), entry(1, 1)],
    ] {
        let checkpoint = Checkpoint { tick: 1, entries };
        assert!(checks::encode_checkpoint(&checkpoint).is_err());
        let mut w = BitWriter::new();
        w.write_bytes(&[1, checks::CHECKS_VERSION]);
        w.write_varint(checkpoint.tick);
        w.write_varint(checkpoint.entries.len() as u64);
        for e in &checkpoint.entries {
            w.write_varint(u64::from(e.entity.0));
            w.write_varint(u64::from(e.property.0));
            w.write_varint(e.sequence);
            w.write_bytes(&e.digest.to_le_bytes());
        }
        assert!(checks::decode_checkpoint(&w.finish()).is_err());
    }
}

#[test]
fn wrong_kinds_versions_counts_and_names_are_refused() -> TestResult {
    let checkpoint = checks::encode_checkpoint(&Checkpoint {
        tick: 1,
        entries: vec![entry(1, 1)],
    })?;
    let encoded = checks::encode_report(&report(4, "Pos"))?;
    assert!(
        checks::decode_checkpoint(&encoded).is_err(),
        "a report is not a checkpoint"
    );
    assert!(
        checks::decode_report(&checkpoint).is_err(),
        "a checkpoint is not a report"
    );
    let mut newer = checkpoint.to_vec();
    newer[1] = checks::CHECKS_VERSION + 1;
    assert!(checks::decode_checkpoint(&newer).is_err());
    // Kind, version, tick 1, then a count of a million entries in a few bytes.
    let mut w = BitWriter::new();
    w.write_bytes(&[1, checks::CHECKS_VERSION]);
    w.write_varint(1);
    w.write_varint(1_000_000);
    assert!(checks::decode_checkpoint(&w.finish()).is_err());
    // Report layout: kind, version, tick (one byte here), mismatch kind.
    let mut unknown = encoded.to_vec();
    unknown[3] = 9;
    assert!(checks::decode_report(&unknown).is_err());
    let long = "C".repeat(MAX_COMPONENT_NAME + 1);
    assert!(checks::encode_report(&report(1, &long)).is_err());
    let mut w = BitWriter::new();
    w.write_bytes(&[2, checks::CHECKS_VERSION]);
    w.write_varint(1);
    w.write_bytes(&[MismatchKind::World as u8]);
    for v in [1, 1, 1, 2] {
        w.write_varint(v);
    }
    w.write_bytes(&[0xff, 0xfe]);
    assert!(
        checks::decode_report(&w.finish()).is_err(),
        "names must be UTF-8"
    );
    Ok(())
}

#[test]
fn the_digest_is_fnv_1a_64() {
    assert_eq!(checks::digest(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(checks::digest(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_ne!(checks::digest(&[1, 2]), checks::digest(&[2, 1]));
}
