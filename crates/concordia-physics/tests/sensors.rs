//! Sensors see moving kinematic bodies and characters (M2 phase 2.10a, gap S2), and overlap
//! events (M21 21.38): a sensor with `OverlapEvents` hears what enters and leaves it, other
//! areas included.
//!
//! Every mover starts at x = −5 and moves +3 m/s along x (0.05 m per tick, applied in
//! `PrePhysics` before the tick's step, so after tick t it is at −5 + 0.05 (t + 1)). The sensor
//! is a 1 m half-extent box at the origin. A sphere of radius 0.25 first overlaps it once
//! x > −1.25 (tick 75) and leaves once x > 1.25 (tick 125); a character's capsule (radius 0.3)
//! once x > −1.3 (tick 74) and x > 1.3 (tick 126). Signals arrive on the next tick, and the
//! broad phase may pad by a few centimetres, so each window allows ±3 ticks. Sensors float
//! 0.1 m above the floor so a kinematic one never touches it.

mod common;

use std::sync::{Arc, Mutex};

use common::{Sim, body};
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::time::TickRate;
use concordia_physics::{
    BodyKind, CharacterController, CharacterMotion, Collider, ColliderShape, ContactBegan,
    ContactEnded, OverlapBegan, OverlapEnded, OverlapEvents, PhysicsSettings,
};
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, SimLoop, SystemCtx, View, World, processor, system};

/// One delivered overlap signal: (tick, receiver, began?, other, other is a sensor).
type Overlap = (u64, EntityId, bool, EntityId, bool);
/// One delivered contact signal: (tick, receiver, began?, other).
type Contact = (u64, EntityId, bool, EntityId);

/// The signals logged so far.
type Log = Arc<Mutex<Vec<Contact>>>;

const SPEED: f32 = 3.0;

/// Moves `movers` +x at 3 m/s in `PrePhysics`, steps physics, and logs contact signals.
fn run(sim: Sim, movers: Vec<EntityId>, ticks: u32) -> Vec<Contact> {
    run_logs(sim, movers, ticks, 1).0
}

/// As [`run`] at `threads` job threads, also logging overlap signals (M21 21.38) as
/// (tick, receiver, began?, other, other is a sensor).
fn run_logs(
    sim: Sim,
    movers: Vec<EntityId>,
    ticks: u32,
    threads: usize,
) -> (Vec<Contact>, Vec<Overlap>) {
    let log = Log::default();
    let overlaps = Arc::new(Mutex::new(Vec::<Overlap>::new()));
    let Sim {
        mut world,
        mut physics,
        ..
    } = sim;
    let mut schedule = Schedule::new();
    schedule.add_in(
        Phase::PrePhysics,
        system(
            "test.move",
            move |world: &mut World, ctx: &SystemCtx<'_>| {
                for id in &movers {
                    if let Some(t) = world.get_mut::<Transform>(*id) {
                        t.translation.x += SPEED * ctx.dt;
                    }
                }
            },
        ),
    );
    schedule.add_in(
        Phase::Physics,
        system(
            "physics.step",
            move |world: &mut World, ctx: &SystemCtx<'_>| {
                let report = physics.tick(world, ctx.dt).unwrap();
                assert!(report.rejected.is_empty(), "{report:?}");
            },
        ),
    );
    let sink = Arc::clone(&log);
    schedule.add_processor(
        processor("test.contacts", Phase::PostPhysics)
            .receives::<ContactBegan>()
            .receives::<ContactEnded>()
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                let mut log = sink.lock().unwrap();
                for (id, c) in view.signals::<ContactBegan>().unwrap() {
                    log.push((ctx.tick.0, *id, true, c.other));
                }
                for (id, c) in view.signals::<ContactEnded>().unwrap() {
                    log.push((ctx.tick.0, *id, false, c.other));
                }
            }),
    );
    let sink = Arc::clone(&overlaps);
    schedule.add_processor(
        processor("test.overlaps", Phase::PostPhysics)
            .receives::<OverlapBegan>()
            .receives::<OverlapEnded>()
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                let mut log = sink.lock().unwrap();
                for (id, o) in view.signals::<OverlapBegan>().unwrap() {
                    log.push((ctx.tick.0, *id, true, o.other, o.other_sensor));
                }
                for (id, o) in view.signals::<OverlapEnded>().unwrap() {
                    log.push((ctx.tick.0, *id, false, o.other, o.other_sensor));
                }
            }),
    );
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = JobSystem::new(std::num::NonZeroUsize::new(threads).unwrap()).unwrap();
    sim.step(&mut world, &jobs, ticks);
    let contacts = log.lock().unwrap().clone();
    let overlaps = overlaps.lock().unwrap().clone();
    (contacts, overlaps)
}

