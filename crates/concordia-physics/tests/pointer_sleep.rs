//! Cursor-over, sleep and overlap-shape signals (M21 21.91, ADR-0526; 21.92, ADR-0527), measured
//! against Godot's documented behaviour at 60 Hz.
//!
//! Cursor: a camera at z = 10 looks at a 1 m half-extent box at the origin through a 200×200
//! viewport. Godot raises `mouse_entered` on the object under the pointer during the frame that
//! picks it, and `mouse_exited` once the pointer leaves all its shapes. Since 21.92 (the author's
//! decision of 2026-12-20: input is processed at the start of the frame, before gameplay, as in
//! Unreal) the engine raises `CursorOver`/`CursorOut` in `PrePhysics` from the pointer known at
//! the tick's start, and handlers run on that tick: the same frame as Godot.
//!
//! Sleep: a ball dropped onto the ground comes to rest and, after the 0.5 s rest time Godot and
//! Jolt share by default, sleeps once (`sleeping_state_changed`, `sleeping` true); an impulse
//! wakes it once (`sleeping` false). Fixed bodies never raise it.
//!
//! Step signals (the 21.92 rule for `sleeping_state_changed`, `body_entered` and kin): Godot
//! emits them while flushing the physics frame's results, and their handlers run before the next
//! physics frame's `_physics_process`. The engine raises them in step N and its handlers run on
//! tick N + 1 in `PrePhysics`, before that tick's step: the same place in the frame.
//!
//! Shapes: `body_shape_entered` carries the body's and the area's shape indices; `OverlapBegan`
//! carries the touching compound part of each (0 for a single shape).

mod common;

use std::sync::{Arc, Mutex};

use common::Sim;
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
use concordia_core::math::{Vec2, Vec3};
use concordia_core::time::TickRate;
use concordia_physics::{
    Collider, ColliderShape, CursorOut, CursorOver, CursorOverEvents, Impulse, NotPickable,
    OverlapBegan, OverlapEvents, RigidBody, SleepChanged, cursor_over,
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

/// One traced event: (tick, what).
type Step = (u64, &'static str);

/// What happened when, in order.
type Trace = Arc<Mutex<Vec<Step>>>;

/// Runs `sim` for `ticks` with `pre` in `PrePhysics`, then the cursor as an input system (as
/// `physics.cursor_over` runs), the step in `Physics` and a logging processor in `PrePhysics`.
fn run(
    sim: Sim,
    ticks: u32,
    pre: impl FnMut(&mut World, &SystemCtx<'_>) + Send + 'static,
) -> (Vec<Hover>, Vec<Slept>, World) {
    let (hovers, sleeps, world, _) = run_traced(sim, ticks, pre);
    (hovers, sleeps, world)
}

/// [`run`], also tracing when the step raises a sleep change and when the handler sees it.
fn run_traced(
    sim: Sim,
    ticks: u32,
    pre: impl FnMut(&mut World, &SystemCtx<'_>) + Send + 'static,
) -> (Vec<Hover>, Vec<Slept>, World, Vec<Step>) {
    let trace = Trace::default();
    let hovers = Arc::new(Mutex::new(Vec::<Hover>::new()));
    let sleeps = Arc::new(Mutex::new(Vec::<Slept>::new()));
    let Sim {
        mut world, physics, ..
    } = sim;
    let physics = Arc::new(Mutex::new(physics));
    let mut schedule = Schedule::new();
    // The logger is registered first: being an input system is what puts the cursor before it.
    let (h, s, t) = (Arc::clone(&hovers), Arc::clone(&sleeps), Arc::clone(&trace));
    schedule.add_processor(
        processor("test.log", Phase::PrePhysics)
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
                    t.lock().unwrap().push((ctx.tick.0, "handler"));
                }
            }),
    );
    schedule.add_in(Phase::PrePhysics, system("test.pre", pre));
    let cursor = Arc::clone(&physics);
    schedule.add_in(
        Phase::PrePhysics,
        system(
            "test.cursor",
            move |world: &mut World, _: &SystemCtx<'_>| {
                let physics = cursor.lock().unwrap();
                cursor_over(world, |t| physics.trace(t).ok());
            },
        )
        .after_if_present("test.pre")
        .input(),
    );
    let t = Arc::clone(&trace);
    schedule.add_in(
        Phase::Physics,
        system(
            "physics.step",
            move |world: &mut World, ctx: &SystemCtx<'_>| {
                physics.lock().unwrap().tick(world, ctx.dt).unwrap();
                if !world.pending_signals::<SleepChanged>().is_empty() {
                    t.lock().unwrap().push((ctx.tick.0, "step raises"));
                }
            },
        ),
    );
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(std::num::NonZeroUsize::MIN).unwrap();
    sim.step(&mut world, &jobs, ticks);
    let hovers = hovers.lock().unwrap().clone();
    let sleeps = sleeps.lock().unwrap().clone();
    let trace = trace.lock().unwrap().clone();
    (hovers, sleeps, world, trace)
}

