//! Live control playback (M12 12.10b, R18): `RigClipPlayer` samples a `.clip.ron`'s control
//! channels into `RigInstance.controls` before the rig solves, on hand-built play worlds over the
//! six-bone test arm, with no change to anim's graph format or evaluator.

mod support;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_anim::curve::{Interp, Tangent};
use concordia_anim::{
    AnimGraphPlayer, AnimLibrary, BoundClip, BoundGraph, Clip, Key, Pose, Skeleton,
};
use concordia_assets::{
    AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, Interpolation, Skinned,
};
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Quat, Vec3};
use concordia_core::time::TickRate;
use concordia_rig::engine::{
    BoundRig, ClipControls, RigClipPlayer, RigClips, RigInstance, RigLibrary, RigMode,
    add_clip_processor, add_processors, prepare_world,
};
use concordia_rig::format::Value;
use concordia_rig::unit::BuiltinUnits;
use concordia_scene::builtin::Transform;
use concordia_terra::{SimLoop, World, WorldHash};
use support::arm::{self, HAND, LEG, at};

const SKIN: &str = "asset:0193d1a0-0000-7000-8000-000000000001#skin/0";
const RIG: &str = "asset:0193d1a0-0000-7000-8000-0000000000a1";
const GRAPH: &str = "asset:0193d1a0-0000-7000-8000-0000000000b1";
const WALK: &str = "asset:0193d1a0-0000-7000-8000-0000000000b2#clip/walk";
const WAVE: &str = "assets/anim/clips/wave.clip.ron";
const TWIST: &str = "assets/anim/clips/twist.clip.ron";

fn skin() -> AssetRef {
    SKIN.parse().unwrap()
}

/// Places the hand at the world-space control `reach`.
fn reach_rig() -> concordia_rig::Rig {
    arm::rig(
        r#"controls: {
            "reach": (value: Transform, space: World, initial: Some(Transform((translation: (1.0, 2.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0))))),
            "gain": (value: F32, initial: Some(F32(1.0))),
            "on": (value: Bool, initial: Some(Bool(false))),
        },
        units: {
            "place": SetBone(bone: "hand", space: Component, value: Control("reach"), weight: Lit(F32(1.0)), propagate: true),
        },
        forward: ["place"]"#,
    )
}

fn key(frame: u32, value: f32, interp: Interp) -> Key {
    Key {
        frame,
        value,
        interp,
        tangent: Tangent::Auto,
    }
}

/// One second at 30 fps, looping: the hand swings along x, rises along y and rolls about z.
fn wave() -> Clip {
    Clip {
        looping: true,
        rig: Some(RIG.parse().unwrap()),
        curves: BTreeMap::from([
            (
                "reach.translation.x".to_owned(),
                vec![
                    key(0, 1.0, Interp::Cubic),
                    key(15, 2.0, Interp::Cubic),
                    key(30, 1.0, Interp::Cubic),
                ],
            ),
            (
                "reach.translation.y".to_owned(),
                vec![key(0, 2.0, Interp::Linear), key(30, 3.0, Interp::Linear)],
            ),
            (
                "reach.rotation.z".to_owned(),
                vec![key(0, 0.0, Interp::Linear), key(30, 90.0, Interp::Linear)],
            ),
        ]),
        bones: BTreeMap::new(),
        events: BTreeMap::new(),
        ..Clip::new(30, 30)
    }
}

fn rigs() -> Arc<RigLibrary> {
    let bound = BoundRig::compile(&reach_rig(), Arc::new(arm::skeleton()), &BuiltinUnits).unwrap();
    let mut library = RigLibrary::new();
    library.insert(RIG.parse().unwrap(), skin(), bound);
    Arc::new(library)
}

/// Two rotation axes of `reach` keyed together, a number control and a flag, over one second.
fn twist() -> Clip {
    let linear = |a: f32, b: f32| vec![key(0, a, Interp::Linear), key(30, b, Interp::Linear)];
    Clip {
        curves: BTreeMap::from([
            ("reach.rotation.x".to_owned(), linear(0.0, 60.0)),
            ("reach.rotation.z".to_owned(), linear(0.0, 90.0)),
            ("gain.value".to_owned(), linear(0.0, 0.5)),
            ("on.value".to_owned(), linear(0.0, 1.0)),
        ]),
        ..wave()
    }
}

fn clips() -> Arc<RigClips> {
    let mut clips = RigClips::new();
    clips.insert(WAVE, &wave()).unwrap();
    clips.insert(TWIST, &twist()).unwrap();
    Arc::new(clips)
}

