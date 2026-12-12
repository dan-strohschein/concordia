//! Sampling throughput (`just bench -p concordia-anim`); results recorded in `BASELINE.md`.
#![allow(missing_docs)]

use std::hint::black_box;
use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_anim::{
    AnimGraphPlayer, AnimLibrary, AnimPlayer, BoneAttachment, BoundClip, BoundGraph, Joint,
    Skeleton, add_processors,
};
use concordia_assets::{
    AdvanceMode, AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, ClipEvent,
    FadeCurve, Interpolation, Parameter, Skinned, StateTransition, SwitchMode,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_core::time::TickRate;
use concordia_scene::builtin::{Parent, Transform};
use concordia_terra::{Schedule, SimLoop, World};
use criterion::{Criterion, criterion_group, criterion_main};

const BONES: usize = 65;
const CHARACTERS: usize = 1_000;
const KEYS: usize = 31;

fn skeleton() -> Skeleton {
    let joints = (0..BONES)
        .map(|j| Joint {
            name: format!("bone{j}"),
            parent: j.checked_sub(1),
            offset: Mat4::IDENTITY,
            rest: Transform {
                translation: Vec3::Y * 0.1,
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            },
            inverse_bind: Mat4::IDENTITY,
        })
        .collect();
    Skeleton::new(joints).unwrap()
}

/// One second at 30 fps: translation, rotation and scale keys on every bone.
fn clip() -> ClipData {
    let times: Vec<f32> = (0..KEYS).map(|k| k as f32 / 30.0).collect();
    let target: EntityId = "018bcfe5-6800-7000-a424-6c55076b137f".parse().unwrap();
    let channel = |j: usize, path: ChannelPath, values: Vec<f32>| Channel {
        target,
        target_name: format!("bone{j}"),
        path,
        interpolation: Interpolation::Linear,
        times: times.clone(),
        values,
    };
    let mut channels = Vec::new();
    for j in 0..BONES {
        let t = times.iter().flat_map(|t| [*t, 0.1, 0.0]).collect();
        let r = times
            .iter()
            .flat_map(|t| Quat::from_rotation_x(t + j as f32 * 0.01).to_array())
            .collect();
        let s = times.iter().flat_map(|t| [1.0 + t; 3]).collect();
        channels.push(channel(j, ChannelPath::Translation, t));
        channels.push(channel(j, ChannelPath::Rotation, r));
        channels.push(channel(j, ChannelPath::Scale, s));
    }
    ClipData {
        name: "bench".into(),
        duration: 1.0,
        frame_rate: Some(30.0),
        events: Vec::new(),
        channels,
        properties: Vec::new(),
    }
}

fn sample(c: &mut Criterion) {
    let skeleton = skeleton();
    let bound = BoundClip::bind(&clip(), &skeleton).unwrap();
    let mut poses = vec![skeleton.rest_pose(); CHARACTERS];
    c.bench_function("sample_1000_characters_65_bones", |b| {
        b.iter(|| {
            for (i, pose) in poses.iter_mut().enumerate() {
                skeleton.reset(pose);
                bound.sample(black_box(i as f32 * 0.00097), pose).unwrap();
            }
        });
    });
}

fn tick(c: &mut Criterion) {
    let skin: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#skin/0"
        .parse()
        .unwrap();
    let clip_ref: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#clip/bench"
        .parse()
        .unwrap();
    let skeleton = skeleton();
    let bound = BoundClip::bind(&clip(), &skeleton).unwrap();
    let mut library = AnimLibrary::new();
    library.insert_clip(clip_ref.clone(), skin.clone(), bound);
    library.insert_skeleton(skin.clone(), skeleton);
    let library = Arc::new(library);
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    for _ in 0..CHARACTERS {
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, Skinned { skin: skin.clone() }).unwrap();
        world.insert(id, AnimPlayer::new(clip_ref.clone())).unwrap();
    }
    concordia_anim::insert_rest_poses(&library, &mut world);
    let mut schedule = Schedule::new();
    add_processors(&mut schedule, library);
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    for threads in [1, 8] {
        let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
        c.bench_function(&format!("tick_1000_characters_{threads}_threads"), |b| {
            b.iter(|| sim.step(&mut world, &jobs, 1));
        });
    }
    c.bench_function("world_hash_1000_poses", |b| {
        b.iter(|| black_box(world.state_hash().unwrap()));
    });
}

