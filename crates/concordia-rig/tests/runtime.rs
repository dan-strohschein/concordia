//! The rig runtime (12.6b, R1–R2, ADR-0262): `RigInstance`, `rig.solve` (Simulation, hashed
//! `Pose` in `FrameEnd`) and `rig.present` (Presentation, `PresentedPose`), on hand-built play
//! worlds over the six-bone test arm.

mod support;

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_anim::{AnimLibrary, BoneAttachment, Pose, PresentedPose, Skeleton};
use concordia_assets::{AssetRef, Skinned};
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::time::TickRate;
use concordia_reflect::TypeRegistry;
use concordia_rig::engine::{
    BoundRig, RigInstance, RigLibrary, RigMode, add_processors, prepare_world, register_types,
};
use concordia_rig::format::Value;
use concordia_rig::unit::BuiltinUnits;
use concordia_scene::builtin::{Parent, Transform, Velocity};
use concordia_terra::{Phase, Schedule, ScheduleError, SimLoop, World, WorldHash, processor};
use support::arm::{self, HAND, at, rig_text};

const SKIN: &str = "asset:0193d1a0-0000-7000-8000-000000000001#skin/0";
const RIG: &str = "asset:0193d1a0-0000-7000-8000-0000000000a1";
const IDLE: &str = "asset:0193d1a0-0000-7000-8000-0000000000a2";

fn skin() -> AssetRef {
    SKIN.parse().unwrap()
}

fn rig_ref(r: &str) -> AssetRef {
    r.parse().unwrap()
}

/// Places the hand at control `reach` (a world-space transform) by parameter `gain`.
fn reach_rig() -> concordia_rig::Rig {
    arm::rig(
        r#"params: {"gain": F32(1.0)},
        controls: {"reach": (value: Transform, space: World, initial: Some(Transform((translation: (1.0, 2.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)))))},
        units: {
            "place": SetBone(bone: "hand", space: Component, value: Control("reach"), weight: Param("gain"), propagate: true),
        },
        forward: ["place"]"#,
    )
}

/// A rig that does nothing.
fn idle_rig() -> concordia_rig::Rig {
    concordia_rig::read_rig(&rig_text("")).unwrap()
}

/// `RIG` (the reach rig) and `IDLE` (a rig that does nothing), both on the test arm.
fn library() -> Arc<RigLibrary> {
    library_with(reach_rig())
}

/// `RIG` bound to `rig`, and `IDLE`.
fn library_with(rig: concordia_rig::Rig) -> Arc<RigLibrary> {
    let skeleton = Arc::new(arm::skeleton());
    let mut library = RigLibrary::new();
    for (r, rig) in [(RIG, rig), (IDLE, idle_rig())] {
        let bound = BoundRig::compile(&rig, skeleton.clone(), &BuiltinUnits).unwrap();
        library.insert(rig_ref(r), skin(), bound);
    }
    Arc::new(library)
}

/// A play world running the animation and rig processors (plus `extra`) on `threads` threads.
struct Play {
    world: World,
    sim: SimLoop,
    jobs: JobSystem,
}

impl Play {
    fn new(world: World, threads: usize) -> Self {
        Self::with(world, threads, |_| {}).unwrap()
    }

    fn with(
        world: World,
        threads: usize,
        extra: impl FnOnce(&mut Schedule),
    ) -> Result<Self, ScheduleError> {
        Self::with_rigs(world, threads, library(), extra)
    }

    fn with_rigs(
        mut world: World,
        threads: usize,
        rigs: Arc<RigLibrary>,
        extra: impl FnOnce(&mut Schedule),
    ) -> Result<Self, ScheduleError> {
        let mut anim = AnimLibrary::new();
        anim.insert_skeleton(skin(), arm::skeleton());
        let mut schedule = concordia_scene::builtin::headless_schedule();
        concordia_anim::add_processors(&mut schedule, Arc::new(anim));
        add_processors(&mut schedule, rigs.clone());
        extra(&mut schedule);
        prepare_world(&rigs, &mut world);
        let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world)?;
        let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
        Ok(Self { world, sim, jobs })
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }

    fn hash(&self) -> WorldHash {
        self.world.state_hash().unwrap()
    }
}