/// `walk`: the leg slides from x = 0 to x = 0.5 and back over one second, looping.
fn walk() -> ClipData {
    ClipData {
        name: "walk".into(),
        duration: 1.0,
        frame_rate: None,
        events: Vec::new(),
        channels: vec![Channel {
            target: "0193d1a0-0000-7000-8000-0000000000b2".parse().unwrap(),
            target_name: "leg".into(),
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.5, 1.0],
            values: vec![0.0, -1.0, 0.0, 0.5, -1.0, 0.0, 0.0, -1.0, 0.0],
        }],
        properties: Vec::new(),
    }
}

/// The animation library: the arm's skeleton, and a graph that plays `walk`.
fn anim() -> AnimLibrary {
    let skeleton = arm::skeleton();
    let graph = AnimGraph {
        version: concordia_assets::ANIMGRAPH_VERSION,
        parameters: BTreeMap::new(),
        nodes: BTreeMap::from([(
            "walk".to_owned(),
            AnimNode::Clip {
                clip: WALK.parse().unwrap(),
                looping: true,
                start_position: 0.0,
            },
        )]),
        root: "walk".into(),
        layout: Default::default(),
    };
    let bound = BoundGraph::bind(&graph, &skeleton, &mut |_| {
        BoundClip::bind(&walk(), &skeleton)
    })
    .unwrap();
    let mut anim = AnimLibrary::new();
    anim.insert_graph(GRAPH.parse().unwrap(), skin(), bound);
    anim.insert_skeleton(skin(), skeleton);
    anim
}

/// A play world running anim, the clip player and the rigs on `threads` threads.
struct Play {
    world: World,
    sim: SimLoop,
    jobs: JobSystem,
}

