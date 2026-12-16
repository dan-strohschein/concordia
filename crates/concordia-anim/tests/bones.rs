//! Bone transform queries (M21 21.27; Unreal's `GetBoneTransform`, Godot's
//! `get_bone_global_pose`): `anim.bones` publishes each posed entity's pose; a query in component
//! or world space matches the CPU pose (`Skeleton::entity_matrix`), and errors name what's wrong.

mod common;

use std::f32::consts::FRAC_PI_2;
use std::num::NonZeroUsize;
use std::sync::Arc;

use common::{close, joint};
use concordia_anim::{AnimLibrary, BonePoses, Pose, Skeleton, add_bones, add_processors};
use concordia_assets::{AssetRef, Skinned};
use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_core::time::TickRate;
use concordia_scene::builtin::{Parent, Transform, world_transform};
use concordia_script_protocol::query::{BoneService, BoneSpace};
use concordia_script_protocol::{HostWorld, QueryServices, WorldQuery};
use concordia_terra::{Schedule, SimLoop, World};

const EPS: f32 = 1e-5;

fn skin() -> AssetRef {
    "asset:018bcfe5-6800-7000-a424-6c55076b137f#skin/0"
        .parse()
        .unwrap()
}

/// `hip`, `arm` 1 m above it and `hand` 0.5 m along the arm; the bind mesh 2 m along +Z.
fn skeleton() -> Skeleton {
    Skeleton::new(vec![
        joint("hip", None, Vec3::ZERO),
        joint("arm", Some(0), Vec3::Y),
        joint("hand", Some(1), Vec3::new(0.5, 0.0, 0.0)),
    ])
    .unwrap()
    .with_mesh(Mat4::from_translation(Vec3::new(0.0, 0.0, 2.0)))
    .unwrap()
}

fn at(translation: Vec3, rotation: Quat) -> Transform {
    Transform {
        translation,
        rotation,
        scale: Vec3::ONE,
    }
}

/// A character under a turned, moved root, its hip and arm posed.
fn world() -> (World, EntityId) {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(9);
    let root = world.spawn(&mut ids).unwrap();
    world
        .insert(
            root,
            at(Vec3::new(3.0, 0.0, -1.0), Quat::from_rotation_y(0.7)),
        )
        .unwrap();
    let character = world.spawn(&mut ids).unwrap();
    world.insert(character, Parent(root)).unwrap();
    world
        .insert(character, at(Vec3::new(10.0, 1.0, 0.0), Quat::IDENTITY))
        .unwrap();
    world.insert(character, Skinned { skin: skin() }).unwrap();
    let mut pose = skeleton().rest_pose();
    pose.bones[0].rotation = Quat::from_rotation_z(FRAC_PI_2);
    pose.bones[1].rotation = Quat::from_rotation_x(0.4);
    pose.bones[2].translation = Vec3::new(0.6, 0.1, 0.0);
    world.insert(character, pose).unwrap();
    (world, character)
}

fn library() -> Arc<AnimLibrary> {
    let mut library = AnimLibrary::new();
    library.insert_skeleton(skin(), skeleton());
    Arc::new(library)
}

/// Runs the animation processors and `anim.bones` for a tick; returns the published service.
fn played(world: &mut World) -> BonePoses {
    let mut schedule = Schedule::new();
    let library = library();
    add_processors(&mut schedule, library.clone());
    let poses = add_bones(&mut schedule, world, library);
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, world).unwrap();
    let jobs = JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap();
    sim.step(world, &jobs, 1);
    poses
}

/// The same rotation (either sign), without `angle_between`'s NaN for a dot just past 1.
fn same(a: Quat, b: Quat) -> bool {
    a.normalize().dot(b.normalize()).abs() > 1.0 - 1e-6
}

#[test]
fn a_bone_query_matches_the_cpu_pose_in_component_and_world_space() {
    let (mut world, character) = world();
    let poses = played(&mut world);
    let pose = world.get::<Pose>(character).unwrap().clone();
    let skeleton = skeleton();
    let entity_to_world = world_transform(&world, character).unwrap();
    for (j, name) in ["hip", "arm", "hand"].into_iter().enumerate() {
        let cpu = skeleton.entity_matrix(&pose, j).unwrap();
        let local = poses.bone(character, name, BoneSpace::Component).unwrap();
        let (_, rotation, translation) = cpu.to_scale_rotation_translation();
        assert!(
            close(local.translation, translation, EPS),
            "{name}: {local:?}"
        );
        assert!(
            same(local.rotation, rotation),
            "{name}: {local:?} {rotation:?}"
        );
        let world_pose = poses.bone(character, name, BoneSpace::World).unwrap();
        let (_, rotation, translation) = (entity_to_world * cpu).to_scale_rotation_translation();
        assert!(
            close(world_pose.translation, translation, 1e-4),
            "{name}: {world_pose:?}"
        );
        assert!(
            same(world_pose.rotation, rotation),
            "{name}: {world_pose:?} {rotation:?}"
        );
    }
    // Hand-checked: the arm in model space is the hip's 90° turn of (0, 1, 0), (-1, 0, 0); the
    // bind mesh's +2 Z comes off in the character's space.
    let arm = poses.bone(character, "arm", BoneSpace::Component).unwrap();
    assert!(
        close(arm.translation, Vec3::new(-1.0, 0.0, -2.0), EPS),
        "{arm:?}"
    );
}

#[test]
fn the_world_queries_reach_bones_through_the_services_resource() {
    let (mut world, character) = world();
    let poses = played(&mut world);
    let services = world.resource::<QueryServices>().cloned().unwrap();
    assert!(services.bones.is_some() && services.traces.is_none());
    let host = HostWorld {
        services,
        paused: false,
        ..HostWorld::default()
    };
    let via_host = host.bone(character, "hand", BoneSpace::World).unwrap();
    assert_eq!(
        via_host,
        poses.bone(character, "hand", BoneSpace::World).unwrap()
    );
    let traced = host.trace(&concordia_script_protocol::query::TraceQuery {
        shape: concordia_script_protocol::query::QueryShape::Line,
        start: Vec3::ZERO,
        end: Vec3::ONE,
        rotation: Quat::IDENTITY,
        filter: Default::default(),
        multi: false,
    });
    assert!(
        traced.unwrap_err().contains("physics"),
        "no physics module here"
    );
}

#[test]
fn bad_bone_queries_name_the_problem() {
    let (mut world, character) = world();
    let poses = played(&mut world);
    let no_bone = poses
        .bone(character, "tail", BoneSpace::Component)
        .unwrap_err();
    assert!(no_bone.contains("tail"), "{no_bone}");
    let stranger = DeterministicIdGen::new(77).next_id().unwrap();
    let unposed = poses.bone(stranger, "hip", BoneSpace::World).unwrap_err();
    assert!(unposed.contains("no published pose"), "{unposed}");
}

#[test]
fn the_snapshot_holds_until_the_next_publish() {
    let (mut world, character) = world();
    let poses = played(&mut world);
    let before = poses.bone(character, "hand", BoneSpace::Component).unwrap();
    world.get_mut::<Pose>(character).unwrap().bones[0].rotation = Quat::IDENTITY;
    assert_eq!(
        poses.bone(character, "hand", BoneSpace::Component).unwrap(),
        before,
        "queries read the published pose, not the live one"
    );
    poses.publish(&world, &library());
    assert_ne!(
        poses.bone(character, "hand", BoneSpace::Component).unwrap(),
        before
    );
}
