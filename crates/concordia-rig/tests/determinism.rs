//! Rig results never depend on the thread count (12.6b): 1,000 striders (12.0a's fixture,
//! `examples/m12-rig/assets/characters/strider.glb`) walking 600 ticks with Simulation rigs on
//! their feet, at 1 and 8 threads.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_anim::{AnimLibrary, Pose, PresentedPose, Skeleton, load_skeleton};
use concordia_assets::{AssetDb, AssetRef, Skinned};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::time::TickRate;
use concordia_import_gltf::GltfImporter;
use concordia_reflect::TypeRegistry;
use concordia_rig::engine::{
    BoundRig, RigInstance, RigLibrary, RigMode, add_processors, prepare_world,
};
use concordia_rig::format::Value;
use concordia_rig::unit::BuiltinUnits;
use concordia_scene::builtin::{Transform, Velocity};
use concordia_terra::{SimLoop, World, WorldHash};

/// The strider's skin, as its committed sidecar names it.
const SKIN: &str = "asset:01a238a6-4bd0-7681-a3cf-f66d8d0f1805#skin/0";
const RIG: &str = "asset:0193d1a0-0000-7000-8000-0000000000b1";
const LEGS: [&str; 4] = ["fl", "fr", "bl", "br"];

/// The strider fixture's skeleton, imported from the committed `.glb`.
fn strider() -> Skeleton {
    let dir = tempfile::tempdir().unwrap();
    let from =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig/assets/characters");
    for file in ["strider.glb", "strider.glb.import.ron"] {
        std::fs::copy(from.join(file), dir.path().join(file)).unwrap();
    }
    let mut db = AssetDb::new(dir.path(), Box::new(DeterministicIdGen::new(3))).unwrap();
    db.register(Arc::new(GltfImporter));
    db.import(Path::new("strider.glb")).unwrap();
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_assets::register_types(&mut registry).unwrap();
    load_skeleton(&mut db, &registry, &SKIN.parse().unwrap()).unwrap()
}

/// Plants each foot at a world-space control, by parameter `gain`.
fn foot_rig() -> concordia_rig::Rig {
    let mut controls = Vec::new();
    let mut units = Vec::new();
    let mut forward = Vec::new();
    for leg in LEGS {
        controls.push(format!(
            r#""foot_{leg}": (value: Transform, space: World, initial: Some(Transform((translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)))))"#
        ));
        units.push(format!(
            r#""plant_{leg}": SetBone(bone: "leg_{leg}_foot", space: Component, value: Control("foot_{leg}"), weight: Param("gain"), propagate: true)"#
        ));
        forward.push(format!("\"plant_{leg}\""));
    }
    let text = format!(
        r#"Rig(version: 1, skeleton: "{SKIN}", params: {{"gain": F32(1.0)}}, controls: {{{}}}, units: {{{}}}, forward: [{}])"#,
        controls.join(", "),
        units.join(", "),
        forward.join(", ")
    );
    concordia_rig::read_rig(&text).unwrap_or_else(|e| panic!("{e:#?}"))
}

/// One checkpoint: the world hash, the presented poses, and how many striders' poses (hashed or
/// presented) differ from the rest pose.
type Checkpoint = (WorldHash, Vec<PresentedPose>, usize);

/// 1,000 striders in a grid, each walking its own way with its own foot targets; every fourth
/// one's rig is a Presentation rig. A checkpoint every 60 ticks.
fn walk(skeleton: &Skeleton, threads: usize) -> Vec<Checkpoint> {
    let skeleton = Arc::new(skeleton.clone());
    let skin: AssetRef = SKIN.parse().unwrap();
    let mut rigs = RigLibrary::new();
    let bound = BoundRig::compile(&foot_rig(), skeleton.clone(), &BuiltinUnits).unwrap();
    rigs.insert(RIG.parse().unwrap(), skin.clone(), bound);
    let rigs = Arc::new(rigs);
    let mut anim = AnimLibrary::new();
    anim.insert_skeleton(skin.clone(), (*skeleton).clone());

    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(12);
    let mut striders: Vec<EntityId> = Vec::new();
    for i in 0..1000u32 {
        let e = world.spawn(&mut ids).unwrap();
        let (x, z) = ((i % 40) as f32 * 2.0, (i / 40) as f32 * 2.0);
        world
            .insert(
                e,
                Transform {
                    translation: Vec3::new(x, 0.0, z),
                    ..Transform::default()
                },
            )
            .unwrap();
        let heading = i as f32 * 0.37;
        world
            .insert(
                e,
                Velocity {
                    linear: Vec3::new(heading.cos(), 0.0, heading.sin()),
                    angular: Vec3::new(0.0, 0.1 + (i % 7) as f32 * 0.05, 0.0),
                },
            )
            .unwrap();
        world.insert(e, Skinned { skin: skin.clone() }).unwrap();
        let mode = if i % 4 == 3 {
            RigMode::Presentation
        } else {
            RigMode::Simulation
        };
        let mut instance = RigInstance::new(RIG.parse().unwrap()).with_mode(mode);
        for (k, leg) in LEGS.iter().enumerate() {
            let at = Vec3::new(
                x + k as f32 * 0.3,
                0.05 * (i % 5) as f32,
                z - 0.2 * k as f32,
            );
            instance.controls.insert(
                format!("foot_{leg}"),
                Value::Transform(Transform {
                    translation: at,
                    ..Transform::default()
                }),
            );
        }
        instance
            .params
            .insert("gain".into(), Value::F32(0.5 + (i % 3) as f32 * 0.25));
        world.insert(e, instance).unwrap();
        striders.push(e);
    }

    let mut schedule = concordia_scene::builtin::headless_schedule();
    concordia_anim::add_processors(&mut schedule, Arc::new(anim));
    add_processors(&mut schedule, rigs.clone());
    prepare_world(&rigs, &mut world);
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
    let mut out = Vec::new();
    for _ in 0..10 {
        sim.step(&mut world, &jobs, 60);
        let presented: Vec<PresentedPose> = striders
            .iter()
            .filter_map(|e| world.get::<PresentedPose>(*e).cloned())
            .collect();
        let rest = skeleton.rest_pose();
        let posed = striders
            .iter()
            .filter_map(|e| world.get::<Pose>(*e))
            .filter(|p| **p != rest)
            .count()
            + presented.iter().filter(|p| Pose::from(*p) != rest).count();
        out.push((world.state_hash().unwrap(), presented, posed));
    }
    out
}

#[test]
fn pose_hash_identical_for_1_and_8_threads() {
    let skeleton = strider();
    assert_eq!(skeleton.len(), 13, "the strider fixture's bones");
    let one = walk(&skeleton, 1);
    assert_eq!(one.len(), 10, "600 ticks, a checkpoint every 60");
    assert_eq!(one[0].1.len(), 250, "every fourth strider is presented");
    assert!(
        one.iter().all(|c| c.2 == 1000),
        "every strider's rig poses it: {:?}",
        one.iter().map(|c| c.2).collect::<Vec<_>>()
    );
    let changing = one.windows(2).filter(|w| w[0].0 != w[1].0).count();
    assert_eq!(changing, 9, "the walk changes the hash every checkpoint");
    let eight = walk(&skeleton, 8);
    for (tick, (a, b)) in one.iter().zip(&eight).enumerate() {
        assert_eq!(a.0, b.0, "world hash at tick {}", (tick + 1) * 60);
        assert!(a.1 == b.1, "presented poses at tick {}", (tick + 1) * 60);
        assert_eq!(a.2, b.2);
    }
}