/// Idle and walk states: walk is a `Blend2` of two clips under a one-shot of a third.
fn locomotion(clip: &AssetRef) -> AnimGraph {
    let clip_node = |looping| AnimNode::Clip {
        clip: clip.clone(),
        looping,
        start_position: 0.0,
    };
    let nodes = [
        ("idle", clip_node(true)),
        ("slow", clip_node(true)),
        ("fast", clip_node(true)),
        ("swing", clip_node(false)),
        (
            "gait",
            AnimNode::Blend2 {
                a: "slow".into(),
                b: "fast".into(),
                amount: "speed".into(),
                filter: vec![],
            },
        ),
        (
            "walk",
            AnimNode::OneShot {
                base: "gait".into(),
                shot: "swing".into(),
                request: "attack".into(),
                fade_in: 0.1,
                fade_out: 0.2,
                fade_in_curve: FadeCurve::Linear,
                fade_out_curve: FadeCurve::Linear,
                break_loop_at_end: false,
                filter: (0..BONES / 2).map(|j| format!("bone{j}")).collect(),
                abort: None,
                fade_out_request: None,
                abort_on_reset: false,
                autorestart: false,
                autorestart_delay: 1.0,
                autorestart_random_delay: 0.0,
                mix: concordia_assets::MixMode::Blend,
                reference: None,
            },
        ),
        (
            "moves",
            AnimNode::StateMachine {
                states: [("idle", "idle"), ("walk", "walk")]
                    .into_iter()
                    .map(|(s, n)| (s.to_owned(), n.to_owned()))
                    .collect(),
                start: "walk".into(),
                transitions: vec![
                    StateTransition {
                        from: "walk".into(),
                        to: "idle".into(),
                        switch: SwitchMode::Immediate,
                        advance: AdvanceMode::Enabled,
                        condition: None,
                        expression: None,
                        xfade: 0.2,
                        curve: FadeCurve::Linear,
                        reset: true,
                        priority: 1,
                        break_loop_at_end: false,
                        trigger_time: None,
                    },
                    StateTransition {
                        from: "idle".into(),
                        to: "walk".into(),
                        switch: SwitchMode::Immediate,
                        advance: AdvanceMode::Enabled,
                        condition: None,
                        expression: None,
                        xfade: 0.2,
                        curve: FadeCurve::Linear,
                        reset: true,
                        priority: 1,
                        break_loop_at_end: false,
                        trigger_time: None,
                    },
                ],
                max_transitions_per_tick: 1,
            },
        ),
    ];
    AnimGraph {
        version: concordia_assets::ANIMGRAPH_VERSION,
        parameters: [
            ("speed".to_owned(), Parameter::Float(0.5)),
            ("attack".to_owned(), Parameter::Trigger),
        ]
        .into_iter()
        .collect(),
        nodes: nodes.into_iter().map(|(n, d)| (n.to_owned(), d)).collect(),
        root: "moves".into(),
        layout: Default::default(),
    }
}

/// 1,000 characters through `locomotion`, each with an active one-shot (three clips blended).
fn graph(c: &mut Criterion) {
    let skin: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#skin/0"
        .parse()
        .unwrap();
    let clip_ref: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#clip/bench"
        .parse()
        .unwrap();
    let graph_ref: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f"
        .parse()
        .unwrap();
    let skeleton = skeleton();
    let bound = BoundClip::bind(&clip(), &skeleton).unwrap();
    let graph = BoundGraph::bind(
        &locomotion(&clip_ref),
        &skeleton,
        &mut |_| Ok(bound.clone()),
    )
    .unwrap();
    let mut library = AnimLibrary::new();
    library.insert_graph(graph_ref.clone(), skin.clone(), graph);
    library.insert_skeleton(skin.clone(), skeleton);
    let library = Arc::new(library);
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    for i in 0..CHARACTERS {
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, Skinned { skin: skin.clone() }).unwrap();
        let mut player = AnimGraphPlayer::new(graph_ref.clone());
        player.floats.insert("speed".into(), (i % 10) as f32 / 10.0);
        world.insert(id, player).unwrap();
    }
    concordia_anim::insert_rest_poses(&library, &mut world);
    let mut schedule = Schedule::new();
    add_processors(&mut schedule, library);
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    for threads in [1, 8] {
        let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
        c.bench_function(&format!("graph_1000_characters_{threads}_threads"), |b| {
            b.iter(|| {
                // Keep every one-shot playing: fire it again before it ends.
                let mut q = world.query::<&mut AnimGraphPlayer>().unwrap();
                q.for_each(&mut world, |_, p| p.triggers.push("attack".into()));
                sim.step(&mut world, &jobs, 1);
            });
        });
    }
}