#[test]
fn the_cursor_enters_and_leaves_the_object_under_it_on_the_input_tick() {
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
    // The pointer starts in the corner (the box enters the physics world with the first step);
    // tick 10: onto the box; tick 30: back to the corner; tick 60: onto the box again.
    let (hovers, _, world) = run(sim, 70, move |world: &mut World, ctx: &SystemCtx<'_>| {
        let corner = match ctx.tick.0 {
            0..10 | 30..60 => Vec2::ZERO,
            _ => Vec2::new(100.0, 100.0),
        };
        world.get_mut::<ScreenView>(watcher).unwrap().pointer = corner;
    });
    // Godot: entered on frame 10, exited on 30, entered on 60. The engine since 21.92: the same
    // ticks (21.91 measured 1, 31 and 61; changed deliberately by the author's decision).
    assert_eq!(
        hovers,
        vec![
            (10, target, true, watcher),
            (30, target, false, watcher),
            (60, target, true, watcher)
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

#[test]
fn a_step_signal_is_handled_on_the_next_tick_before_its_step() {
    let mut sim = Sim::new();
    sim.ground();
    let ball = sim.ball(Vec3::new(0.0, 0.5, 0.0), 0.5);
    let (_, _, _, trace) = run_traced(sim, 160, move |world: &mut World, ctx: &SystemCtx<'_>| {
        if ctx.tick.0 == 150 {
            let kick = Impulse {
                linear: Vec3::new(0.0, 3.0, 0.0),
                angular: Vec3::ZERO,
            };
            world.insert(ball, kick).unwrap();
        }
    });
    // Godot: the wake is emitted while flushing frame 150's step and handled before frame 151's
    // `_physics_process`. The engine: raised by step 150, handled on 151 before its step.
    let wake: Vec<_> = trace.iter().filter(|(t, _)| *t >= 150).collect();
    assert_eq!(
        wake,
        [&(150, "step raises"), &(151, "handler")],
        "{trace:?}"
    );
}

#[test]
fn an_overlap_names_the_touching_shape_part_of_each() {
    let mut sim = Sim::new();
    let mut zone = Collider::new(ColliderShape::Box {
        half_extents: Vec3::splat(1.0),
    });
    zone.is_sensor = true;
    let area = sim.spawn(Vec3::ZERO, RigidBody::fixed(), zone);
    sim.world.insert(area, OverlapEvents::default()).unwrap();
    // Part 0 lies 5 m away; part 1 sits inside the area.
    let cube = |c: Vec3| -> Vec<Vec3> {
        (0..8)
            .map(|i| {
                let s = |b: u32| if i & b == 0 { -0.25 } else { 0.25 };
                c + Vec3::new(s(1), s(2), s(4))
            })
            .collect()
    };
    let parts = vec![cube(Vec3::new(5.0, 0.0, 0.0)), cube(Vec3::ZERO)];
    let compound = sim.spawn(
        Vec3::ZERO,
        RigidBody::fixed(),
        Collider::new(ColliderShape::Compound { parts }),
    );
    let plain = sim.spawn(
        Vec3::new(0.0, 0.5, 0.0),
        RigidBody::fixed(),
        Collider::new(ColliderShape::Sphere { radius: 0.2 }),
    );
    sim.step(1);
    let mut got: Vec<(EntityId, u32, u32)> = sim
        .world
        .pending_signals::<OverlapBegan>()
        .into_iter()
        .map(|(_, o)| (o.other, o.other_shape, o.shape))
        .collect();
    got.sort();
    let mut want = vec![(compound, 1, 0), (plain, 0, 0)];
    want.sort();
    assert_eq!(got, want);
}

fn ids() -> concordia_core::id::DeterministicIdGen {
    ids_from(3)
}

fn ids_from(seed: u64) -> concordia_core::id::DeterministicIdGen {
    concordia_core::id::DeterministicIdGen::new(seed)
}

/// M21 21.95. Godot: an object with `input_ray_pickable = false` is skipped and the pick goes to
/// the object behind it; a control with `MOUSE_FILTER_STOP` under the pointer takes the event, so
/// nothing is picked (the object under the cursor gets `mouse_exited`). Before 21.95 the engine
/// picked the front box (the flag was dropped on import) and picked through the UI.
#[test]
fn the_cursor_skips_unpickable_objects_and_sees_nothing_while_the_ui_has_the_pointer() {
    let mut sim = Sim::new();
    let front = sim.cube(Vec3::new(0.0, 0.0, 3.0));
    let back = sim.cube(Vec3::ZERO);
    for id in [front, back] {
        sim.world.insert(id, RigidBody::fixed()).unwrap();
    }
    sim.world.insert(front, NotPickable {}).unwrap();
    let watcher = sim.world.spawn(&mut ids()).unwrap();
    sim.world
        .insert(watcher, view(Vec2::new(100.0, 100.0)))
        .unwrap();
    sim.world
        .insert(watcher, CursorOverEvents::default())
        .unwrap();
    sim.step(1);
    let Sim { world, physics, .. } = &mut sim;
    cursor_over(world, |t| physics.trace(t).ok());
    assert_eq!(
        world.get::<CursorOverEvents>(watcher).unwrap().over,
        Some(back)
    );
    let mut consumed = concordia_input::ConsumedActions::default();
    consumed.consume_pointer();
    world.insert_resource(consumed);
    cursor_over(world, |t| physics.trace(t).ok());
    assert_eq!(world.get::<CursorOverEvents>(watcher).unwrap().over, None);
}

/// M21 21.97: Godot's physics picking needs an object with a collision layer
/// (`CollisionObject3D.input_ray_pickable` "requires at least one `collision_layer` bit"). The
/// reference port's pickup (layer 0, mask 0b1) in front of its enemy (layer 0b1): the cursor is
/// over the enemy. Before 21.97 the trace checked only engine layers, and the pickup sat on engine
/// layer 0 like everything else, so the cursor was over the pickup.
#[test]
fn the_cursor_picks_only_objects_with_a_collision_layer() {
    let mut sim = Sim::new();
    let pickup = sim.cube(Vec3::new(0.0, 0.0, 3.0));
    let enemy = sim.cube(Vec3::ZERO);
    for (id, member, mask) in [(pickup, 0, 0b1), (enemy, 0b1, 0b1)] {
        sim.world.insert(id, RigidBody::fixed()).unwrap();
        let groups = Some(concordia_physics::CollisionGroups { member, mask });
        sim.world.get_mut::<Collider>(id).unwrap().groups = groups;
    }
    let watcher = sim.world.spawn(&mut ids()).unwrap();
    sim.world
        .insert(watcher, view(Vec2::new(100.0, 100.0)))
        .unwrap();
    sim.world
        .insert(watcher, CursorOverEvents::default())
        .unwrap();
    sim.step(1);
    let Sim { world, physics, .. } = &mut sim;
    cursor_over(world, |t| physics.trace(t).ok());
    assert_eq!(
        world.get::<CursorOverEvents>(watcher).unwrap().over,
        Some(enemy)
    );
}
