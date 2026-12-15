//! Game pause (M21 21.27; Unreal's `SetGamePaused` and `bTickEvenWhenPaused`, Godot's
//! `SceneTree.paused` and `process_mode`): while paused, simulation processors skip entities not
//! tagged to tick while paused; presentation keeps running; the same at 1 and 8 threads.

mod common;

use std::num::NonZeroUsize;

use common::{Pos, Vel, moving_world};
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_terra::{
    GamePause, NamedQuery, Phase, Schedule, SimLoop, SystemCtx, TicksNever, TicksOnlyWhenPaused,
    TicksWhenPaused, View, World, is_paused, processor, set_tagged, ticks_now,
};

const CHUNK: NonZeroUsize = NonZeroUsize::new(256).unwrap();

fn jobs(threads: usize) -> JobSystem {
    JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap()
}

/// Moves `Pos` by `Vel` in `phase`.
fn mover(phase: Phase) -> Schedule {
    let mut schedule = Schedule::new();
    schedule.add_processor(processor("move", phase).writes::<Pos>().reads::<Vel>().run(
        |view: &mut View<'_>, _: &SystemCtx<'_>| {
            view.query::<(&mut Pos, &Vel)>()
                .unwrap()
                .par_for_each(&jobs(2), CHUNK, |_, (p, v)| p.x += v.x);
        },
    ));
    schedule
}

fn x(world: &World, id: EntityId) -> f32 {
    world.get::<Pos>(id).unwrap().x
}

fn pause(world: &mut World, paused: bool) {
    world.insert_resource(GamePause { paused });
}

/// Four movers: [plain, always, only-while-paused, plain].
fn tagged() -> (World, Vec<EntityId>) {
    let mut world = moving_world(4);
    let ids = world.entity_ids_sorted();
    set_tagged::<TicksWhenPaused>(&mut world, [ids[1]]);
    set_tagged::<TicksOnlyWhenPaused>(&mut world, [ids[2]]);
    (world, ids)
}

fn moved(world: &World, ids: &[EntityId], before: &[f32]) -> Vec<bool> {
    ids.iter()
        .zip(before)
        .map(|(&id, b)| x(world, id) != *b)
        .collect()
}

#[test]
fn paused_processors_tick_only_entities_that_tick_while_paused() {
    let (mut world, ids) = tagged();
    let mut sim = SimLoop::new(TickRate::HZ_60, mover(Phase::PostPhysics), &mut world).unwrap();
    let start: Vec<f32> = ids.iter().map(|&id| x(&world, id)).collect();
    sim.step(&mut world, &jobs(1), 2);
    assert_eq!(
        moved(&world, &ids, &start),
        [true, true, false, true],
        "unpaused: everything but the only-while-paused entity"
    );
    pause(&mut world, true);
    assert!(is_paused(&world));
    let held: Vec<f32> = ids.iter().map(|&id| x(&world, id)).collect();
    sim.step(&mut world, &jobs(1), 3);
    assert_eq!(
        moved(&world, &ids, &held),
        [false, true, true, false],
        "paused: only Always and WhenPaused"
    );
    pause(&mut world, false);
    let resumed: Vec<f32> = ids.iter().map(|&id| x(&world, id)).collect();
    sim.step(&mut world, &jobs(1), 1);
    let speed = world.get::<Vel>(ids[0]).unwrap().x;
    assert_eq!(x(&world, ids[0]), resumed[0] + speed, "resumes exactly");
}

#[test]
fn presentation_processors_keep_running_while_paused() {
    let (mut world, ids) = tagged();
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = seen.clone();
    let mut schedule = Schedule::new();
    schedule.add_processor(processor("look", Phase::Presentation).reads::<Pos>().run(
        move |view: &mut View<'_>, _: &SystemCtx<'_>| {
            let mut n = 0;
            view.query::<&Pos>().unwrap().for_each(|_, _| n += 1);
            count.store(n, std::sync::atomic::Ordering::Relaxed);
        },
    ));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    pause(&mut world, true);
    sim.step(&mut world, &jobs(1), 1);
    assert_eq!(
        seen.load(std::sync::atomic::Ordering::Relaxed),
        ids.len(),
        "presentation sees every entity while paused"
    );
}

