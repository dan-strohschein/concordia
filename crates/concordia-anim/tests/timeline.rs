//! Timelines (M21 21.30; Unreal's `UTimelineComponent`, Godot's `Tween`): the builder lays out
//! Godot's steps (`chain`, `parallel`, `set_parallel`, `set_delay`, `tween_interval`); `anim.tween`
//! plays them at the fixed step with property, value and event tracks, loops, reverse, seek,
//! pause, stop, kill, play rate, unscaled time and pause modes; timelines die with their entity,
//! hash the same at any thread count and stay cheap at scale.

use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use concordia_anim::{
    Ease, Timeline, TimelinePause, TimelineTrack, Timelines, Transition, TweenBuilder,
    TweenCallback, TweenControl, TweenFinished, TweenOp, TweenStep, add_tweens,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_reflect::TypeRegistry;
use concordia_scene::builtin::Transform;
use concordia_terra::{
    GamePause, Schedule, SimClock, SimLoop, TicksWhenPaused, TimeScale, World, WorldHash,
};

const EPS: f32 = 1e-4;

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_assets::register_types(&mut registry).unwrap();
    concordia_anim::register_types(&mut registry).unwrap();
    registry
}

struct Stage {
    world: World,
    sim: SimLoop,
    jobs: JobSystem,
    ids: DeterministicIdGen,
}

impl Stage {
    /// Ticks of 1/4 s.
    fn new() -> Self {
        Self::with(4, 2)
    }

    fn with(hz: u32, threads: usize) -> Self {
        let mut world = World::new();
        let mut schedule = Schedule::new();
        add_tweens(&mut schedule, &registry());
        let sim = SimLoop::new(TickRate::from_hz(hz).unwrap(), schedule, &mut world).unwrap();
        Self {
            world,
            sim,
            jobs: JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap(),
            ids: DeterministicIdGen::new(4),
        }
    }

    fn spawn(&mut self) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        self.world.insert(id, Transform::default()).unwrap();
        id
    }

    /// Raises a start for `tween` on `owner` (it plays from the next tick).
    fn play(&mut self, owner: EntityId, tween: &TweenBuilder) -> u64 {
        let timeline = tween.build().unwrap();
        let id = timeline.id;
        self.control(owner, id, TweenOp::Start(timeline));
        id
    }

    fn control(&mut self, owner: EntityId, timeline: u64, op: TweenOp) {
        self.world.signal(owner, TweenControl { timeline, op });
    }

    fn step(&mut self, ticks: u32) {
        self.sim.step(&mut self.world, &self.jobs, ticks);
    }

    fn x(&self, id: EntityId) -> f32 {
        self.world.get::<Transform>(id).unwrap().translation.x
    }

    fn timeline(&self, owner: EntityId, id: u64) -> Option<Timeline> {
        self.world.get::<Timelines>(owner)?.get(id).cloned()
    }

    /// Callbacks raised on the tick just run, as (method, args).
    fn callbacks(&self) -> Vec<(String, String)> {
        self.world
            .pending_signals::<TweenCallback>()
            .into_iter()
            .map(|(_, c)| (c.method.clone(), c.args.clone()))
            .collect()
    }

    fn steps(&self) -> Vec<Vec<f32>> {
        self.world
            .pending_signals::<TweenStep>()
            .into_iter()
            .map(|(_, s)| s.value.clone())
            .collect()
    }

    fn finished(&self) -> usize {
        self.world.pending_signals::<TweenFinished>().len()
    }
}

fn move_x(tween: &mut TweenBuilder, to: f32, seconds: f32) -> &mut TweenBuilder {
    tween.tween_property(None, "Transform", "/translation", &[to, 0.0, 0.0], seconds)
}

fn same_spans(timeline: &Timeline, want: &[(f32, f32)]) {
    let got: Vec<(f32, f32)> = timeline.tracks.iter().map(TimelineTrack::span).collect();
    let close = |a: &(f32, f32), b: &(f32, f32)| (a.0 - b.0).abs() < EPS && (a.1 - b.1).abs() < EPS;
    assert!(
        got.len() == want.len() && got.iter().zip(want).all(|(a, b)| close(a, b)),
        "{got:?} vs {want:?}"
    );
}