fn id(n: u64) -> EntityId {
    format!("0193d1a0-0000-7000-8000-{n:012x}").parse().unwrap()
}

/// One character with `instance`, at `x` on the ground, drifting along +x.
fn character(world: &mut World, n: u64, instance: RigInstance) -> EntityId {
    let e = id(n);
    world.spawn_with_id(e).unwrap();
    world.insert(e, at(n as f32, 0.0, 0.0)).unwrap();
    world
        .insert(
            e,
            Velocity {
                linear: Vec3::new(0.5, 0.0, 0.0),
                angular: Vec3::ZERO,
            },
        )
        .unwrap();
    world.insert(e, Skinned { skin: skin() }).unwrap();
    world.insert(e, instance).unwrap();
    e
}

fn reach(mode: RigMode, target: Vec3) -> RigInstance {
    let mut instance = RigInstance::new(rig_ref(RIG)).with_mode(mode);
    instance.controls.insert(
        "reach".into(),
        Value::Transform(at(target.x, target.y, target.z)),
    );
    instance
}

/// The hashes after each of `ticks` ticks, for a world with one `RigInstance` in `mode` whose
/// rig compiles from `rig`.
fn hashes(rig: concordia_rig::Rig, mode: RigMode, ticks: u32) -> (Vec<WorldHash>, Play) {
    let mut world = World::new();
    character(&mut world, 1, reach(mode, Vec3::new(1.0, 3.0, 0.0)));
    let mut play = Play::with_rigs(world, 1, library_with(rig), |_| {}).unwrap();
    let mut out = Vec::new();
    for _ in 0..ticks {
        play.step(1);
        out.push(play.hash());
    }
    (out, play)
}

fn hand_entity_space(skeleton: &Skeleton, pose: &Pose) -> Vec3 {
    skeleton
        .entity_matrix(pose, HAND)
        .unwrap()
        .w_axis
        .truncate()
}

#[test]
fn simulation_rig_changes_the_world_hash_presentation_rig_does_not() {
    let skeleton = arm::skeleton();
    let rest_hand = hand_entity_space(&skeleton, &skeleton.rest_pose());

    // Simulation: the same instance, its rig the reach rig or one that does nothing.
    let (solved, play) = hashes(reach_rig(), RigMode::Simulation, 10);
    let (idle, _) = hashes(idle_rig(), RigMode::Simulation, 10);
    assert!(
        solved.iter().zip(&idle).all(|(a, b)| a != b),
        "a Simulation rig's pose is hashed every tick"
    );
    let pose = play
        .world
        .get::<Pose>(id(1))
        .expect("rig.solve writes Pose");
    assert!(
        (hand_entity_space(&skeleton, pose) - rest_hand).length() > 0.1,
        "the hand moved"
    );
    assert!(play.world.get::<PresentedPose>(id(1)).is_none());

    // Presentation: the rig moves the drawn hand, and the hashes are the do-nothing rig's.
    let (solved, play) = hashes(reach_rig(), RigMode::Presentation, 10);
    let (idle, _) = hashes(idle_rig(), RigMode::Presentation, 10);
    assert_eq!(solved, idle, "a Presentation rig never changes the hash");
    assert!(
        play.world.get::<Pose>(id(1)).is_none(),
        "no hashed pose is added"
    );
    let presented = play
        .world
        .get::<PresentedPose>(id(1))
        .expect("rig.present writes PresentedPose");
    assert!(
        (hand_entity_space(&skeleton, &Pose::from(presented)) - rest_hand).length() > 0.1,
        "the drawn hand moved"
    );
}

