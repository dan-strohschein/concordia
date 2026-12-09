//! Script-made transient assets (M21 21.9): named creates and their misuse, the queue applied
//! through the one session path, refusals that change nothing, and the record flag.

use concordia_assets::transient::{TransientAsset, TransientTarget, apply_script_assets};
use concordia_assets::{Builtin, TransientAssets, TransientError, TransientOp, TransientSession};
use concordia_command::{Actor, PlayLog, PlayStamp, Record};
use concordia_core::transient::{TransientId, TransientKind};
use concordia_script_protocol::asset::{AssetCommand, AssetOp, MeshArrays, MeshPatch, Param};
use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_terra::World;

fn stamp() -> PlayStamp {
    PlayStamp {
        seq: 0,
        tick: 0,
        actor: "script:t".parse().unwrap(),
    }
}

fn tri() -> MeshArrays {
    MeshArrays {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        indices: vec![0, 1, 2],
        ..MeshArrays::default()
    }
}

fn mesh_asset() -> TransientAsset {
    let m = tri();
    TransientAsset::Mesh(
        concordia_assets::transient::MeshStreams {
            positions: m.positions,
            normals: Vec::new(),
            tangents: Vec::new(),
            uv0: Vec::new(),
            uv1: Vec::new(),
            colors: Vec::new(),
            indices: m.indices,
        }
        .into_mesh(),
    )
}

fn named(kind: TransientKind, n: u32) -> TransientId {
    TransientId::scripted(kind, 5, n)
}

#[test]
fn named_creates_refuse_sequential_taken_and_mismatched_names() {
    let mut assets = TransientAssets::default();
    let id = named(TransientKind::Mesh, 0);
    let made = assets.create_named(id, mesh_asset(), &mut Builtin, &stamp());
    assert_eq!(made, Ok(id));
    let bad = |r: Result<TransientId, TransientError>| match r {
        Err(TransientError::BadName(_, why)) => why,
        other => panic!("{other:?}"),
    };
    let again = assets.create_named(id, mesh_asset(), &mut Builtin, &stamp());
    assert!(bad(again).contains("live already"));
    let sequential = TransientId::new(TransientKind::Mesh, std::num::NonZeroU64::MIN);
    let seq = assets.create_named(sequential, mesh_asset(), &mut Builtin, &stamp());
    assert!(bad(seq).contains("sequential"));
    let as_material = named(TransientKind::Material, 1);
    let wrong = assets.create_named(as_material, mesh_asset(), &mut Builtin, &stamp());
    assert!(bad(wrong).contains("not a"));
    assert_eq!(assets.len(), 1, "refusals add nothing");
}

fn queued(tick: u64, created: Option<TransientId>, op: AssetOp, record: bool) -> QueuedAsset {
    QueuedAsset {
        actor: "script:t".into(),
        tick,
        created,
        command: AssetCommand { op, record },
    }
}

fn play_world(queue: Vec<QueuedAsset>) -> World {
    let mut world = World::new();
    world.insert_resource(TransientSession::default());
    world.insert_resource(AssetQueue(queue));
    world
}

#[test]
fn the_queue_applies_in_order_and_refusals_change_nothing() {
    let mesh = named(TransientKind::Mesh, 0);
    let material = named(TransientKind::Material, 1);
    let unknown = named(TransientKind::Mesh, 9);
    let patch = MeshPatch {
        positions: vec![[0.0, 0.0, 2.0]],
        ..MeshPatch::default()
    };
    let params = vec![Param::vector("surface.base_color", &[1.0, 0.0, 0.0, 1.0])];
    let mut world = play_world(vec![
        queued(0, Some(mesh), AssetOp::CreateMesh(tri()), true),
        queued(
            0,
            Some(material),
            AssetOp::CreateMaterial {
                parent: "builtin:material/default".into(),
                params,
            },
            true,
        ),
        queued(1, None, AssetOp::PatchMesh(unknown, patch.clone()), true),
        queued(1, None, AssetOp::PatchMesh(material, patch.clone()), true),
        queued(
            1,
            Some(named(TransientKind::Mesh, 0)),
            AssetOp::CreateMesh(tri()),
            true,
        ),
        queued(1, None, AssetOp::PatchMesh(mesh, patch), true),
    ]);
    let refused = apply_script_assets(&mut world, &mut Builtin);
    let ticks: Vec<u64> = refused.iter().map(|r| r.tick).collect();
    assert_eq!(
        ticks,
        [1, 1, 1],
        "unknown id, wrong kind, name taken: {refused:#?}"
    );
    assert!(refused.iter().all(|r| r.actor == "script:t"));
    let session = world.resource::<TransientSession>().unwrap();
    assert_eq!(session.assets.len(), 2);
    assert_eq!(session.log.entries().len(), 3, "the 3 applied ops");
    assert_eq!(
        session.assets.mesh_of(mesh).unwrap().positions[0],
        [0.0, 0.0, 2.0]
    );
    let parent = &session.assets.instance_of(material).unwrap().parent;
    assert_eq!(parent.to_string(), "builtin:material/default");
    assert!(
        world.resource::<AssetQueue>().unwrap().0.is_empty(),
        "drained"
    );
}

#[test]
fn unrecorded_ops_take_their_order_but_leave_the_log() {
    let mesh = named(TransientKind::Mesh, 0);
    let wave = |z: f32| {
        let patch = MeshPatch {
            positions: vec![[0.0, 0.0, z]],
            ..MeshPatch::default()
        };
        queued(1, None, AssetOp::PatchMesh(mesh, patch), false)
    };
    let mut world = play_world(vec![
        queued(0, Some(mesh), AssetOp::CreateMesh(tri()), true),
        wave(1.0),
        wave(2.0),
    ]);
    assert!(apply_script_assets(&mut world, &mut Builtin).is_empty());
    let session = world.resource::<TransientSession>().unwrap();
    assert_eq!(session.log.applied(), 3);
    assert_eq!(session.log.entries().len(), 1, "only the create");
    let mut replayed = TransientAssets::default();
    let mut target = TransientTarget {
        assets: &mut replayed,
        parents: &mut Builtin,
    };
    PlayLog::replay(session.log.entries(), &mut target).unwrap();
    assert_eq!(replayed.mesh_of(mesh).unwrap().positions[0], [0.0; 3]);
    assert_ne!(replayed.content_hash(), session.assets.content_hash());
}

#[test]
fn a_session_records_only_what_it_is_asked_to() {
    let mut session = TransientSession::default();
    let actor: Actor = "script:t".parse().unwrap();
    let id = named(TransientKind::Mesh, 0);
    let op = TransientOp::CreateNamed {
        id,
        asset: mesh_asset(),
    };
    session
        .apply_as(op, &actor, 0, &mut Builtin, Record::No)
        .unwrap();
    let release = TransientOp::Release { id };
    session
        .apply_as(release, &actor, 1, &mut Builtin, Record::Yes)
        .unwrap();
    assert_eq!(session.log.applied(), 2);
    assert_eq!(session.log.entries().len(), 1);
}