impl Play {
    fn new(mut world: World, threads: usize) -> Self {
        let rigs = rigs();
        let mut schedule = concordia_scene::builtin::headless_schedule();
        concordia_anim::add_processors(&mut schedule, Arc::new(anim()));
        add_processors(&mut schedule, rigs.clone());
        add_clip_processor(&mut schedule, rigs.clone(), clips());
        prepare_world(&rigs, &mut world);
        let sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
        let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
        Self { world, sim, jobs }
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

/// A Simulation-rigged arm at x = `n`, with `player` if given (and the walk graph if `walking`).
fn character(world: &mut World, n: u64, player: Option<RigClipPlayer>, walking: bool) -> EntityId {
    let e = id(n);
    world.spawn_with_id(e).unwrap();
    world.insert(e, at(n as f32, 0.0, 0.0)).unwrap();
    world.insert(e, Skinned { skin: skin() }).unwrap();
    world
        .insert(
            e,
            RigInstance::new(RIG.parse().unwrap()).with_mode(RigMode::Simulation),
        )
        .unwrap();
    if let Some(player) = player {
        world.insert(e, player).unwrap();
    }
    if walking {
        world
            .insert(e, AnimGraphPlayer::new(GRAPH.parse().unwrap()))
            .unwrap();
    }
    e
}

/// The player of character `n` in the crowd: staggered start times and three speeds.
fn crowd_player(n: u64) -> RigClipPlayer {
    let mut player = RigClipPlayer::new(WAVE);
    player.time = (n % 7) as f32 * 0.1;
    player.speed = 1.0 + (n % 3) as f32 * 0.5;
    player
}

/// 300 waving arms (several parallel pieces) on `threads` threads: the hash after every tick.
fn crowd(threads: usize, ticks: u32) -> (Vec<WorldHash>, Play) {
    let mut world = World::new();
    for n in 1..=300 {
        character(&mut world, n, Some(crowd_player(n)), false);
    }
    let mut play = Play::new(world, threads);
    let hashes = (0..ticks)
        .map(|_| {
            play.step(1);
            play.hash()
        })
        .collect();
    (hashes, play)
}

fn reach_of(world: &World, e: EntityId) -> Transform {
    match world.get::<RigInstance>(e).unwrap().controls.get("reach") {
        Some(Value::Transform(t)) => *t,
        other => panic!("the clip player sets `reach`: {other:?}"),
    }
}

fn hand_entity_space(skeleton: &Skeleton, pose: &Pose) -> Vec3 {
    skeleton
        .entity_matrix(pose, HAND)
        .unwrap()
        .w_axis
        .truncate()
}

#[test]
fn control_clip_drives_a_live_rig_deterministically() {
    let (one, play) = crowd(1, 90);
    let (eight, _) = crowd(8, 90);
    assert_eq!(one, eight, "the same hashes at 1 and 8 threads, every tick");

    // The players advanced, and each control holds the clip sampled at its player's time.
    let clips = clips();
    let curves = clips.get(WAVE).unwrap().curves();
    let skeleton = arm::skeleton();
    for n in [1, 2, 3, 150, 300] {
        let e = id(n);
        let player = play.world.get::<RigClipPlayer>(e).unwrap();
        assert!(
            player.time >= 0.0 && player.time < 1.0,
            "loops: {}",
            player.time
        );
        assert_ne!(player.time, crowd_player(n).time, "advanced");
        let reach = reach_of(&play.world, e);
        let t = player.time;
        assert_eq!(
            reach.translation.x,
            curves.sample("reach.translation.x", t).unwrap()
        );
        assert_eq!(
            reach.translation.y,
            curves.sample("reach.translation.y", t).unwrap()
        );
        assert_eq!(
            reach.translation.z, 0.0,
            "unkeyed axes keep the initial value"
        );
        let roll = curves.sample("reach.rotation.z", t).unwrap();
        let expected = Quat::from_rotation_z(roll.to_radians());
        assert!(
            reach.rotation.dot(expected).abs() > 1.0 - 1e-5,
            "{:?} vs {roll}°",
            reach.rotation
        );
        // The rig solved over it: the hand is at the control, in the character's space.
        let pose = play.world.get::<Pose>(e).unwrap();
        let hand = hand_entity_space(&skeleton, pose);
        let target = reach.translation - Vec3::new(n as f32, 0.0, 0.0);
        assert!((hand - target).length() < 1e-4, "{n}: {hand} vs {target}");
    }

    // Without players the same crowd hashes differently: the clip is what moves the hands.
    let mut world = World::new();
    for n in 1..=300 {
        character(&mut world, n, None, false);
    }
    let mut still = Play::new(world, 8);
    still.step(90);
    assert_ne!(still.hash(), *one.last().unwrap());
}

#[test]
fn clip_player_weight_and_speed_shape_the_controls() {
    // Weight 0 leaves the controls alone; 0.5 blends from the rig's initial value, without
    // compounding tick to tick; speed 0 holds the time.
    let mut world = World::new();
    let mut zero = RigClipPlayer::new(WAVE);
    zero.weight = 0.0;
    let mut half = RigClipPlayer::new(WAVE);
    half.weight = 0.5;
    half.time = 0.5;
    half.speed = 0.0;
    character(&mut world, 1, Some(zero), false);
    character(&mut world, 2, Some(half), false);
    let mut play = Play::new(world, 1);
    play.step(10);
    let instance = play.world.get::<RigInstance>(id(1)).unwrap();
    assert!(instance.controls.is_empty(), "{:?}", instance.controls);
    assert!(
        play.world.get::<RigClipPlayer>(id(1)).unwrap().time > 0.0,
        "a weightless player still advances"
    );
    let held = reach_of(&play.world, id(2));
    assert_eq!(play.world.get::<RigClipPlayer>(id(2)).unwrap().time, 0.5);
    // At frame 15: x = 2.0 (a key), y = 2.5, roll 45°; halfway from (1, 2, 0) and no roll.
    assert!(
        (held.translation - Vec3::new(1.5, 2.25, 0.0)).length() < 1e-5,
        "{held:?}"
    );
    let expected = Quat::from_rotation_z(22.5f32.to_radians());
    assert!(
        held.rotation.dot(expected).abs() > 1.0 - 1e-5,
        "{:?}",
        held.rotation
    );
    play.step(10);
    assert_eq!(reach_of(&play.world, id(2)), held, "no compounding");
}

#[test]
fn control_clip_layers_over_a_graph_driven_pose() {
    // The same walking character, with and without the waving rig.
    let walking = |player: Option<RigClipPlayer>, rigged: bool| {
        let mut world = World::new();
        let e = character(&mut world, 1, player, true);
        if !rigged {
            world.remove::<RigInstance>(e).unwrap();
        }
        let mut play = Play::new(world, 2);
        let mut poses = Vec::new();
        for _ in 0..40 {
            play.step(1);
            poses.push(play.world.get::<Pose>(e).unwrap().clone());
        }
        (poses, play)
    };
    let (graph_only, _) = walking(None, false);
    let (layered, play) = walking(Some(RigClipPlayer::new(WAVE)), true);
    let skeleton = arm::skeleton();
    for (tick, (body, both)) in graph_only.iter().zip(&layered).enumerate() {
        assert_eq!(
            both.bones[LEG], body.bones[LEG],
            "tick {tick}: the graph's leg survives the rig"
        );
    }
    // The leg really walks, and the hand really follows the clip on top of it.
    assert_ne!(graph_only[5].bones[LEG], graph_only[20].bones[LEG]);
    let reach = reach_of(&play.world, id(1));
    let hand = hand_entity_space(&skeleton, layered.last().unwrap());
    assert!(
        (hand - (reach.translation - Vec3::X)).length() < 1e-4,
        "{hand} vs {reach:?}"
    );
    let early = hand_entity_space(&skeleton, &layered[5]);
    assert!(
        (hand - early).length() > 0.05,
        "the hand moves with the clip"
    );
    assert!(
        (hand_entity_space(&skeleton, graph_only.last().unwrap()) - hand).length() > 0.05,
        "and away from where the graph alone holds it"
    );
}

#[test]
fn clip_player_blends_asymmetric_weights_and_clamps_above_one() {
    // At frame 15 the clip holds x = 2, y = 2.5 and a 45° roll; the initial value is (1, 2, 0).
    let held = |weight: f32| {
        let mut player = RigClipPlayer::new(WAVE);
        (player.weight, player.time, player.speed) = (weight, 0.5, 0.0);
        let mut world = World::new();
        character(&mut world, 1, Some(player), false);
        let mut play = Play::new(world, 1);
        play.step(1);
        reach_of(&play.world, id(1))
    };
    // A quarter of the way from the initial value to the clip's, not three quarters.
    let quarter = held(0.25);
    assert!(
        (quarter.translation - Vec3::new(1.25, 2.125, 0.0)).length() < 1e-5,
        "{quarter:?}"
    );
    let expected = Quat::from_rotation_z(11.25f32.to_radians());
    assert!(
        quarter.rotation.dot(expected).abs() > 1.0 - 1e-5,
        "{quarter:?}"
    );
    // Weights above one are the clip's values, never an extrapolation past them.
    let full = held(1.0);
    assert_eq!(held(2.0), full);
    assert!(
        (full.translation - Vec3::new(2.0, 2.5, 0.0)).length() < 1e-5,
        "{full:?}"
    );
}

#[test]
fn non_looping_clip_player_holds_its_last_frame() {
    let mut player = RigClipPlayer::new(WAVE);
    (player.looping, player.time) = (false, 0.9);
    let mut world = World::new();
    character(&mut world, 1, Some(player), false);
    let mut play = Play::new(world, 1);
    play.step(20);
    let player = play.world.get::<RigClipPlayer>(id(1)).unwrap();
    assert_eq!(player.time, 1.0, "clamped at the end, not wrapped");
    play.step(5);
    assert_eq!(play.world.get::<RigClipPlayer>(id(1)).unwrap().time, 1.0);
}

#[test]
fn rotation_axes_number_and_flag_channels_set_their_controls() {
    // Frame 15 of `twist`: 30° about x and 45° about z, gain 0.25, flag 0.5 (on at one half).
    let mut player = RigClipPlayer::new(TWIST);
    (player.time, player.speed) = (0.5, 0.0);
    let mut world = World::new();
    character(&mut world, 1, Some(player), false);
    let mut play = Play::new(world, 1);
    play.step(1);
    let instance = play.world.get::<RigInstance>(id(1)).unwrap();
    let reach = reach_of(&play.world, id(1));
    // X first, then Z, about the fixed axes (`EulerOrder::Xyz` = z · y · x).
    let expected =
        Quat::from_rotation_z(45f32.to_radians()) * Quat::from_rotation_x(30f32.to_radians());
    assert!(reach.rotation.dot(expected).abs() > 1.0 - 1e-5, "{reach:?}");
    let reversed =
        Quat::from_rotation_x(30f32.to_radians()) * Quat::from_rotation_z(45f32.to_radians());
    assert!(
        reach.rotation.dot(reversed).abs() < 1.0 - 1e-3,
        "the order matters"
    );
    assert_eq!(
        reach.translation,
        Vec3::new(1.0, 2.0, 0.0),
        "unkeyed: initial"
    );
    match instance.controls.get("gain") {
        Some(Value::F32(g)) => assert!((g - 0.25).abs() < 1e-6, "{g}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(instance.controls.get("on"), Some(&Value::Bool(true)));
}

#[test]
fn clip_controls_clamp_their_weight_to_0_and_1() {
    let controls = ClipControls::new(["grip.value"]);
    let initial: BTreeMap<String, Value> = [("grip".to_owned(), Value::F32(0.25))].into();
    let at = |w: f32| controls.values(|_| Some(1.0), &initial, w);
    let grip = |w: f32| at(w)[0].1;
    assert_eq!(
        grip(-0.5),
        Value::F32(0.25),
        "below 0 keeps the initial value"
    );
    assert_eq!(
        grip(f32::NAN),
        Value::F32(0.25),
        "NaN keeps the initial value"
    );
    assert_eq!(grip(0.5), Value::F32(0.625));
    assert_eq!(grip(2.0), Value::F32(1.0), "above 1 is the keyed value");
}