fn sensor(sim: &mut Sim, kind: BodyKind) -> EntityId {
    let mut zone = Collider::new(ColliderShape::Box {
        half_extents: Vec3::splat(1.0),
    });
    zone.is_sensor = true;
    sim.spawn(Vec3::new(0.0, 1.1, 0.0), body(kind), zone)
}

fn kinematic_ball(sim: &mut Sim, x: f32) -> EntityId {
    sim.spawn(
        Vec3::new(x, 1.1, 0.0),
        body(BodyKind::Kinematic),
        Collider::new(ColliderShape::Sphere { radius: 0.25 }),
    )
}

fn character(sim: &mut Sim) -> EntityId {
    let id = kinematic_ball(sim, -5.0);
    sim.world
        .remove::<concordia_physics::RigidBody>(id)
        .unwrap();
    sim.world.remove::<Collider>(id).unwrap();
    sim.world.get_mut::<Transform>(id).unwrap().translation = Vec3::new(-5.0, 0.0, 0.0);
    sim.world
        .insert(id, CharacterController::default())
        .unwrap();
    sim.world
        .insert(
            id,
            CharacterMotion {
                velocity: Vec3::new(SPEED, 0.0, 0.0),
            },
        )
        .unwrap();
    id
}

/// Asserts `receiver` heard exactly one enter from `other` near `enter` and one exit near `exit`.
fn heard_once(
    log: &[(u64, EntityId, bool, EntityId)],
    receiver: EntityId,
    other: EntityId,
    enter: u64,
    exit: u64,
) {
    let mine: Vec<_> = log
        .iter()
        .filter(|e| e.1 == receiver)
        .map(|e| (e.0, e.2, e.3))
        .collect();
    assert_eq!(mine.len(), 2, "one enter and one exit: {log:?}");
    let near = |tick: u64, want: u64| tick.abs_diff(want) <= 3;
    assert!(
        mine[0].1 && mine[0].2 == other && near(mine[0].0, enter),
        "{mine:?}"
    );
    assert!(
        !mine[1].1 && mine[1].2 == other && near(mine[1].0, exit),
        "{mine:?}"
    );
}

#[test]
fn static_sensor_reports_a_kinematic_body_following_its_transform() {
    let mut sim = Sim::new();
    let zone = sensor(&mut sim, BodyKind::Static);
    let ball = kinematic_ball(&mut sim, -5.0);
    let log = run(sim, vec![ball], 200);
    // Overlap from tick 75, delivered on 76; apart from tick 125, delivered on 126.
    heard_once(&log, zone, ball, 76, 126);
    heard_once(&log, ball, zone, 76, 126);
}

#[test]
fn kinematic_sensor_reports_a_kinematic_body() {
    // A still kinematic sensor and a moving kinematic body (a standing townsperson's fear
    // radius and a wisp), then a moving sensor and a still body: the same windows.
    let mut sim = Sim::new();
    let zone = sensor(&mut sim, BodyKind::Kinematic);
    let ball = kinematic_ball(&mut sim, -5.0);
    let log = run(sim, vec![ball], 200);
    heard_once(&log, zone, ball, 76, 126);

    let mut sim = Sim::new();
    let zone = sensor(&mut sim, BodyKind::Kinematic);
    sim.world.get_mut::<Transform>(zone).unwrap().translation.x = -5.0;
    let ball = kinematic_ball(&mut sim, 0.0);
    let log = run(sim, vec![zone], 200);
    heard_once(&log, ball, zone, 76, 126);
}

#[test]
fn sensors_report_a_character_controller() {
    // A static sensor (a lamp's light) and a kinematic one (a wagon) both hear the walking
    // character, and the character hears them; a capsule of radius 0.3 enters at tick 74.
    let mut sim = Sim::new();
    sim.ground();
    let lamp = sensor(&mut sim, BodyKind::Static);
    let wagon = sensor(&mut sim, BodyKind::Kinematic);
    sim.world.get_mut::<Transform>(wagon).unwrap().translation.z = 10.0;
    let walker = character(&mut sim);
    let log = run(sim, vec![], 200);
    heard_once(&log, lamp, walker, 75, 127);
    heard_once(&log, walker, lamp, 75, 127);
    assert!(
        log.iter().all(|e| e.1 != wagon),
        "the wagon is 10 m away: {log:?}"
    );
}