/// 1,000 clip players whose clip has four events a second, each with an item on its last bone.
fn events_and_attachments(c: &mut Criterion) {
    let skin: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#skin/0"
        .parse()
        .unwrap();
    let clip_ref: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#clip/bench"
        .parse()
        .unwrap();
    let skeleton = skeleton();
    let mut data = clip();
    data.events = (0..4)
        .map(|i| ClipEvent {
            time: i as f32 * 0.25,
            name: format!("event{i}"),
        })
        .collect();
    let bound = BoundClip::bind(&data, &skeleton).unwrap();
    let mut library = AnimLibrary::new();
    library.insert_clip(clip_ref.clone(), skin.clone(), bound);
    library.insert_skeleton(skin.clone(), skeleton);
    let library = Arc::new(library);
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    for i in 0..CHARACTERS {
        let id = world.spawn(&mut ids).unwrap();
        world.insert(id, Transform::default()).unwrap();
        world.insert(id, Skinned { skin: skin.clone() }).unwrap();
        let mut player = AnimPlayer::new(clip_ref.clone());
        player.time = (i % 60) as f32 / 60.0;
        world.insert(id, player).unwrap();
        let item = world.spawn(&mut ids).unwrap();
        world.insert(item, Parent(id)).unwrap();
        world.insert(item, Transform::default()).unwrap();
        world
            .insert(
                item,
                BoneAttachment {
                    bone: format!("bone{}", BONES - 1),
                },
            )
            .unwrap();
    }
    concordia_anim::insert_rest_poses(&library, &mut world);
    let mut schedule = Schedule::new();
    add_processors(&mut schedule, library);
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    for threads in [1, 8] {
        let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
        c.bench_function(
            &format!("events_attachments_1000_characters_{threads}_threads"),
            |b| {
                b.iter(|| sim.step(&mut world, &jobs, 1));
            },
        );
    }
}

/// Characters on a 2 m grid with a viewer at its center: one tick at full rate (no profiles,
/// before 2.4b.1) and with simulation LOD (profiles, `terra.lod`; 2.4b.1).
fn lod_ticks(c: &mut Criterion) {
    use concordia_scene::builtin::lod_position;
    use concordia_terra::{LodProfile, LodViewer, Phase, lod_system};
    let skin: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#skin/0"
        .parse()
        .unwrap();
    let clip_ref: AssetRef = "asset:018bcfe5-6800-7000-a424-6c55076b137f#clip/bench"
        .parse()
        .unwrap();
    let skeleton = skeleton();
    let bound = BoundClip::bind(&clip(), &skeleton).unwrap();
    let mut library = AnimLibrary::new();
    library.insert_clip(clip_ref.clone(), skin.clone(), bound);
    library.insert_skeleton(skin.clone(), skeleton);
    let library = Arc::new(library);
    let profile = LodProfile::new([20.0, 60.0, 120.0], [2, 4, 8], 3.0).unwrap();
    let place = |world: &mut World, id: EntityId, x: f32, z: f32| {
        let t = Transform {
            translation: Vec3::new(x, 0.0, z),
            ..Transform::default()
        };
        world.insert(id, t).unwrap();
    };
    for n in [1_000usize, 100_000] {
        for lod in [false, true] {
            let mut world = World::new();
            world.register_shared::<LodProfile>().unwrap();
            let mut ids = DeterministicIdGen::new(3);
            let side = (n as f32).sqrt().ceil() as usize;
            let center = side as f32;
            let viewer = world.spawn(&mut ids).unwrap();
            place(&mut world, viewer, center, center);
            world.insert(viewer, LodViewer).unwrap();
            for i in 0..n {
                let id = world.spawn(&mut ids).unwrap();
                place(
                    &mut world,
                    id,
                    (i % side) as f32 * 2.0,
                    (i / side) as f32 * 2.0,
                );
                world.insert(id, Skinned { skin: skin.clone() }).unwrap();
                world.insert(id, AnimPlayer::new(clip_ref.clone())).unwrap();
                if lod {
                    world.insert(id, profile).unwrap();
                }
            }
            concordia_anim::insert_rest_poses(&library, &mut world);
            let mut schedule = Schedule::new();
            schedule.add_in(Phase::PrePhysics, lod_system(lod_position));
            add_processors(&mut schedule, library.clone());
            let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
            let kind = if lod { "lod" } else { "full" };
            let count = if n >= 1000 {
                format!("{}k", n / 1000)
            } else {
                n.to_string()
            };
            for threads in [1, 8] {
                let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
                sim.step(&mut world, &jobs, 8);
                let name = format!("{kind}_tick_{count}_characters_{threads}_threads");
                c.bench_function(&name, |b| b.iter(|| sim.step(&mut world, &jobs, 1)));
            }
        }
    }
}

criterion_group!(
    benches,
    sample,
    tick,
    graph,
    events_and_attachments,
    lod_ticks
);
criterion_main!(benches);