#[test]
fn builder_lays_out_godot_steps_in_sequence_and_in_parallel() {
    let mut tween = TweenBuilder::new(1);
    move_x(&mut tween, 1.0, 1.0);
    tween
        .parallel()
        .tween_method(None, "fade", &[1.0], &[0.0], 0.5)
        .delay(0.2);
    tween.tween_interval(0.5);
    tween.tween_callback(None, "done", "[3]");
    tween
        .chain()
        .tween_method(None, "glow", &[0.0], &[1.0], 0.25);
    let t = tween.build().unwrap();
    same_spans(&t, &[(0.0, 1.0), (0.2, 0.5), (1.5, 0.0), (1.5, 0.25)]);
    assert!((t.length - 1.75).abs() < EPS, "{}", t.length);

    // set_parallel: everything starts together until chain() opens a step after the longest.
    let mut tween = TweenBuilder::new(2);
    tween
        .set_parallel(true)
        .set_trans(Transition::Sine)
        .set_ease(Ease::Out);
    move_x(&mut tween, 1.0, 0.4);
    move_x(&mut tween, 2.0, 0.8).trans(Transition::Back);
    tween.chain().tween_callback(None, "a", "");
    tween.tween_callback(None, "b", "").delay(0.1);
    let t = tween.build().unwrap();
    same_spans(&t, &[(0.0, 0.4), (0.0, 0.8), (0.8, 0.0), (0.9, 0.0)]);
    let TimelineTrack::Property(first) = &t.tracks[0] else {
        panic!("a property track")
    };
    let TimelineTrack::Property(second) = &t.tracks[1] else {
        panic!("a property track")
    };
    assert_eq!(
        (first.tween.transition, first.tween.ease),
        (Transition::Sine, Ease::Out)
    );
    assert_eq!(second.tween.transition, Transition::Back);
}

#[test]
fn builder_refuses_bad_arguments_with_the_first_error() {
    assert!(
        TweenBuilder::new(1)
            .build()
            .unwrap_err()
            .contains("at least one")
    );
    let mut t = TweenBuilder::new(1);
    move_x(&mut t, 1.0, -1.0);
    assert!(t.build().unwrap_err().contains("duration"));
    let mut t = TweenBuilder::new(1);
    t.tween_method(None, "m", &[0.0, 1.0], &[1.0], 1.0);
    assert!(t.build().unwrap_err().contains("numbers"));
    let mut t = TweenBuilder::new(1);
    t.tween_callback(None, "m", "").relative();
    assert!(t.build().unwrap_err().contains("property"));
    let mut t = TweenBuilder::new(1);
    t.tween_interval(f32::NAN);
    assert!(t.build().unwrap_err().contains("interval"));
    let mut t = TweenBuilder::new(0);
    t.tween_interval(1.0);
    assert!(t.build().unwrap_err().contains("id"));
    let mut t = TweenBuilder::new(1);
    t.set_speed_scale(0.0).tween_interval(1.0);
    assert!(t.build().unwrap_err().contains("speed"));
}

#[test]
fn a_sequence_writes_properties_sends_values_and_calls_back_then_finishes() {
    let mut stage = Stage::new();
    let owner = stage.spawn();
    let mut tween = TweenBuilder::new(9);
    move_x(&mut tween, 4.0, 1.0);
    tween.tween_callback(None, "half", "[1]");
    tween.tween_method(None, "fade", &[0.0], &[1.0], 0.5);
    let id = stage.play(owner, &tween);

    let mut xs = Vec::new();
    let mut calls = Vec::new();
    let mut values = Vec::new();
    for _ in 0..6 {
        stage.step(1);
        xs.push(stage.x(owner));
        calls.extend(stage.callbacks());
        values.extend(stage.steps().into_iter().map(|v| v[0]));
        if stage.finished() > 0 {
            break;
        }
    }
    assert_eq!(xs, vec![1.0, 2.0, 3.0, 4.0, 4.0, 4.0], "linear, then held");
    assert_eq!(calls, vec![("half".to_owned(), "[1]".to_owned())], "once");
    assert_eq!(
        values,
        vec![0.5, 1.0],
        "on from where its step began, to its exact end"
    );
    assert!(stage.timeline(owner, id).is_none(), "removed when finished");
    assert!(
        stage.world.get::<Timelines>(owner).is_some(),
        "the component stays for scripts to read"
    );
}