#[test]
fn presentation_rig_state_is_unreadable_from_simulation_processors() {
    let mut world = World::new();
    character(&mut world, 1, reach(RigMode::Presentation, Vec3::Y));
    for phase in [Phase::PostPhysics, Phase::FrameEnd] {
        let err = Play::with(world.clone(), 1, |s| {
            s.add_processor(
                processor("game.peek", phase)
                    .reads::<PresentedPose>()
                    .run(|_, _| {}),
            );
        })
        .err()
        .expect("a simulation processor reading a presentation rig's pose is refused");
        assert!(
            matches!(
                &err,
                ScheduleError::SimulationReadsPresentation { processor, component }
                    if processor == "game.peek" && component == "PresentedPose"
            ),
            "{phase:?}: {err:?}"
        );
        let message = err.to_string();
        assert!(
            message.contains("game.peek") && message.contains("PresentedPose"),
            "{message}"
        );
    }
    // Reading the hashed Pose is fine: it is the pre-rig pose for Presentation rigs.
    Play::with(world, 1, |s| {
        s.add_processor(
            processor("game.peek", Phase::PostPhysics)
                .reads::<Pose>()
                .run(|_, _| {}),
        );
    })
    .expect("simulation processors read Pose");
}

/// A crowd of both modes, spawned in `order`; the hashes and presented poses after each tick.
fn crowd(order: &[u64], ticks: u32) -> Vec<(WorldHash, Vec<PresentedPose>)> {
    let mut world = World::new();
    for &n in order {
        let mode = if n % 2 == 0 {
            RigMode::Simulation
        } else {
            RigMode::Presentation
        };
        character(
            &mut world,
            n,
            reach(mode, Vec3::new(n as f32 * 0.1, 2.0, 0.3)),
        );
    }
    let mut play = Play::new(world, 4);
    (0..ticks)
        .map(|_| {
            play.step(1);
            let mut presented: Vec<(EntityId, PresentedPose)> = Vec::new();
            for e in play.world.entity_ids_sorted() {
                if let Some(p) = play.world.get::<PresentedPose>(e) {
                    presented.push((e, p.clone()));
                }
            }
            (play.hash(), presented.into_iter().map(|(_, p)| p).collect())
        })
        .collect()
}

#[test]
fn rig_evaluation_order_is_stable_across_runs() {
    let forward: Vec<u64> = (1..=40).collect();
    let backward: Vec<u64> = forward.iter().rev().copied().collect();
    let first = crowd(&forward, 30);
    assert_eq!(first, crowd(&forward, 30), "run to run");
    assert_eq!(
        first,
        crowd(&backward, 30),
        "whatever order they were spawned in"
    );
    assert_eq!(first[0].1.len(), 20, "the Presentation half is presented");
    let rest = PresentedPose::from(arm::skeleton().rest_pose());
    assert!(
        first[0].1.iter().all(|p| *p != rest),
        "every presented arm is solved"
    );
    // The compiled order is the same whenever the rig is compiled.
    let skeleton = arm::skeleton();
    let a = concordia_rig::program::compile(&reach_rig(), &skeleton, &BuiltinUnits).unwrap();
    let b = concordia_rig::program::compile(&reach_rig(), &skeleton, &BuiltinUnits).unwrap();
    assert!(
        a.order(concordia_rig::program::RigEvent::Forward)
            .eq(b.order(concordia_rig::program::RigEvent::Forward))
    );
}

#[test]
fn bone_attachment_follows_a_simulation_rig() {
    let skeleton = arm::skeleton();
    for mode in [RigMode::Simulation, RigMode::Presentation] {
        let mut world = World::new();
        let body = character(&mut world, 1, reach(mode, Vec3::new(0.5, 3.0, 1.0)));
        let held = id(100);
        world.spawn_with_id(held).unwrap();
        world.insert(held, Transform::default()).unwrap();
        world.insert(held, Parent(body)).unwrap();
        world
            .insert(
                held,
                BoneAttachment {
                    bone: "hand".into(),
                },
            )
            .unwrap();
        let mut play = Play::new(world, 1);
        play.step(1);
        let attached = play.world.get::<Transform>(held).unwrap().translation;
        match mode {
            RigMode::Simulation => {
                let pose = play.world.get::<Pose>(body).unwrap();
                let hand = hand_entity_space(&skeleton, pose);
                assert!(
                    (attached - hand).length() < 1e-5,
                    "the attachment is on the solved hand the same tick: {attached} vs {hand}"
                );
                let rest = hand_entity_space(&skeleton, &skeleton.rest_pose());
                assert!((attached - rest).length() > 0.1, "and that hand moved");
            }
            RigMode::Presentation => {
                // A Presentation rig's pose is drawn only: attachments are simulation.
                assert_eq!(
                    attached,
                    Transform::default().translation,
                    "no hashed pose, so nothing to follow"
                );
            }
        }
    }
}

