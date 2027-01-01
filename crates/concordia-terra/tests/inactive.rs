//! The inactive state's simulation side (M21 21.6, ADR-0442): processors skip entities tagged
//! `InactiveInHierarchy`; observers still see them.

mod common;

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use common::{A, Pos, Vel, moving_world};
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_terra::{
    InactiveInHierarchy, Observe, Phase, Schedule, SimLoop, SystemCtx, View, World, observer,
    processor, set_inactive_in_hierarchy,
};

const CHUNK: NonZeroUsize = NonZeroUsize::new(256).unwrap();

fn jobs(threads: usize) -> JobSystem {
    JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap()
}

/// A schedule that moves `Pos` by `Vel` each tick.
fn mover() -> Schedule {
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("move", Phase::PostPhysics)
            .writes::<Pos>()
            .reads::<Vel>()
            .run(|view: &mut View<'_>, _: &SystemCtx<'_>| {
                view.query::<(&mut Pos, &Vel)>().unwrap().par_for_each(
                    &jobs(2),
                    CHUNK,
                    |_, (p, v)| p.x += v.x,
                );
            }),
    );
    schedule
}

fn x(world: &World, id: EntityId) -> f32 {
    world.get::<Pos>(id).unwrap().x
}

#[test]
fn processors_skip_inactive_entities_and_resume_them_exactly() {
    let mut world = moving_world(4);
    let ids = world.entity_ids_sorted();
    let mut sim = SimLoop::new(TickRate::HZ_60, mover(), &mut world).unwrap();
    let before: Vec<f32> = ids.iter().map(|&id| x(&world, id)).collect();
    set_inactive_in_hierarchy(&mut world, BTreeSet::from([ids[1]]));
    sim.step(&mut world, &jobs(1), 3);
    assert_eq!(
        x(&world, ids[1]),
        before[1],
        "an inactive entity isn't ticked"
    );
    assert_ne!(x(&world, ids[0]), before[0], "the others are");
    let paused = x(&world, ids[1]);
    set_inactive_in_hierarchy(&mut world, BTreeSet::<EntityId>::new());
    assert!(world.get::<InactiveInHierarchy>(ids[1]).is_none());
    sim.step(&mut world, &jobs(1), 1);
    let speed = world.get::<Vel>(ids[1]).unwrap().x;
    assert_eq!(
        x(&world, ids[1]),
        paused + speed,
        "it resumes from where it stopped"
    );
}

#[test]
fn set_inactive_in_hierarchy_tags_exactly_the_wanted_living_entities() {
    let mut world = moving_world(5);
    let ids = world.entity_ids_sorted();
    let wanted = BTreeSet::from([ids[0], ids[3]]);
    assert_eq!(set_inactive_in_hierarchy(&mut world, wanted.clone()), 2);
    assert_eq!(
        set_inactive_in_hierarchy(&mut world, wanted.clone()),
        0,
        "idempotent"
    );
    let mut tagged: Vec<EntityId> = world.entities_with::<InactiveInHierarchy>().collect();
    tagged.sort();
    assert_eq!(tagged, [ids[0], ids[3]]);
    assert_eq!(world.sorted_with::<InactiveInHierarchy>(), tagged);
    let twice = world.entities_with::<InactiveInHierarchy>();
    let twice = twice.chain(world.entities_with::<InactiveInHierarchy>());
    assert_eq!(concordia_terra::sorted_ids(twice), tagged, "no repeats");
    // A dead id is refused quietly; the rest still apply.
    world.despawn(ids[4]).unwrap();
    let changed = set_inactive_in_hierarchy(&mut world, BTreeSet::from([ids[3], ids[4]]));
    assert_eq!(
        changed, 1,
        "ids[0] loses the tag; the dead ids[4] can't gain it"
    );
    let hash_with = world.state_hash().unwrap();
    set_inactive_in_hierarchy(&mut world, BTreeSet::<EntityId>::new());
    assert_ne!(
        world.state_hash().unwrap(),
        hash_with,
        "the tag is hashed state"
    );
    assert_eq!(world.entities_with::<InactiveInHierarchy>().count(), 0);
}

#[test]
fn observers_still_see_inactive_entities() {
    let seen: Arc<Mutex<Vec<EntityId>>> = Arc::default();
    let mut schedule = Schedule::new();
    let log = seen.clone();
    schedule.add_processor(observer::<A>("on_add_a", Observe::Add).reads::<A>().run(
        move |view: &mut View<'_>, _: &SystemCtx<'_>| {
            let observed = view.observed().to_vec();
            let query = view.query::<&A>().unwrap();
            query.for_each_of(&observed, |id, _| log.lock().unwrap().push(id));
        },
    ));
    let mut world = moving_world(2);
    let ids = world.entity_ids_sorted();
    set_inactive_in_hierarchy(&mut world, BTreeSet::from([ids[0]]));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    world.insert(ids[0], A(1)).unwrap();
    sim.step(&mut world, &jobs(1), 1);
    assert_eq!(*seen.lock().unwrap(), [ids[0]]);
}

#[test]
fn skipping_is_deterministic_across_thread_counts() {
    let run = |threads: usize| {
        let mut world = moving_world(2_000);
        let ids = world.entity_ids_sorted();
        let mut sim = SimLoop::new(TickRate::HZ_60, mover(), &mut world).unwrap();
        for tick in 0..6usize {
            let wanted: BTreeSet<EntityId> = ids.iter().copied().skip(tick).step_by(3).collect();
            set_inactive_in_hierarchy(&mut world, wanted.clone());
            sim.step(&mut world, &jobs(threads), 1);
        }
        world.state_hash().unwrap()
    };
    assert_eq!(run(1), run(8));
}

/// The view filter is one check per archetype: with 100k entities, a run with an inactive
/// archetype costs no more than the run without one (generous bound against noisy machines).
#[test]
fn filtering_100k_entities_adds_almost_nothing() {
    let time = |inactive: usize| {
        let mut world = moving_world(100_000);
        let ids = world.entity_ids_sorted();
        let wanted: BTreeSet<EntityId> = ids.iter().copied().take(inactive).collect();
        set_inactive_in_hierarchy(&mut world, wanted.clone());
        let mut sim = SimLoop::new(TickRate::HZ_60, mover(), &mut world).unwrap();
        sim.step(&mut world, &jobs(1), 2);
        let start = Instant::now();
        sim.step(&mut world, &jobs(1), 20);
        start.elapsed()
    };
    let (base, filtered) = (time(0), time(1));
    let (base, filtered) = (base.min(time(0)), filtered.min(time(1)));
    eprintln!("100k entities, 20 ticks: {base:?} without, {filtered:?} with an inactive one");
    assert!(
        filtered.as_secs_f64() <= base.as_secs_f64() * 1.25 + 0.005,
        "{filtered:?} vs {base:?}"
    );
}
