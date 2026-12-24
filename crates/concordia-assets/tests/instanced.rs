//! `InstancedMesh` (M21 21.11): edits validate and change nothing when refused, the journal
//! names the range changed since a stamp (or the whole buffer when it can't tell), and script
//! instance edits apply to the entity's component in queue order.

use concordia_assets::transient::apply_script_assets;
use concordia_assets::{
    Builtin, InstanceError, InstancedMesh, MeshInstance, MeshRenderer, TransientSession,
    instance_seed, instance_trs,
};
use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_core::math::{Quat, Vec3};
use concordia_script_protocol::asset::{AssetCommand, AssetOp, InstanceData, InstanceEdit};
use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_terra::World;

fn at(x: f32) -> MeshInstance {
    instance_trs(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE)
}

fn field(n: usize) -> InstancedMesh {
    let r = MeshRenderer::default();
    InstancedMesh::new(r.mesh, r.material, (0..n).map(|k| at(k as f32)).collect())
}

#[test]
fn edits_change_the_instances_and_refusals_change_nothing() {
    let mut m = field(4);
    assert_eq!(m.add(&[at(10.0), at(11.0)]), Ok(4..6));
    m.set(1, &[at(-1.0)]).unwrap();
    assert_eq!(m.instances[1], at(-1.0));
    m.remove(0, 2).unwrap();
    assert_eq!(m.instances.len(), 4);
    assert_eq!(m.instances[0], at(2.0), "later ones move down");
    let before = m.instances.clone();
    let mut nan = at(0.0);
    nan.custom[2] = f32::NAN;
    assert_eq!(
        m.add(&[at(0.0), nan]),
        Err(InstanceError::NotFinite { index: 1 })
    );
    assert!(matches!(
        m.set(3, &[at(0.0), at(0.0)]),
        Err(InstanceError::OutOfRange { .. })
    ));
    assert!(matches!(
        m.remove(2, 5),
        Err(InstanceError::OutOfRange { .. })
    ));
    let zero = MeshInstance {
        transform: concordia_scene::builtin::Transform {
            rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            ..Default::default()
        },
        ..at(0.0)
    };
    assert!(m.set(0, &[zero]).is_err(), "a zero rotation");
    assert_eq!(m.instances, before, "refused edits change nothing");
    m.set_visible(Some(2));
    assert_eq!(m.drawn().len(), 2);
    m.set_visible(Some(99));
    assert_eq!(m.drawn().len(), 4, "a limit past the end draws all");
    m.clear();
    assert!(m.drawn().is_empty());
}

#[test]
fn the_journal_names_the_range_changed_since_a_stamp() {
    let mut m = field(100);
    assert_eq!(m.edits.since(m.edits.stamp()), Some(0..0), "nothing yet");
    let fresh = m.edits.stamp();
    m.set(10, &[at(0.0); 5]).unwrap();
    let seen = m.edits.stamp();
    assert_eq!(m.edits.since(seen), Some(0..0), "nothing new");
    m.set(40, &[at(0.0); 2]).unwrap();
    assert_eq!(m.edits.since(seen), Some(40..42));
    m.set(30, &[at(0.0)]).unwrap();
    assert_eq!(
        m.edits.since(seen),
        Some(30..42),
        "the union of later edits"
    );
    m.add(&[at(0.0); 3]).unwrap();
    assert_eq!(m.edits.since(seen), Some(30..103));
    m.remove(50, 10).unwrap();
    assert_eq!(
        m.edits.since(seen),
        Some(30..103),
        "a removal moves the tail"
    );
    assert_eq!(
        m.edits.since(fresh),
        Some(10..103),
        "every edit since it was made"
    );
    let other = field(100);
    assert_eq!(other.edits.since(seen), None, "another value");
    let copy = m.clone();
    assert_eq!(copy, m, "the journal never makes values differ");
    assert_eq!(
        copy.edits.since(seen),
        None,
        "a copy has a journal of its own"
    );
    for k in 0..80 {
        m.set(k, &[at(1.0)]).unwrap();
    }
    assert_eq!(m.edits.since(seen), None, "forgotten edits: send all");
}

#[test]
fn values_round_trip_through_json_without_the_journal() {
    let mut m = field(2);
    m.instances[1].color = [0.5, 0.25, 1.0, 1.0];
    m.instances[1].custom = [1.0, 2.0, 3.0, 4.0];
    m.visible = Some(1);
    m.set(0, &[at(7.0)]).unwrap();
    let text = serde_json::to_string(&m).unwrap();
    assert!(!text.contains("edits"), "{text}");
    let back: InstancedMesh = serde_json::from_str(&text).unwrap();
    assert_eq!(back, m);
    assert_eq!(back.edits.since(m.edits.stamp()), None);
}

#[test]
fn instance_seeds_differ_per_instance_and_entity() {
    let a = instance_seed(7, 0);
    assert_ne!(a, instance_seed(7, 1));
    assert_ne!(a, instance_seed(8, 0));
    assert_ne!(a, 7, "not the entity's own seed");
}

fn play_world() -> (World, EntityId) {
    let mut world = World::new();
    world.insert_resource(TransientSession::default());
    let id = DeterministicIdGen::new(3).next_id().unwrap();
    world.spawn_with_id(id).unwrap();
    world.insert(id, field(3)).unwrap();
    (world, id)
}

fn edit(entity: EntityId, edit: InstanceEdit) -> QueuedAsset {
    QueuedAsset {
        actor: "script:t".into(),
        processor: String::new(),
        tick: 1,
        created: None,
        command: AssetCommand {
            op: AssetOp::Instances { entity, edit },
            record: true,
        },
    }
}

fn data(x: f32, custom: f32) -> InstanceData {
    InstanceData {
        translation: [x, 0.0, 0.0],
        custom: [custom, 0.0, 0.0, 0.0],
        ..InstanceData::default()
    }
}

#[test]
fn script_instance_edits_apply_to_the_entity_in_order() {
    let (mut world, id) = play_world();
    let queue = vec![
        edit(id, InstanceEdit::Add(vec![data(5.0, 1.0), data(6.0, 2.0)])),
        edit(
            id,
            InstanceEdit::Set {
                first: 0,
                instances: vec![data(-1.0, 3.0)],
            },
        ),
        edit(id, InstanceEdit::Remove { first: 1, count: 1 }),
        edit(id, InstanceEdit::Visible(Some(3))),
        edit(
            id,
            InstanceEdit::Set {
                first: 9,
                instances: vec![data(0.0, 0.0)],
            },
        ),
    ];
    world.insert_resource(AssetQueue(queue));
    let refused = apply_script_assets(&mut world, &mut Builtin);
    assert_eq!(refused.len(), 1, "the out-of-range set: {refused:?}");
    assert!(refused[0].error.contains("past the last"), "{refused:?}");
    let m = world.get::<InstancedMesh>(id).unwrap();
    let xs: Vec<f32> = m
        .instances
        .iter()
        .map(|i| i.transform.translation.x)
        .collect();
    assert_eq!(xs, [-1.0, 2.0, 5.0, 6.0]);
    assert_eq!(m.instances[0].custom[0], 3.0);
    assert_eq!(m.drawn().len(), 3);
}

#[test]
fn an_edit_of_an_entity_without_instances_is_refused() {
    let (mut world, _) = play_world();
    let stranger = DeterministicIdGen::new(9).next_id().unwrap();
    world.insert_resource(AssetQueue(vec![edit(stranger, InstanceEdit::Clear)]));
    let refused = apply_script_assets(&mut world, &mut Builtin);
    assert!(refused[0].error.contains("no InstancedMesh"), "{refused:?}");
}