#[test]
fn character_never_collides_with_its_own_inner_body() {
    // On open ground the character walks 60 ticks × 0.05 m = 3 m (from −5 to −2) and stays on
    // the floor, exactly as without an inner body; a guard for the S2 fix (passes before it).
    let mut sim = Sim::new();
    sim.ground();
    let walker = character(&mut sim);
    sim.step(60);
    let at = sim.pos(walker);
    assert!((at.x - (-2.0)).abs() < 0.02, "x = {}", at.x);
    assert!(at.y.abs() < 0.02, "y = {}", at.y);
}

#[test]
fn inner_body_reports_no_contacts_with_solid_bodies() {
    // The character walks from x = −5 through a 1 m dynamic cube resting at x = 0 (it pushes it,
    // as before 2.10a), and over the floor: its inner body is for sensors only, so no contact
    // signal ever names the character. Written after the S2b fix (a guard for the validation).
    let mut sim = Sim::new();
    sim.ground();
    sim.cube(Vec3::new(0.0, 0.5, 0.0));
    let walker = character(&mut sim);
    let log = run(sim, vec![], 200);
    assert!(
        log.iter().all(|e| e.1 != walker && e.3 != walker),
        "{log:?}"
    );
}

#[test]
fn characters_still_pass_through_each_other() {
    // Jolt characters never collided with each other (the crowd keeps them apart), and inner
    // bodies must not change that: two characters on one line walk head-on at 3 m/s from x = ∓2;
    // after 80 ticks each has moved 80 × 0.05 = 4 m, so they have swapped places.
    let mut sim = Sim::new();
    sim.ground();
    let a = character(&mut sim);
    sim.world.get_mut::<Transform>(a).unwrap().translation.x = -2.0;
    let b = character(&mut sim);
    sim.world.get_mut::<Transform>(b).unwrap().translation.x = 2.0;
    sim.world.get_mut::<CharacterMotion>(b).unwrap().velocity = Vec3::new(-SPEED, 0.0, 0.0);
    sim.step(80);
    assert!((sim.pos(a).x - 2.0).abs() < 0.02, "a at {}", sim.pos(a));
    assert!((sim.pos(b).x + 2.0).abs() < 0.02, "b at {}", sim.pos(b));
}

/// A sensor box of half extent `half` at `at` with `OverlapEvents` (monitorable as given).
fn area(sim: &mut Sim, at: Vec3, half: f32, monitorable: bool) -> EntityId {
    let mut zone = Collider::new(ColliderShape::Box {
        half_extents: Vec3::splat(half),
    });
    zone.is_sensor = true;
    let id = sim.spawn(at, body(BodyKind::Kinematic), zone);
    let events = OverlapEvents {
        monitorable,
        ..OverlapEvents::default()
    };
    sim.world.insert(id, events).unwrap();
    id
}

/// The overlap signals `receiver` heard, as (tick, began?, other, other is a sensor).
fn heard(log: &[Overlap], receiver: EntityId) -> Vec<(u64, bool, EntityId, bool)> {
    log.iter()
        .filter(|e| e.1 == receiver)
        .map(|e| (e.0, e.2, e.3, e.4))
        .collect()
}

/// The zone (a 1 m half-extent area at the origin, 1.1 m up), what moves through it and what
/// stays: a kinematic ball (radius 0.25, overlapping from tick 75 to 124 as in the header), a
/// second area of half extent 0.5 at z = 0.2 (overlapping while |x| < 1.5: from tick 70 to 129),
/// a static block inside the zone at z = 0.7 (overlapping from the first step), and a plain
/// sensor and a non-monitorable area inside it (never reported).
struct Scene {
    zone: EntityId,
    ball: EntityId,
    visitor: EntityId,
    block: EntityId,
    plain: EntityId,
    hidden: EntityId,
}

fn scene(threads: usize) -> (Sim, Scene) {
    let mut sim = Sim::with(PhysicsSettings::default(), threads);
    let zone = area(&mut sim, Vec3::new(0.0, 1.1, 0.0), 1.0, true);
    let ball = kinematic_ball(&mut sim, -5.0);
    let visitor = area(&mut sim, Vec3::new(-5.0, 1.1, 0.2), 0.5, true);
    let block = sim.spawn(
        Vec3::new(0.0, 1.1, 0.7),
        body(BodyKind::Static),
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::splat(0.25),
        }),
    );
    let mut plain = Collider::new(ColliderShape::Sphere { radius: 0.2 });
    plain.is_sensor = true;
    let plain = sim.spawn(Vec3::new(0.0, 1.1, -0.6), body(BodyKind::Kinematic), plain);
    let hidden = area(&mut sim, Vec3::new(0.5, 1.1, -0.6), 0.2, false);
    let ids = Scene {
        zone,
        ball,
        visitor,
        block,
        plain,
        hidden,
    };
    (sim, ids)
}

