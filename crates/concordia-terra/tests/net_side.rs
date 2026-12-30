//! Network role tags on processors and exclusive systems (M22 22.2c, ADR-0460).

mod common;

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{A, B, moving_world};
use concordia_core::id::EntityId;
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_terra::{
    NetRunRole, NetSide, Phase, ReplicatedComponents, Schedule, ScheduleError, SimLoop, SystemCtx,
    View, World, WorldHash, processor, system,
};

/// What a predicted command inserts.
#[derive(
    Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, concordia_reflect::Reflect,
)]
struct Mark {}

fn jobs() -> JobSystem {
    JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap()
}

fn world() -> World {
    let mut world = moving_world(4);
    for id in world.entity_ids_sorted() {
        world.insert(id, A(1)).unwrap();
        world.insert(id, B(0.0)).unwrap();
    }
    world
}

/// A counter and an exclusive system bumping it, tagged `side`.
fn counted_system(
    name: &str,
    side: NetSide,
    count: &Arc<AtomicUsize>,
) -> impl concordia_terra::System + use<> {
    let count = count.clone();
    let s = system(name, move |_: &mut World, _: &SystemCtx<'_>| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    match side {
        NetSide::Both => s,
        NetSide::Server => s.server_only(),
        NetSide::Client => s.client_only(),
        NetSide::Predicted => s.predicted(&[]),
    }
}

/// Runs a schedule with one server-only and one client-only system for `ticks`; returns
/// (server-only runs, client-only runs).
fn run_tagged(role: Option<NetRunRole>, ticks: u32) -> (usize, usize) {
    let server = Arc::new(AtomicUsize::new(0));
    let client = Arc::new(AtomicUsize::new(0));
    let mut schedule = Schedule::new();
    schedule.add_in(
        Phase::Physics,
        counted_system("sim.server", NetSide::Server, &server),
    );
    schedule.add_in(
        Phase::PostPhysics,
        counted_system("view.client", NetSide::Client, &client),
    );
    if let Some(role) = role {
        schedule.set_net_role(role);
    }
    let mut world = world();
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    sim.step(&mut world, &jobs(), ticks);
    (server.load(Ordering::SeqCst), client.load(Ordering::SeqCst))
}

/// A schedule doubling `A` and copying it into `B`, some processors tagged.
fn gameplay(tagged: bool) -> Schedule {
    let mut schedule = Schedule::new();
    let double = processor("double", Phase::PostPhysics).writes::<A>();
    let copy = processor("copy", Phase::FrameEnd)
        .reads::<A>()
        .writes::<B>();
    let (double, copy) = if tagged {
        (double.server_only(), copy)
    } else {
        (double, copy)
    };
    schedule.add_processor(double.run(|view: &mut View<'_>, _: &SystemCtx<'_>| {
        view.query::<&mut A>()
            .unwrap()
            .for_each(|_, a| a.0 = a.0.wrapping_mul(2).wrapping_add(1));
    }));
    schedule.add_processor(copy.run(|view: &mut View<'_>, _: &SystemCtx<'_>| {
        view.query::<(&A, &mut B)>()
            .unwrap()
            .for_each(|_, (a, b)| b.0 = a.0 as f32);
    }));
    schedule
}

fn hashes(schedule: Schedule, ticks: u32) -> Vec<WorldHash> {
    let mut world = world();
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let jobs = jobs();
    (0..ticks)
        .map(|_| {
            sim.step(&mut world, &jobs, 1);
            world.state_hash().unwrap()
        })
        .collect()
}

#[test]
fn server_only_systems_never_run_on_clients() {
    assert_eq!(run_tagged(Some(NetRunRole::Client), 5), (0, 5));
    assert_eq!(run_tagged(Some(NetRunRole::Server), 5), (5, 0));
}

#[test]
fn standalone_runs_every_tagged_system() {
    assert_eq!(run_tagged(None, 3), (3, 3));
    assert_eq!(run_tagged(Some(NetRunRole::Standalone), 3), (3, 3));
}