#[test]
fn rig_instance_roundtrips_in_scene_text() {
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_assets::register_types(&mut registry).unwrap();
    register_types(&mut registry).unwrap();
    let mut instance = reach(RigMode::Simulation, Vec3::new(0.25, 1.5, -0.5));
    instance.controls.insert("lift".into(), Value::F32(0.75));
    instance.params.insert("gain".into(), Value::F32(0.5));
    instance.params.insert("aim".into(), Value::Vec3(Vec3::Z));
    instance.weight = 0.8;
    let mut world = World::new();
    world.spawn_with_id(id(1)).unwrap();
    world.insert(id(1), instance.clone()).unwrap();
    world
        .insert(id(1), RigInstance::new(rig_ref(IDLE)))
        .unwrap();
    world.spawn_with_id(id(2)).unwrap();
    world.insert(id(2), instance.clone()).unwrap();
    let meta = concordia_scene::SceneMeta {
        id: "0193d1a0-0000-7000-8000-0000000000f0".parse().unwrap(),
        name: "rigs".into(),
    };
    let doc = concordia_scene::snapshot_world(&meta, &world).unwrap();
    let text = concordia_scene::write_scene(&doc).unwrap();
    insta::assert_snapshot!("rig_instance_in_scene", text);
    let back = concordia_scene::read_scene(&text, &registry).unwrap();
    let mut loaded = World::new();
    concordia_scene::load_into_world(&back, &mut loaded, &registry).unwrap();
    assert_eq!(loaded.get::<RigInstance>(id(2)), Some(&instance));
    assert_eq!(
        loaded.get::<RigInstance>(id(1)),
        Some(&RigInstance::new(rig_ref(IDLE))),
        "defaults: Presentation, no values, weight 1"
    );
    assert_eq!(
        concordia_scene::write_scene(&back).unwrap(),
        text,
        "canonical"
    );
    // Omitted fields take their defaults.
    let short: RigInstance = serde_json::from_value(serde_json::json!({"rig": IDLE})).unwrap();
    assert_eq!(short, RigInstance::new(rig_ref(IDLE)));
    assert_eq!(short.mode, RigMode::Presentation);
}

/// The arm's rest pose, the reach rig bound to it, and an instance reaching for `target`.
fn bound_reach(target: Vec3) -> (Pose, BoundRig, RigInstance) {
    let skeleton = Arc::new(arm::skeleton());
    let rest = skeleton.rest_pose();
    let bound = BoundRig::compile(&reach_rig(), skeleton, &BuiltinUnits).unwrap();
    (rest, bound, reach(RigMode::Simulation, target))
}

#[test]
fn weight_blends_the_solved_pose_over_the_input() {
    let (rest, bound, mut instance) = bound_reach(Vec3::new(0.3, 2.5, 0.8));
    let full = bound
        .solve(&rest, &Transform::default(), &instance, None)
        .unwrap();
    assert_ne!(full, rest, "the rig moves the arm at weight 1");
    instance.weight = 0.0;
    assert_eq!(
        bound
            .solve(&rest, &Transform::default(), &instance, None)
            .unwrap(),
        rest,
        "weight 0 leaves the input"
    );
    instance.weight = 0.25;
    let quarter = bound
        .solve(&rest, &Transform::default(), &instance, None)
        .unwrap();
    for (j, got) in quarter.bones.iter().enumerate() {
        let want = concordia_anim::blend_transform(&rest.bones[j], &full.bones[j], 0.25);
        assert_eq!(
            arm::bits(got),
            arm::bits(&want),
            "bone {j}: a quarter of the way from the input to the solved pose"
        );
    }
}