#[test]
fn loops_replay_with_relative_targets_and_fire_every_lap() {
    let mut stage = Stage::new();
    let owner = stage.spawn();
    let mut tween = TweenBuilder::new(3);
    move_x(&mut tween, 1.0, 0.5).relative();
    tween.tween_callback(None, "lap", "");
    tween.set_loops(3);
    stage.play(owner, &tween);
    let mut laps = 0;
    let mut finished = 0;
    for _ in 0..8 {
        stage.step(1);
        laps += stage.callbacks().len();
        finished += stage.finished();
    }
    assert!((stage.x(owner) - 3.0).abs() < EPS, "{}", stage.x(owner));
    assert_eq!((laps, finished), (3, 1));

    // Forever, with an absolute target and a pinned start: back to 0 every lap.
    let other = stage.spawn();
    let mut tween = TweenBuilder::new(4);
    move_x(&mut tween, 2.0, 1.0).from(&[0.0, 0.0, 0.0]);
    tween.set_loops(0);
    let id = stage.play(other, &tween);
    stage.step(6);
    assert!((stage.x(other) - 1.0).abs() < EPS, "{}", stage.x(other));
    let t = stage.timeline(other, id).unwrap();
    assert_eq!((t.laps, t.playing), (1, true));
}

#[test]
fn reverse_seek_pause_stop_rate_and_kill_drive_a_running_timeline() {
    let mut stage = Stage::new();
    let owner = stage.spawn();
    let mut tween = TweenBuilder::new(5);
    move_x(&mut tween, 4.0, 2.0);
    tween.keep_when_finished();
    let id = stage.play(owner, &tween);
    stage.step(4);
    assert!((stage.x(owner) - 2.0).abs() < EPS);

    stage.control(owner, id, TweenOp::Reverse);
    stage.step(2);
    assert!((stage.x(owner) - 1.0).abs() < EPS, "{}", stage.x(owner));

    stage.control(owner, id, TweenOp::Pause);
    stage.step(2);
    assert!((stage.x(owner) - 1.0).abs() < EPS, "paused holds");
    assert!(!stage.world.get::<Timelines>(owner).unwrap().is_running(id));

    stage.control(owner, id, TweenOp::Seek(1.5));
    stage.step(1);
    assert!((stage.x(owner) - 3.0).abs() < EPS, "a seek writes there");

    stage.control(owner, id, TweenOp::SetPlayRate(2.0));
    stage.control(owner, id, TweenOp::Play);
    stage.step(1);
    assert!(
        (stage.x(owner) - 4.0).abs() < EPS,
        "twice as fast to the end"
    );
    assert_eq!(stage.finished(), 1);
    let kept = stage.timeline(owner, id).expect("kept when finished");
    assert!(!kept.playing);

    stage.control(owner, id, TweenOp::Reverse);
    stage.step(4);
    assert!(stage.x(owner).abs() < EPS, "reversed back to its start");

    stage.control(owner, id, TweenOp::Stop);
    stage.step(1);
    let stopped = stage.timeline(owner, id).unwrap();
    assert_eq!((stopped.position, stopped.playing), (0.0, false));

    stage.control(owner, id, TweenOp::Kill);
    stage.control(owner, 777, TweenOp::Kill);
    stage.step(1);
    assert!(!stage.world.get::<Timelines>(owner).unwrap().is_valid(id));
    assert_eq!(stage.finished(), 0, "a kill sends no finished");
}

#[test]
fn ignoring_time_dilation_advances_at_the_unscaled_step() {
    let mut stage = Stage::new();
    let (scaled, unscaled) = (stage.spawn(), stage.spawn());
    let mut tween = TweenBuilder::new(1);
    move_x(&mut tween, 4.0, 1.0);
    stage.play(scaled, &tween);
    tween.set_ignore_time_scale(true);
    stage.play(unscaled, &tween);
    stage.world.resource_mut::<SimClock>().unwrap().time_scale = TimeScale::new(0.5).unwrap();
    stage.step(2);
    assert!((stage.x(scaled) - 1.0).abs() < EPS, "{}", stage.x(scaled));
    assert!(
        (stage.x(unscaled) - 2.0).abs() < EPS,
        "{}",
        stage.x(unscaled)
    );
}

