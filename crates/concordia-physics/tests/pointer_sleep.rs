//! Cursor-over and sleep signals (M21 21.91, ADR-0526), measured against Godot's documented
//! behaviour at 60 Hz.
//!
//! Cursor: a camera at z = 10 looks at a 1 m half-extent box at the origin through a 200×200
//! viewport. Godot raises `mouse_entered` on the object under the pointer during the frame that
//! picks it, and `mouse_exited` once the pointer leaves all its shapes. The engine raises
//! `CursorOver`/`CursorOut` at the step that sees the change and delivers them the next tick: one
//! tick (16.7 ms) after Godot, never more.
//!
//! Sleep: a ball dropped onto the ground comes to rest and, after the 0.5 s rest time Godot and
//! Jolt share by default, sleeps once (`sleeping_state_changed`, `sleeping` true); an impulse
//! wakes it once (`sleeping` false). Fixed bodies never raise it.

mod common;

use std::sync::{Arc, Mutex};

use common::Sim;
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
use concordia_core::math::{Vec2, Vec3};
use concordia_core::time::TickRate;
use concordia_physics::{
    CursorOut, CursorOver, CursorOverEvents, Impulse, RigidBody, SleepChanged, cursor_over,
};
use concordia_script_protocol::input::ScreenView;
use concordia_terra::{Phase, Schedule, SimLoop, SystemCtx, View, World, processor, system};

/// (tick delivered, receiver, entered?, view).
type Hover = (u64, EntityId, bool, EntityId);
/// (tick delivered, receiver, sleeping).
type Slept = (u64, EntityId, bool);

/// The 200×200 view from z = 10 toward the origin, the pointer at `pointer`.
fn view(pointer: Vec2) -> ScreenView {
    let proj = directx::perspective(1.0, 1.0, 200.0, 0.1);
    let look = look_at_mat4(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, Vec3::Y);
    ScreenView {
        viewport: Vec2::new(200.0, 200.0),
        pointer,
        clip_from_world: Some(proj * look),
    }
}

/// Runs `sim` for `ticks` with `pre` in `PrePhysics`; logs hover and sleep signals.
fn run(
    sim: Sim,
    ticks: u32,
    pre: impl FnMut(&mut World, &SystemCtx<'_>) + Send + 'static,
) -> (Vec<Hover>, Vec<Slept>, World) {
    let hovers = Arc::new(Mutex::new(Vec::<Hover>::new()));
    let sleeps = Arc::new(Mutex::new(Vec::<Slept>::new()));
    let Sim {
        mut world,
        mut physics,
        ..
    } = sim;
    let mut schedule = Schedule::new();
    schedule.add_in(Phase::PrePhysics, system("test.pre", pre));
    schedule.add_in(
        Phase::Physics,
        system(
            "physics.step",
            move |world: &mut World, ctx: &SystemCtx<'_>| {
                physics.tick(world, ctx.dt).unwrap();
                cursor_over(world, |t| physics.trace(t).ok());
            },
        ),
    );
    let (h, s) = (Arc::clone(&hovers), Arc::clone(&sleeps));
    schedule.add_processor(
        processor("test.log", Phase::PostPhysics)
            .receives::<CursorOver>()
            .receives::<CursorOut>()
            .receives::<SleepChanged>()
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                let mut h = h.lock().unwrap();
                for (id, c) in view.signals::<CursorOver>().unwrap() {
                    h.push((ctx.tick.0, *id, true, c.view));
                }
                for (id, c) in view.signals::<CursorOut>().unwrap() {
                    h.push((ctx.tick.0, *id, false, c.view));
                }
                for (id, c) in view.signals::<SleepChanged>().unwrap() {
                    s.lock().unwrap().push((ctx.tick.0, *id, c.sleeping));
                }
            }),
    );
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(std::num::NonZeroUsize::MIN).unwrap();
    sim.step(&mut world, &jobs, ticks);
    let hovers = hovers.lock().unwrap().clone();
    let sleeps = sleeps.lock().unwrap().clone();
    (hovers, sleeps, world)
}

#[test]
fn the_cursor_enters_and_leaves_the_object_under_it_one_tick_after_godot() {
    let mut sim = Sim::new();
    let target = sim.cube(Vec3::ZERO);
    sim.world.insert(target, RigidBody::fixed()).unwrap();
    let watcher = sim.world.spawn(&mut ids()).unwrap();
    sim.world
        .insert(watcher, view(Vec2::new(100.0, 100.0)))
        .unwrap();
    sim.world
        .insert(watcher, CursorOverEvents::default())
        .unwrap();
    // A view on no layer sees nothing.
    let blind = sim.world.spawn(&mut ids_from(5)).unwrap();
    sim.world
        .insert(blind, view(Vec2::new(100.0, 100.0)))
        .unwrap();
    let none = CursorOverEvents {
        layers: 0,
        ..CursorOverEvents::default()
    };
    sim.world.insert(blind, none).unwrap();
    // Tick 30: the pointer moves to the corner, off the box; tick 60: back on it.
    let (hovers, _, world) = run(sim, 70, move |world: &mut World, ctx: &SystemCtx<'_>| {
        let corner = match ctx.tick.0 {
            30..60 => Vec2::ZERO,
            _ => Vec2::new(100.0, 100.0),
        };
        world.get_mut::<ScreenView>(watcher).unwrap().pointer = corner;
    });
    // Godot: entered on frame 0, exited on 30, entered on 60. The engine: each one tick later.
    assert_eq!(
        hovers,
        vec![
            (1, target, true, watcher),
            (31, target, false, watcher),
            (61, target, true, watcher)
        ]
    );
    let over = world.get::<CursorOverEvents>(watcher).unwrap().over;
    assert_eq!(over, Some(target));
    assert_eq!(world.get::<CursorOverEvents>(blind).unwrap().over, None);
}

#[test]
fn a_resting_body_sleeps_once_after_half_a_second_and_an_impulse_wakes_it_once() {
    let mut sim = Sim::new();
    let ground = sim.ground();
    let ball = sim.ball(Vec3::new(0.0, 0.5, 0.0), 0.5);
    let (_, sleeps, _) = run(sim, 240, move |world: &mut World, ctx: &SystemCtx<'_>| {
        if ctx.tick.0 == 150 {
            let kick = Impulse {
                linear: Vec3::new(0.0, 3.0, 0.0),
                angular: Vec3::ZERO,
            };
            world.insert(ball, kick).unwrap();
        }
    });
    assert!(
        sleeps.iter().all(|s| s.1 == ball && s.1 != ground),
        "{sleeps:?}"
    );
    let asleep: Vec<u64> = sleeps.iter().filter(|s| s.2).map(|s| s.0).collect();
    let woke: Vec<u64> = sleeps.iter().filter(|s| !s.2).map(|s| s.0).collect();
    // At rest from the start: asleep after 0.5 s (30 ticks) of rest, delivered the tick after.
    assert!(
        asleep.first().is_some_and(|t| (30..=40).contains(t)),
        "slept at {asleep:?}"
    );
    // The kick at tick 150 wakes it on that step; delivered on 151.
    assert_eq!(woke.first(), Some(&151), "{sleeps:?}");
    assert_eq!(asleep.iter().filter(|t| **t < 150).count(), 1);
}

fn ids() -> concordia_core::id::DeterministicIdGen {
    ids_from(3)
}

fn ids_from(seed: u64) -> concordia_core::id::DeterministicIdGen {
    concordia_core::id::DeterministicIdGen::new(seed)
}