#[test]
fn an_area_hears_bodies_and_areas_enter_and_leave_in_order() {
    let (sim, s) = scene(1);
    let (_, log) = run_logs(sim, vec![s.ball, s.visitor], 200, 1);
    let zone = heard(&log, s.zone);
    let near = |tick: u64, want: u64| tick.abs_diff(want) <= 2;
    let first = |other: EntityId, began: bool| {
        zone.iter()
            .find(|e| e.2 == other && e.1 == began)
            .copied()
            .unwrap_or_else(|| panic!("no {began} for {other}: {zone:?}"))
    };
    // Signals are raised after the step and delivered a tick later.
    assert_eq!(
        first(s.block, true).0,
        1,
        "the block overlaps from the first step"
    );
    assert!(!first(s.block, true).3, "a block is a body, not an area");
    let (ball_in, ball_out) = (first(s.ball, true), first(s.ball, false));
    assert!(near(ball_in.0, 76) && near(ball_out.0, 126), "{zone:?}");
    let (visitor_in, visitor_out) = (first(s.visitor, true), first(s.visitor, false));
    assert!(
        near(visitor_in.0, 71) && near(visitor_out.0, 131),
        "{zone:?}"
    );
    assert!(visitor_in.3 && visitor_out.3, "the visitor is an area");
    assert_eq!(zone.len(), 5, "each enters once and leaves once: {zone:?}");
    assert!(
        zone.iter().all(|e| e.2 != s.plain && e.2 != s.hidden),
        "a plain sensor and a non-monitorable area aren't reported: {zone:?}"
    );
    // The visitor hears the zone (an area) as it passes; nothing hears the plain sensor.
    let visitor = heard(&log, s.visitor);
    assert!(
        visitor.iter().any(|e| e.2 == s.zone && e.1 && e.3),
        "{visitor:?}"
    );
    assert!(log.iter().all(|e| e.3 != s.plain), "{log:?}");
}

#[test]
fn the_overlap_list_follows_what_is_inside() {
    let (mut sim, s) = scene(1);
    sim.step(1);
    let list = |sim: &Sim| {
        sim.world
            .get::<OverlapEvents>(s.zone)
            .unwrap()
            .overlapping
            .clone()
    };
    let mut want = vec![s.block];
    want.sort();
    assert_eq!(list(&sim), want, "only the block at first");
    for _ in 0..99 {
        for id in [s.ball, s.visitor] {
            sim.world.get_mut::<Transform>(id).unwrap().translation.x += SPEED * common::DT;
        }
        sim.step(1);
    }
    // After 100 ticks of moving (99 here, the first step aside): ball at -5 + 99 × 0.05 = -0.05,
    // the visitor too: both inside.
    let mut want = vec![s.block, s.ball, s.visitor];
    want.sort();
    assert_eq!(list(&sim), want);
    assert!(
        sim.world
            .get::<OverlapEvents>(s.zone)
            .unwrap()
            .overlaps(s.ball)
    );
}

#[test]
fn overlap_events_are_the_same_at_1_and_8_threads() {
    let run_at = |threads: usize| {
        let (sim, s) = scene(threads);
        run_logs(sim, vec![s.ball, s.visitor], 200, threads)
    };
    assert_eq!(run_at(1), run_at(8));
}

#[test]
fn an_area_hears_a_character_walk_through() {
    // Godot's commonest trigger: the player (a character) walks into an Area3D. The capsule
    // (radius 0.3) overlaps the 1 m zone from tick 74 to 125, as in
    // `sensors_report_a_character_controller`.
    let mut sim = Sim::new();
    sim.ground();
    let zone = area(&mut sim, Vec3::new(0.0, 1.1, 0.0), 1.0, true);
    let walker = character(&mut sim);
    let (_, log) = run_logs(sim, vec![], 200, 1);
    let zone = heard(&log, zone);
    assert_eq!(zone.len(), 2, "{zone:?}");
    let near = |tick: u64, want: u64| tick.abs_diff(want) <= 3;
    assert!(
        zone[0].1 && zone[0].2 == walker && !zone[0].3 && near(zone[0].0, 75),
        "{zone:?}"
    );
    assert!(
        !zone[1].1 && zone[1].2 == walker && near(zone[1].0, 127),
        "{zone:?}"
    );
}