#[test]
fn standalone_hashes_are_unchanged() {
    let untagged = hashes(gameplay(false), 6);
    let tagged = hashes(gameplay(true), 6);
    let mut explicit = gameplay(true);
    explicit.set_net_role(NetRunRole::Standalone);
    assert_eq!(untagged, tagged, "tags alone change nothing standalone");
    assert_eq!(untagged, hashes(explicit, 6));
}

#[test]
fn the_server_role_with_no_client_systems_hashes_like_standalone() {
    let mut server = gameplay(true);
    server.set_net_role(NetRunRole::Server);
    assert_eq!(hashes(gameplay(false), 4), hashes(server, 4));
}

#[test]
fn a_skipped_processor_is_absent_from_the_plan_and_its_order_targets_are_ignored() {
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("predict", Phase::PostPhysics)
            .writes::<A>()
            .client_only()
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    schedule.add_processor(
        processor("after_predict", Phase::PostPhysics)
            .writes::<B>()
            .after("predict")
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    schedule.set_net_role(NetRunRole::Server);
    let mut world = world();
    schedule.plan(&mut world).unwrap();
    let names: Vec<&str> = schedule
        .waves()
        .into_iter()
        .flat_map(|(_, waves)| waves.into_iter().flatten())
        .collect();
    assert_eq!(names, vec!["after_predict"]);
}

#[test]
fn an_order_target_that_does_not_exist_is_still_an_error_with_a_role() {
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("p", Phase::PostPhysics)
            .after("missing")
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    schedule.set_net_role(NetRunRole::Client);
    let err = schedule.plan(&mut world()).unwrap_err();
    assert!(
        matches!(err, ScheduleError::UnknownProcessor { .. }),
        "{err}"
    );
}

#[test]
fn append_hands_the_role_to_a_standalone_schedule_and_keeps_a_set_one() {
    let mut net = Schedule::new();
    net.set_net_role(NetRunRole::Client);
    let mut all = Schedule::new();
    all.append(net);
    assert_eq!(all.net_role(), NetRunRole::Client);

    let mut server = Schedule::new();
    server.set_net_role(NetRunRole::Server);
    let mut other = Schedule::new();
    other.set_net_role(NetRunRole::Client);
    server.append(other);
    assert_eq!(server.net_role(), NetRunRole::Server);
}

#[test]
fn side_access_lists_tags_and_declared_writes() {
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("w", Phase::PostPhysics)
            .writes::<A>()
            .reads::<B>()
            .client_only()
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    schedule.add(system("x", |_: &mut World, _: &SystemCtx<'_>| {}).server_only());
    schedule.add_tick_end_system(system("late", |_: &mut World, _: &SystemCtx<'_>| {}));
    let access = schedule.side_access();
    assert_eq!(access.len(), 3);
    assert_eq!((access[0].name, access[0].side), ("w", NetSide::Client));
    assert_eq!(access[0].writes, vec!["A"]);
    assert!(!access[0].exclusive);
    assert_eq!(
        (access[1].side, access[1].exclusive),
        (NetSide::Server, true)
    );
    assert_eq!(access[2].name, "late");
}

#[test]
fn tick_end_systems_run_after_the_clock_and_honour_the_role() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let skipped = Arc::new(AtomicUsize::new(0));
    let mut schedule = Schedule::new();
    let log = seen.clone();
    schedule.add_tick_end_system(system("late", move |w: &mut World, _: &SystemCtx<'_>| {
        let tick = w.resource::<concordia_terra::SimClock>().unwrap().tick.0;
        log.lock().unwrap().push(tick);
    }));
    schedule.add_tick_end_system(counted_system("late.client", NetSide::Client, &skipped));
    schedule.set_net_role(NetRunRole::Server);
    assert_eq!(
        schedule.tick_end_system_names(),
        vec!["late", "late.client"]
    );
    let mut world = world();
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    sim.step(&mut world, &jobs(), 3);
    assert_eq!(*seen.lock().unwrap(), vec![1, 2, 3]);
    assert_eq!(skipped.load(Ordering::SeqCst), 0);
}

fn client_writer() -> Schedule {
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("local_hp", Phase::PostPhysics)
            .writes::<A>()
            .client_only()
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    schedule
}

fn replicated(names: &[&str]) -> ReplicatedComponents {
    ReplicatedComponents(
        names
            .iter()
            .map(|n| (*n).to_owned())
            .collect::<BTreeSet<_>>(),
    )
}

#[test]
fn a_client_only_processor_writing_a_replicated_component_is_refused_naming_both() {
    let mut world = world();
    world.insert_resource(replicated(&["A"]));
    let mut schedule = client_writer();
    schedule.set_net_role(NetRunRole::Client);
    let err = schedule.plan(&mut world).unwrap_err();
    match &err {
        ScheduleError::ClientWritesReplicated {
            processor,
            component,
        } => assert_eq!((processor.as_str(), component.as_str()), ("local_hp", "A")),
        other => panic!("wrong error: {other}"),
    }
    assert!(err.to_string().contains("local_hp") && err.to_string().contains('A'));
}

#[test]
fn the_replicated_write_check_needs_a_role_and_the_resource() {
    let mut standalone = world();
    standalone.insert_resource(replicated(&["A"]));
    client_writer().plan(&mut standalone).unwrap();

    let mut no_resource = client_writer();
    no_resource.set_net_role(NetRunRole::Client);
    no_resource.plan(&mut world()).unwrap();

    let mut other = world();
    other.insert_resource(replicated(&["B"]));
    let mut unrelated = client_writer();
    unrelated.set_net_role(NetRunRole::Server);
    unrelated.plan(&mut other).unwrap();
}

#[test]
fn net_side_runs_as_each_role() {
    use NetRunRole::{Client, Server, Standalone};
    for role in [Standalone, Server, Client] {
        assert!(NetSide::Both.runs_as(role));
    }
    assert!(NetSide::Server.runs_as(Standalone) && NetSide::Server.runs_as(Server));
    assert!(!NetSide::Server.runs_as(Client));
    assert!(NetSide::Client.runs_as(Standalone) && NetSide::Client.runs_as(Client));
    assert!(!NetSide::Client.runs_as(Server));
    assert_eq!(processor("p", Phase::PostPhysics).side(), NetSide::Both);
    assert_eq!(
        processor("p", Phase::PostPhysics).server_only().side(),
        NetSide::Server
    );
}

#[test]
fn a_running_loop_changes_role_between_ticks() {
    let server = Arc::new(AtomicUsize::new(0));
    let mut schedule = Schedule::new();
    schedule.add(counted_system("sim.server", NetSide::Server, &server));
    let mut world = world();
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let standalone = format!("{:?}", sim.schedule().waves());
    assert!(world.resource::<NetRunRole>().is_none());
    for (role, runs) in [(NetRunRole::Client, 0), (NetRunRole::Standalone, 2)] {
        sim.set_net_role(&mut world, role).unwrap();
        assert_eq!(world.resource::<NetRunRole>(), Some(&role));
        sim.step(&mut world, &jobs(), 2);
        assert_eq!(server.load(Ordering::SeqCst), runs);
    }
    assert_eq!(format!("{:?}", sim.schedule().waves()), standalone);
}

#[test]
fn a_role_a_running_loop_cannot_plan_changes_nothing() {
    let mut world = world();
    world.insert_resource(replicated(&["A"]));
    let mut sim = SimLoop::new(TickRate::HZ_60, client_writer(), &mut world).unwrap();
    let before = format!("{:?}", sim.schedule().waves());
    let err = sim
        .set_net_role(&mut world, NetRunRole::Client)
        .unwrap_err();
    assert!(matches!(err, ScheduleError::ClientWritesReplicated { .. }));
    assert_eq!(sim.schedule().net_role(), NetRunRole::Standalone);
    assert_eq!(format!("{:?}", sim.schedule().waves()), before);
    assert!(world.resource::<NetRunRole>().is_none());
}

/// Runs the predicted nodes twice a tick, the second time as a re-run.
struct Twice(concordia_terra::PredictedSignals);

impl concordia_terra::Predictor for Twice {
    fn predict(
        &mut self,
        world: &mut World,
        ctx: &SystemCtx<'_>,
        pass: &mut concordia_terra::PredictPass<'_>,
    ) {
        let all = world.entity_ids_sorted();
        // `jump` only touches entities with `Predicted`.
        assert_eq!(pass.writes(world, all[0]), BTreeSet::from(["A"]));
        assert_eq!(pass.writes(world, all[1]), BTreeSet::from(["A", "B"]));
        let tick = concordia_terra::PredictedTick {
            tick: ctx.tick,
            dt: ctx.dt,
            dt_exact: ctx.dt_exact,
        };
        pass.run(world, tick, false, &mut self.0);
        pass.run(world, tick, true, &mut self.0);
    }
}

/// A predicted processor adding 1 to `A` and trying to change what it must not, and a predicted
/// exclusive system.
fn predicted_schedule(runs: &Arc<AtomicUsize>, all: Vec<EntityId>) -> Schedule {
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("walk", Phase::PostPhysics)
            .writes::<A>()
            .predicted()
            .run(move |view: &mut View<'_>, _: &SystemCtx<'_>| {
                view.query::<&mut A>().unwrap().for_each(|_, a| a.0 += 1);
                let commands = view.commands().unwrap();
                let new = commands.spawn();
                commands.insert(new, A(100));
                for id in &all {
                    commands.insert(*id, Mark {});
                }
            }),
    );
    let runs = runs.clone();
    schedule.add_in(
        Phase::PostPhysics,
        system("jump", move |_: &mut World, ctx: &SystemCtx<'_>| {
            let again = ctx.predicted == concordia_terra::PredictedRun::Again;
            runs.fetch_add(if again { 100 } else { 1 }, Ordering::SeqCst);
        })
        .predicted(&["B"])
        .only_with::<concordia_terra::Predicted>(),
    );
    schedule.set_predictor(Twice(Default::default()));
    schedule
}

#[test]
fn a_client_runs_predicted_systems_only_in_the_pass_and_only_on_marked_entities() {
    let mut world = world();
    let ids = world.entity_ids_sorted();
    world.insert(ids[1], concordia_terra::Predicted {}).unwrap();
    let runs = Arc::new(AtomicUsize::new(0));
    let mut schedule = predicted_schedule(&runs, ids.clone());
    schedule.set_net_role(NetRunRole::Client);
    // They may write what the server owns.
    world.insert_resource(ReplicatedComponents(BTreeSet::from(["A".to_owned()])));
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    sim.step(&mut world, &jobs(), 1);
    let values: Vec<u32> = ids.iter().map(|e| world.get::<A>(*e).unwrap().0).collect();
    assert_eq!(values, [1, 3, 1, 1], "twice, on the marked one");
    assert_eq!(world.entity_ids_sorted(), ids, "nothing spawned");
    let marked: Vec<EntityId> = world.entities_with::<Mark>().collect();
    assert_eq!(marked, [ids[1]], "commands reach marked entities only");
    assert_eq!(runs.load(Ordering::SeqCst), 101, "a first run and a re-run");
}

#[test]
fn the_server_and_standalone_run_predicted_systems_as_usual() {
    for role in [NetRunRole::Server, NetRunRole::Standalone] {
        let mut world = world();
        let ids = world.entity_ids_sorted();
        let runs = Arc::new(AtomicUsize::new(0));
        let mut schedule = predicted_schedule(&runs, ids.clone());
        schedule.set_net_role(role);
        let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
        sim.step(&mut world, &jobs(), 1);
        assert!(ids.iter().all(|e| world.get::<A>(*e).unwrap().0 == 2));
        assert_eq!(world.entity_ids_sorted().len(), ids.len() + 1);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn a_predicted_processor_in_presentation_is_refused() {
    let mut schedule = Schedule::new();
    schedule.add_processor(
        processor("late", Phase::Presentation)
            .predicted()
            .run(|_: &mut View<'_>, _: &SystemCtx<'_>| {}),
    );
    let err = schedule.plan(&mut world()).unwrap_err();
    assert!(err.to_string().contains("late"), "{err}");
}