#[test]
fn ticks_now_follows_the_pause_and_the_tags() {
    let (mut world, ids) = tagged();
    let now = |w: &World| ids.iter().map(|&id| ticks_now(w, id)).collect::<Vec<_>>();
    assert_eq!(now(&world), [true, true, false, true]);
    pause(&mut world, true);
    assert_eq!(now(&world), [false, true, true, false]);
}

#[test]
fn pausing_is_the_same_at_1_and_8_threads() {
    let run = |threads: usize| {
        let (mut world, ids) = tagged();
        let mut sim = SimLoop::new(TickRate::HZ_60, mover(Phase::PostPhysics), &mut world).unwrap();
        for tick in 0..12 {
            pause(&mut world, tick % 4 >= 2);
            sim.step(&mut world, &jobs(threads), 1);
        }
        (
            world.state_hash().unwrap(),
            ids.iter().map(|&id| x(&world, id)).collect::<Vec<_>>(),
        )
    };
    assert_eq!(run(1), run(8));
}

/// While paused, a processor's own rows skip sleeping entities, but a by-name read that asks
/// for them (a script subsystem or lookup) still sees every holder: pausing stops ticking, it
/// doesn't hide entities (Unreal's paused actors stay readable).
#[test]
fn paused_entities_stay_readable_by_name_when_asked() {
    let (mut world, _) = tagged();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let mut schedule = Schedule::new();
    schedule.add_processor(processor("count", Phase::PostPhysics).reads::<Pos>().run(
        move |view: &mut View<'_>, _: &SystemCtx<'_>| {
            let rows = view.batch(&NamedQuery::fetch(["Pos"])).unwrap().ids.len();
            let all = view
                .batch(&NamedQuery::fetch(["Pos"]).including_paused())
                .unwrap()
                .ids
                .len();
            let mut typed = 0;
            view.query::<&Pos>().unwrap().for_each(|_, _| typed += 1);
            log.lock().unwrap().push((rows, all, typed));
        },
    ));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    sim.step(&mut world, &jobs(1), 1);
    pause(&mut world, true);
    sim.step(&mut world, &jobs(1), 1);
    assert_eq!(
        *seen.lock().unwrap(),
        [(3, 4, 3), (2, 4, 2)],
        "unpaused: all but only-while-paused; paused: Always and WhenPaused, yet all four by name"
    );
}

/// M21 21.48 (Unreal's `SetActorTickEnabled(false)`, Godot's `PROCESS_MODE_DISABLED`): an entity
/// tagged `TicksNever` is skipped by simulation processors paused or not, even when it would tick
/// while paused, while presentation still sees it; untagging resumes it exactly.
#[test]
fn tick_disabled_entities_skip_simulation_but_not_presentation() {
    let (mut world, ids) = tagged();
    set_tagged::<TicksNever>(&mut world, [ids[1], ids[3]]);
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = seen.clone();
    let mut schedule = mover(Phase::PostPhysics);
    schedule.add_processor(processor("look", Phase::Presentation).reads::<Pos>().run(
        move |view: &mut View<'_>, _: &SystemCtx<'_>| {
            let mut n = 0;
            view.query::<&Pos>().unwrap().for_each(|_, _| n += 1);
            count.store(n, std::sync::atomic::Ordering::Relaxed);
        },
    ));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let start: Vec<f32> = ids.iter().map(|&id| x(&world, id)).collect();
    sim.step(&mut world, &jobs(1), 2);
    assert_eq!(
        moved(&world, &ids, &start),
        [true, false, false, false],
        "unpaused: the disabled ones hold"
    );
    let now = |w: &World| ids.iter().map(|&id| ticks_now(w, id)).collect::<Vec<_>>();
    assert_eq!(now(&world), [true, false, false, false]);
    pause(&mut world, true);
    let held: Vec<f32> = ids.iter().map(|&id| x(&world, id)).collect();
    sim.step(&mut world, &jobs(1), 2);
    assert_eq!(
        moved(&world, &ids, &held),
        [false, false, true, false],
        "paused: Always doesn't beat disabled"
    );
    assert_eq!(seen.load(std::sync::atomic::Ordering::Relaxed), ids.len());
    pause(&mut world, false);
    set_tagged::<TicksNever>(&mut world, []);
    let before = x(&world, ids[3]);
    sim.step(&mut world, &jobs(1), 1);
    let speed = world.get::<Vel>(ids[3]).unwrap().x;
    assert_eq!(x(&world, ids[3]), before + speed, "re-enabled, it resumes");
}