#[test]
fn controls_drive_the_solve_and_unknown_names_are_skipped() {
    let target = Vec3::new(0.3, 2.5, 0.8);
    let (rest, bound, instance) = bound_reach(target);
    let skeleton = bound.skeleton().clone();
    let solved = bound
        .solve(&rest, &Transform::default(), &instance, None)
        .unwrap();
    let hand = hand_entity_space(&skeleton, &solved);
    assert!(
        (hand - target).length() < 1e-5,
        "the hand is at the control: {hand}"
    );
    // Without the control, the hand goes to the control's initial value.
    let initial = RigInstance::new(rig_ref(RIG));
    let solved_initial = bound
        .solve(&rest, &Transform::default(), &initial, None)
        .unwrap();
    let at_initial = hand_entity_space(&skeleton, &solved_initial);
    assert!(
        (at_initial - Vec3::new(1.0, 2.0, 0.0)).length() < 1e-5,
        "{at_initial}"
    );
    // An unknown control and a parameter of the wrong kind are skipped; the rest still solves.
    let mut noisy = instance.clone();
    noisy.controls.insert("nope".into(), Value::F32(1.0));
    noisy.params.insert("gain".into(), Value::Bool(true));
    assert_eq!(
        bound
            .solve(&rest, &Transform::default(), &noisy, None)
            .unwrap(),
        solved,
        "skipped values change nothing else"
    );
}

#[test]
fn world_space_controls_use_the_characters_transform() {
    let target = Vec3::new(5.5, 2.0, 1.0);
    let (rest, bound, instance) = bound_reach(target);
    let world = Transform {
        rotation: arm::about_z(90.0),
        ..at(5.0, 0.0, 0.0)
    };
    let solved = bound.solve(&rest, &world, &instance, None).unwrap();
    let want = concordia_anim::transform_matrix(&world)
        .inverse()
        .transform_point3(target);
    let hand = hand_entity_space(bound.skeleton(), &solved);
    assert!(
        (hand - want).length() < 1e-4,
        "the world-space control lands in the character's space: {hand} vs {want}"
    );
}

#[test]
fn simulation_rig_without_a_player_starts_from_rest_every_tick() {
    // At gain 0.5 the reach rig moves the hand half way from wherever it is, so a rig that
    // solved over its own last output would keep moving.
    let mut world = World::new();
    let mut instance = reach(RigMode::Simulation, Vec3::new(0.3, 2.5, 0.8));
    instance.params.insert("gain".into(), Value::F32(0.5));
    let e = character(&mut world, 1, instance);
    world.remove::<Velocity>(e).unwrap();
    let mut play = Play::new(world, 1);
    play.step(1);
    let first = play.world.get::<Pose>(e).unwrap().clone();
    assert_ne!(first, arm::skeleton().rest_pose(), "the rig moved the hand");
    for _ in 0..3 {
        play.step(1);
        assert_eq!(
            arm::pose_bits(play.world.get::<Pose>(e).unwrap()),
            arm::pose_bits(&first),
            "each tick solves over the rest pose again"
        );
    }
}

#[test]
fn presentation_rig_solves_over_the_characters_pose() {
    let mut world = World::new();
    let e = character(
        &mut world,
        1,
        reach(RigMode::Presentation, Vec3::new(0.3, 2.5, 0.8)),
    );
    // A pose some other system wrote (an animation graph, say): the leg is bent.
    let mut posed = arm::skeleton().rest_pose();
    posed.bones[arm::LEG].rotation = arm::about_z(40.0);
    world.insert(e, posed.clone()).unwrap();
    let mut play = Play::new(world, 1);
    play.step(1);
    let presented = Pose::from(play.world.get::<PresentedPose>(e).unwrap());
    assert_eq!(
        arm::bits(&presented.bones[arm::LEG]),
        arm::bits(&posed.bones[arm::LEG]),
        "bones the rig doesn't write keep the character's pose, not the rest pose"
    );
    assert_ne!(presented.bones[HAND], posed.bones[HAND], "and the rig ran");
    assert_eq!(play.world.get::<Pose>(e), Some(&posed), "Pose is untouched");
}

#[test]
fn prepare_world_makes_presented_pose_presentation_only_before_any_exists() {
    let mut world = World::new();
    assert!(!world.is_presentation("PresentedPose"));
    prepare_world(&RigLibrary::new(), &mut world);
    assert!(
        world.is_presentation("PresentedPose"),
        "declared at play start, before rig.present writes one"
    );
}
