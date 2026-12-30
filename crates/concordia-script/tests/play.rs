//! `schedule_hosts`: several hosts' processors in one schedule, and one Presentation system that
//! emits their logs host by host (M6 6.5b: scripts and plugins start play through it).

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_core::id::DeterministicIdGen;
use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_script::{
    HostConfig, ModuleSource, ScriptBackend, ScriptHost, Templates, TestBackend, run_end_play,
    schedule_hosts,
};
use concordia_script_guest::{Module, ModuleDesc, Phase, RunCtx, describe_type, processor};
use concordia_terra::{NetRunRole, Schedule, SimLoop, World};
use serde::{Deserialize, Serialize};

const EMIT: &str = "test.emit_logs";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "alpha.A", default)]
struct A {
    n: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "beta.B", default)]
struct B {
    n: u32,
}

/// Logs in `PostPhysics`.
struct Alpha;

impl Module for Alpha {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "alpha".into(),
            version: 1,
            types: Vec::new(),
            components: vec![describe_type::<A>()],
            signals: Vec::new(),
            traits: Vec::new(),
            processors: vec![
                processor("alpha.say", Phase::PostPhysics)
                    .with::<A>()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        ctx.log("alpha says");
        Ok(())
    }
}

/// Logs in `PrePhysics`, earlier in the tick than `Alpha`.
struct Beta;

impl Module for Beta {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "beta".into(),
            version: 1,
            types: Vec::new(),
            components: vec![describe_type::<B>()],
            signals: Vec::new(),
            traits: Vec::new(),
            processors: vec![processor("beta.say", Phase::PrePhysics).with::<B>().build()],
            ..Default::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        ctx.log("beta says");
        Ok(())
    }
}

fn host(backend: &TestBackend, name: &str, registry: &mut TypeRegistry) -> ScriptHost {
    let module = backend.load(&ModuleSource::Linked(name.into())).unwrap();
    ScriptHost::load(module, registry, HostConfig::default()).unwrap()
}

/// `alpha` then `beta`, scheduled together, with one entity each.
fn rig() -> (Schedule, World, Vec<ScriptHost>) {
    let mut registry = TypeRegistry::default();
    concordia_terra_sim::register(&mut registry).unwrap();
    let backend = TestBackend::new().link::<Alpha>().link::<Beta>();
    let hosts = vec![
        host(&backend, "alpha", &mut registry),
        host(&backend, "beta", &mut registry),
    ];
    let mut schedule = Schedule::new();
    schedule_hosts(&hosts, &registry, &Templates::new(), &mut schedule, EMIT).unwrap();
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(7);
    for name in ["alpha.A", "beta.B"] {
        let id = world.spawn(&mut ids).unwrap();
        world
            .set_json(id, name, serde_json::json!({"n": 0}), &registry)
            .unwrap();
    }
    (schedule, world, hosts)
}

#[test]
fn every_hosts_processors_then_one_presentation_emit_system() {
    let (mut schedule, mut world, _) = rig();
    assert_eq!(schedule.names(), ["alpha.say", "beta.say", EMIT]);
    schedule.plan(&mut world).unwrap();
    let presentation: Vec<&str> = schedule
        .waves()
        .into_iter()
        .filter(|(phase, _)| *phase == concordia_terra::Phase::Presentation)
        .flat_map(|(_, waves)| waves.into_iter().flatten())
        .collect();
    assert_eq!(presentation, [EMIT], "the emit system runs in Presentation");
}

#[test]
fn no_hosts_schedule_nothing() {
    let mut schedule = Schedule::new();
    let registry = TypeRegistry::default();
    schedule_hosts(&[], &registry, &Templates::new(), &mut schedule, EMIT).unwrap();
    assert!(schedule.names().is_empty());
}

#[test]
fn logs_of_one_tick_are_emitted_host_by_host() {
    use tracing_subscriber::layer::SubscriberExt;
    let ring = Arc::new(concordia_core::log::LogRing::new(
        NonZeroUsize::new(64).unwrap(),
    ));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        let (schedule, mut world, _hosts) = rig();
        let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
        let jobs = JobSystem::new(NonZeroUsize::MIN).unwrap();
        sim.step(&mut world, &jobs, 1);
    });
    let messages: Vec<String> = ring.tail(None).into_iter().map(|r| r.message).collect();
    assert_eq!(
        messages,
        ["alpha says", "beta says"],
        "host order, though beta ran first in the tick"
    );
}

/// Logs once on the server as play ends.
struct Closing;

impl Module for Closing {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "closing".into(),
            processors: vec![
                processor("closing.save", Phase::EndPlay)
                    .server_only()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        ctx.log("saved");
        Ok(())
    }
}

#[test]
fn a_server_only_end_play_processor_never_runs_on_a_client() {
    let mut registry = TypeRegistry::default();
    concordia_terra_sim::register(&mut registry).unwrap();
    let hosts = [host(
        &TestBackend::new().link::<Closing>(),
        "closing",
        &mut registry,
    )];
    let jobs = JobSystem::new(NonZeroUsize::MIN).unwrap();
    for (role, runs) in [(NetRunRole::Client, 0), (NetRunRole::Server, 1)] {
        let mut world = World::new();
        world.insert_resource(role);
        run_end_play(&hosts, &registry, &Templates::new(), &mut world, &jobs).unwrap();
        assert_eq!(hosts[0].logs().len(), runs, "{role:?}");
    }
}
