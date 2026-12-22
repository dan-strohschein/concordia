//! Initial poses (M21 21.98, ADR-0533; Godot shows a `Skeleton3D`'s saved `bones/N/*` pose until
//! something animates it, Unreal a skeletal mesh's initial pose). Bones `hip`, `arm` 1 m above
//! it and `hand` 0.5 m along +X from the arm. Saved with the hip turned 90° about +Z, Godot puts
//! the hand at (−1, 0.5, 0) in skeleton space: the arm's (0, 1, 0) turns to (−1, 0, 0) and the
//! hand's (0.5, 0, 0) to (0, 0.5, 0). At rest it is at (0.5, 1, 0), where the engine left it
//! before 21.98 (no player: no pose).

mod common;

use std::f32::consts::FRAC_PI_2;
use std::num::NonZeroUsize;
use std::sync::Arc;

use common::joint;
use concordia_anim::{
    AnimLibrary, InitialPose, Pose, PosedBone, Skeleton, add_processors, insert_rest_poses,
};
use concordia_assets::{AssetRef, Skinned};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::time::TickRate;
use concordia_scene::builtin::Transform;
use concordia_terra::{Schedule, SimLoop, World};

const EPS: f32 = 1e-5;

fn skin() -> AssetRef {
    "asset:018bcfe5-6800-7000-a424-6c55076b137f#skin/0"
        .parse()
        .unwrap()
}

fn skeleton() -> Skeleton {
    Skeleton::new(vec![
        joint("hip", None, Vec3::ZERO),
        joint("arm", Some(0), Vec3::Y),
        joint("hand", Some(1), Vec3::new(0.5, 0.0, 0.0)),
    ])
    .unwrap()
}

fn library() -> Arc<AnimLibrary> {
    let mut library = AnimLibrary::new();
    library.insert_skeleton(skin(), skeleton());
    Arc::new(library)
}

/// The saved pose: the hip turned 90° about +Z (a bone the skeleton lacks is skipped).
fn saved() -> InitialPose {
    let turned = Transform {
        rotation: Quat::from_rotation_z(FRAC_PI_2),
        ..Transform::default()
    };
    InitialPose {
        bones: vec![
            PosedBone {
                bone: "hip".into(),
                transform: turned,
            },
            PosedBone {
                bone: "tail".into(),
                transform: turned,
            },
        ],
    }
}

/// A skinned character with the saved pose and no player.
fn spawn_character() -> (World, EntityId) {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(9);
    let character = world.spawn(&mut ids).unwrap();
    world.insert(character, Transform::default()).unwrap();
    world.insert(character, Skinned { skin: skin() }).unwrap();
    world.insert(character, saved()).unwrap();
    (world, character)
}

/// The hand's skeleton-space position in `pose`.
fn hand(pose: &Pose) -> Vec3 {
    skeleton().model_space(pose).unwrap()[2].w_axis.truncate()
}

#[test]
fn a_skinned_entity_shows_its_saved_pose_until_a_player_drives_it() {
    let rest = hand(&skeleton().rest_pose());
    assert!(rest.abs_diff_eq(Vec3::new(0.5, 1.0, 0.0), EPS), "{rest}");

    let (mut world, character) = spawn_character();
    let mut schedule = Schedule::new();
    add_processors(&mut schedule, library());
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap();
    sim.step(&mut world, &jobs, 1);
    let pose = world.get::<Pose>(character).expect("anim.pose gives it");
    let posed = hand(pose);
    assert!(posed.abs_diff_eq(Vec3::new(-1.0, 0.5, 0.0), EPS), "{posed}");
    sim.step(&mut world, &jobs, 3);
    assert!(hand(world.get::<Pose>(character).unwrap()).abs_diff_eq(posed, EPS));

    // The play-start path gives the same pose.
    let (mut fresh, id) = spawn_character();
    insert_rest_poses(&library(), &mut fresh);
    assert!(hand(fresh.get::<Pose>(id).unwrap()).abs_diff_eq(posed, EPS));
}