#[test]
fn pause_modes_follow_the_game_pause() {
    let mut stage = Stage::new();
    let [bound, awake, stop, process] = [(); 4].map(|_| stage.spawn());
    stage.world.insert(awake, TicksWhenPaused {}).unwrap();
    let modes = [
        (bound, TimelinePause::Bound),
        (awake, TimelinePause::Bound),
        (stop, TimelinePause::Stop),
        (process, TimelinePause::Process),
    ];
    for (owner, mode) in modes {
        let mut tween = TweenBuilder::new(1);
        move_x(&mut tween, 4.0, 1.0).set_pause_mode(mode);
        stage.play(owner, &tween);
    }
    stage.world.insert_resource(GamePause { paused: true });
    stage.step(2);
    let moved: Vec<bool> = [bound, awake, stop, process]
        .iter()
        .map(|id| stage.x(*id) > 0.0)
        .collect();
    assert_eq!(moved, vec![false, true, false, true]);
}

#[test]
fn timelines_die_with_their_entity_and_drop_tracks_whose_target_is_gone() {
    let mut stage = Stage::new();
    let (owner, target, doomed) = (stage.spawn(), stage.spawn(), stage.spawn());
    let mut tween = TweenBuilder::new(1);
    tween
        .tween_property(
            Some(target),
            "Transform",
            "/translation",
            &[4.0, 0.0, 0.0],
            1.0,
        )
        .parallel()
        .tween_property(
            Some(doomed),
            "Transform",
            "/translation",
            &[4.0, 0.0, 0.0],
            1.0,
        );
    let id = stage.play(owner, &tween);
    stage.step(1);
    stage.world.despawn(doomed).unwrap();
    stage.step(1);
    assert!(
        (stage.x(target) - 2.0).abs() < EPS,
        "the live track plays on"
    );
    assert_eq!(stage.timeline(owner, id).unwrap().tracks.len(), 1);

    stage.world.despawn(owner).unwrap();
    stage.step(4);
    assert!(
        (stage.x(target) - 2.0).abs() < EPS,
        "bound: gone with its owner"
    );
}

#[test]
fn a_start_with_a_bad_timeline_or_a_control_without_one_changes_nothing() {
    let mut stage = Stage::new();
    let owner = stage.spawn();
    let bad = Timeline {
        id: 3,
        play_rate: -1.0,
        ..Timeline::default()
    };
    stage.control(owner, 3, TweenOp::Start(bad));
    stage.control(owner, 4, TweenOp::Pause);
    stage.step(1);
    assert!(stage.world.get::<Timelines>(owner).is_none());
}

fn run(threads: usize) -> Vec<WorldHash> {
    let mut stage = Stage::with(30, threads);
    let owners: Vec<EntityId> = (0..64).map(|_| stage.spawn()).collect();
    for (i, owner) in owners.iter().enumerate() {
        let mut tween = TweenBuilder::new(i as u64 + 1);
        move_x(&mut tween, i as f32, 0.3 + i as f32 * 0.01).trans(Transition::Elastic);
        tween
            .tween_callback(None, "hit", "")
            .tween_method(None, "m", &[0.0], &[1.0], 0.2);
        tween.set_loops(2);
        stage.play(*owner, &tween);
    }
    (0..40)
        .map(|_| {
            stage.step(1);
            stage.world.state_hash().unwrap()
        })
        .collect()
}

#[test]
fn timelines_hash_the_same_at_any_thread_count() {
    let one = run(1);
    assert_eq!(one, run(3));
    assert_eq!(one, run(8));
}

#[test]
fn two_thousand_timelines_tick_within_budget() {
    let mut stage = Stage::with(60, 4);
    let owners: Vec<EntityId> = (0..2_000).map(|_| stage.spawn()).collect();
    for (i, owner) in owners.iter().enumerate() {
        let mut tween = TweenBuilder::new(i as u64 + 1);
        move_x(&mut tween, 1.0, 0.5);
        tween
            .tween_method(None, "m", &[0.0], &[1.0], 0.5)
            .tween_callback(None, "c", "");
        tween.set_loops(0);
        stage.play(*owner, &tween);
    }
    stage.step(1);
    let start = Instant::now();
    stage.step(30);
    let per_tick = start.elapsed() / 30;
    // Debug builds; release is several times faster. A regression guard, not a target.
    assert!(
        per_tick < Duration::from_millis(250),
        "{per_tick:?} per tick"
    );
}
