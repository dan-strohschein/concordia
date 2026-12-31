//! Engine modules: types, systems, methods and play-time state contributed from outside the crate (M1 phase 1.0).

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::Harness;
use concordia_api::{
    ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, Method, MethodInfo, PlaySetup, WorldSel,
};
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_scene::builtin::Transform;
use concordia_terra::{Schedule, SystemCtx, World, register_component, system};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Hit points (a module-provided component).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(transparent)]
struct Health(u32);

/// Counts play sessions; `Drop` counts when the engine discards the state.
#[derive(Debug)]
struct ProbeState {
    value: u32,
    dropped: Arc<AtomicUsize>,
}

impl Drop for ProbeState {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

/// Positions seen by the module's system (to check it runs after `integrate_velocity`).
#[derive(Debug, Clone, Default, PartialEq)]
struct Seen(Vec<f32>);

/// Marker a module puts into each new play world.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Prepared(usize);

/// Return the probe module's play state value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct ProbeValue;

/// `probe.value` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
struct ProbeParams {}

/// `probe.value` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct ProbeResult {
    /// The value.
    value: u32,
}

impl Method for ProbeValue {
    const NAME: &'static str = "probe.value";
    const MUTATES: bool = false;
    type Params = ProbeParams;
    type Result = ProbeResult;

    fn call(engine: &mut Engine, _: &CallCtx, _: ProbeParams) -> Result<ProbeResult, ApiError> {
        let state = engine
            .play_state::<ProbeState>()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
        Ok(ProbeResult { value: state.value })
    }
}

#[derive(Debug, Default)]
struct Probe {
    started: Arc<AtomicUsize>,
    dropped: Arc<AtomicUsize>,
}

impl EngineModule for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_component::<Health>(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![MethodInfo::of::<ProbeValue>()]
    }

    fn start_play(&self, world: &mut World) -> Result<PlaySetup, ApiError> {
        let n = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        world.insert_resource(Prepared(n));
        let record = system("probe.record", |world: &mut World, _: &SystemCtx<'_>| {
            let mut xs = Vec::new();
            if let Ok(mut q) = world.query::<&Transform>() {
                q.for_each(world, |_, t| xs.push(t.translation.x));
            }
            let seen = world.resource::<Seen>().cloned().unwrap_or_default();
            world.insert_resource(Seen([seen.0, xs].concat()));
        });
        let mut schedule = Schedule::new();
        schedule.add(record);
        Ok(PlaySetup {
            schedule,
            state: Some(Box::new(ProbeState {
                value: 40 + n as u32,
                dropped: Arc::clone(&self.dropped),
            })),
        })
    }
}

/// A module that claims a method name another module already has.
#[derive(Debug)]
struct Clash(&'static str);

impl EngineModule for Clash {
    fn name(&self) -> &'static str {
        "clash"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        match self.0 {
            "probe.value" => vec![MethodInfo::of::<ProbeValue>()],
            _ => Vec::new(),
        }
    }
}

fn with_modules(modules: Vec<Arc<dyn EngineModule>>) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    Harness::with_config(dir, move |c| c.modules = modules).ready()
}

#[test]
fn module_types_are_registered_and_schema_visible() {
    let mut h = with_modules(vec![Arc::new(Probe::default())]);
    let schema = h.ok("schema.get", json!({"name": "Health"}));
    assert_eq!(schema["schema"]["type"], "integer", "{schema}");
    let spawned = h.ok("entity.spawn", json!({"components": {"Health": 7}}));
    let got = h.ok(
        "component.get",
        json!({"entity": spawned["id"], "component": "Health"}),
    );
    assert_eq!(got["value"], 7);
}

#[test]
fn module_methods_dispatch_and_appear_in_schema_index() {
    let mut h = with_modules(vec![Arc::new(Probe::default())]);
    let index = h.ok("schema.get", json!({}));
    let names: Vec<&str> = index["schema"]["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert!(names.contains(&"probe.value"), "{names:?}");
    assert!(names.windows(2).all(|w| w[0] < w[1]), "sorted: {names:?}");
    assert!(h.engine.methods().get("probe.value").is_some());
    let described = h.ok("schema.get", json!({"name": "probe.value"}));
    assert_eq!(described["schema"]["mutates"], false);
}

#[test]
fn core_methods_are_unchanged_without_modules() {
    let h = Harness::new();
    let core: Vec<&str> = concordia_api::methods().names().collect();
    let engine: Vec<&str> = h.engine.methods().names().collect();
    assert_eq!(engine, core);
}

#[test]
fn duplicate_method_name_across_modules_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = common::config(&dir);
    config.modules = vec![Arc::new(Probe::default()), Arc::new(Clash("probe.value"))];
    let err = Engine::new(config).expect_err("duplicate method");
    assert!(err.message.contains("probe.value"), "{}", err.message);
    assert!(err.message.contains("clash"), "{}", err.message);
}

#[test]
fn duplicate_module_name_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = common::config(&dir);
    config.modules = vec![Arc::new(Clash("none")), Arc::new(Clash("none"))];
    let err = Engine::new(config).expect_err("duplicate module");
    assert!(err.message.contains("clash"), "{}", err.message);
}

#[test]
fn module_systems_run_after_core_systems_in_declared_order() {
    let mut h = with_modules(vec![Arc::new(Probe::default())]);
    let components = json!({
        "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
        "Velocity": {"linear": [60.0, 0.0, 0.0], "angular": [0.0, 0.0, 0.0]},
    });
    h.ok("entity.spawn", json!({ "components": components }));
    h.ok("sim.step", json!({"ticks": 2}));
    let seen = h.engine.world(WorldSel::play).unwrap().resource::<Seen>();
    // integrate_velocity (core) runs first, so the module sees x = 1, then 2.
    assert_eq!(seen, Some(&Seen(vec![1.0, 2.0])));
}

#[test]
fn play_state_is_created_on_play_and_dropped_on_stop_and_scene_open() {
    let probe = Arc::new(Probe::default());
    let (started, dropped) = (Arc::clone(&probe.started), Arc::clone(&probe.dropped));
    let mut h = with_modules(vec![probe]);
    assert_eq!(started.load(Ordering::SeqCst), 0);
    h.ok("sim.step", json!({"ticks": 1}));
    h.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(started.load(Ordering::SeqCst), 1, "one play session");
    h.ok("sim.stop", json!({}));
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    h.ok("sim.play", json!({"rate_hz": 30}));
    h.ok("sim.play", json!({"rate_hz": 120}));
    assert_eq!(
        started.load(Ordering::SeqCst),
        2,
        "a rate change keeps the session"
    );
    h.ok("scene.save", json!({}));
    h.ok("scene.open", json!({"path": "scenes/test.scene.ron"}));
    assert_eq!(dropped.load(Ordering::SeqCst), 2);
}

#[test]
fn module_method_reads_play_state() {
    let mut h = with_modules(vec![Arc::new(Probe::default())]);
    let err = h.err("probe.value", json!({}));
    assert_eq!(err.data.kind, "NotPlaying");
    h.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(h.ok("probe.value", json!({}))["value"], 41);
}

#[test]
fn start_play_can_prepare_the_play_world_but_not_the_edit_world() {
    let mut h = with_modules(vec![Arc::new(Probe::default())]);
    h.ok("sim.step", json!({"ticks": 1}));
    let play = h.engine.world(WorldSel::play).unwrap();
    assert_eq!(play.resource::<Prepared>(), Some(&Prepared(1)));
    let edit = h.engine.world(WorldSel::edit).unwrap();
    assert_eq!(edit.resource::<Prepared>(), None);
}

#[test]
fn play_world_mut_creates_a_paused_play_world() {
    let mut h = with_modules(vec![Arc::new(Probe::default())]);
    assert!(h.engine.world(WorldSel::play).is_err());
    let world = h.engine.play_world_mut().unwrap();
    assert_eq!(world.resource::<Prepared>(), Some(&Prepared(1)));
    assert_eq!(h.ok("sim.pause", json!({}))["state"], "paused");
}

/// Engine-lifetime state of the counter module.
#[derive(Debug, Default)]
struct Counter(u32);

/// Increments the counter module's engine state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
struct Bump;

impl Method for Bump {
    const NAME: &'static str = "counter.bump";
    const MUTATES: bool = false;
    type Params = ProbeParams;
    type Result = ProbeResult;

    fn call(engine: &mut Engine, _: &CallCtx, _: ProbeParams) -> Result<ProbeResult, ApiError> {
        let counter = engine
            .state_mut::<Counter>()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::Internal))?;
        counter.0 += 1;
        Ok(ProbeResult { value: counter.0 })
    }
}

#[derive(Debug)]
struct CounterModule;

impl EngineModule for CounterModule {
    fn name(&self) -> &'static str {
        "counter"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![MethodInfo::of::<Bump>()]
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(Counter::default()))
    }
}

#[test]
fn engine_state_lives_for_the_engine_and_survives_play_sessions() {
    let mut h = with_modules(vec![Arc::new(CounterModule)]);
    assert_eq!(h.ok("counter.bump", json!({}))["value"], 1);
    h.ok("sim.step", json!({"ticks": 1}));
    h.ok("sim.stop", json!({}));
    assert_eq!(h.ok("counter.bump", json!({}))["value"], 2);
    assert!(h.engine.state::<Counter>().is_some());
    assert!(h.engine.state::<Seen>().is_none());
}

/// Counts `after_sim` calls.
#[derive(Debug)]
struct SimWatcher(Arc<AtomicUsize>);

impl EngineModule for SimWatcher {
    fn name(&self) -> &'static str {
        "sim-watcher"
    }

    fn after_sim(&self, _: &mut Engine) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn modules_hear_about_each_simulation_advance() {
    let seen = Arc::new(AtomicUsize::new(0));
    let mut h = with_modules(vec![Arc::new(SimWatcher(seen.clone()))]).ready();
    h.ok("sim.play", json!({}));
    let start = std::time::Instant::now();
    h.engine.poll(start + std::time::Duration::from_millis(100));
    let after_play = seen.load(Ordering::SeqCst);
    assert!(after_play >= 1, "a tick advanced");
    h.engine.poll(start + std::time::Duration::from_millis(100));
    assert_eq!(seen.load(Ordering::SeqCst), after_play, "no tick, no call");
    h.ok("sim.pause", json!({}));
    h.engine.poll(start + std::time::Duration::from_millis(500));
    assert_eq!(seen.load(Ordering::SeqCst), after_play, "paused");
}

/// What a play session's module saw when it started.
#[derive(Debug, Clone, PartialEq)]
struct SawEngine {
    seed: u64,
    knows_health: bool,
}

/// A module that reads the engine when play starts.
#[derive(Debug)]
struct Seer;

impl EngineModule for Seer {
    fn name(&self) -> &'static str {
        "seer"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_component::<Health>(registry)
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        world.insert_resource(SawEngine {
            seed: engine.sim_seed(),
            knows_health: engine.registry().get_by_name("Health").is_some(),
        });
        Ok(PlaySetup::default())
    }
}

#[test]
fn start_play_in_sees_the_engine_registry_and_seed() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = Harness::with_config(dir, |c| {
        c.modules = vec![Arc::new(Seer)];
        c.sim_seed = 99;
    })
    .ready();
    h.ok("sim.step", json!({"ticks": 1}));
    let play = h.engine.world(WorldSel::play).unwrap();
    assert_eq!(
        play.resource::<SawEngine>(),
        Some(&SawEngine {
            seed: 99,
            knows_health: true
        })
    );
    assert!(h.engine.template_catalog().is_ok());
}

#[test]
fn commit_edits_as_records_its_actor_and_undo_as_reverts_it() {
    let mut h = Harness::new().ready();
    let id = h.spawn("A", 1.0);
    let hash = |h: &Harness| {
        h.engine
            .world(WorldSel::edit)
            .unwrap()
            .state_hash()
            .unwrap()
    };
    let before = hash(&h);
    let actor: concordia_command::Actor = "script:mod".parse().unwrap();
    let op = concordia_command::EditOp::RemoveComponent {
        id: id.parse().unwrap(),
        component: "Name".into(),
    };
    let txn = h
        .engine
        .commit_edits_as(actor.clone(), "script edit", vec![op])
        .unwrap()
        .expect("a transaction");
    let history = h.ok("txn.history", json!({"limit": 1}));
    assert_eq!(history["entries"][0]["actor"], "script:mod", "{history}");
    assert_eq!(history["entries"][0]["label"], "script edit");
    assert_eq!(
        h.engine
            .commit_edits_as(actor.clone(), "nothing", Vec::new())
            .unwrap(),
        None
    );

    h.engine.undo_as(actor.clone(), txn).unwrap();
    assert_eq!(hash(&h), before);
    let history = h.ok("txn.history", json!({"limit": 1}));
    assert_eq!(history["entries"][0]["actor"], "script:mod", "{history}");

    h.ok("txn.begin", json!({"label": "mine"}));
    let held = h.engine.commit_edits_as(
        actor,
        "blocked",
        vec![concordia_command::EditOp::Despawn {
            id: id.parse().unwrap(),
        }],
    );
    assert_eq!(held.unwrap_err().kind, ApiErrorKind::TxnConflict);
}

/// A module that reports what code it runs (2.8).
#[derive(Debug)]
struct Stamped(&'static str, &'static str);

impl EngineModule for Stamped {
    fn name(&self) -> &'static str {
        self.0
    }

    fn fingerprints(&self) -> Vec<concordia_api::Fingerprint> {
        vec![concordia_api::Fingerprint {
            module: self.0.to_owned(),
            name: format!("{}-code", self.0),
            kind: "test".into(),
            hash: self.1.to_owned(),
        }]
    }
}

#[test]
fn module_fingerprints_are_collected_in_module_order() {
    let h = with_modules(vec![
        Arc::new(Stamped("zeta", "01")),
        Arc::new(Probe::default()),
        Arc::new(Stamped("alpha", "02")),
    ]);
    let prints: Vec<(String, String)> = h
        .engine
        .fingerprints()
        .into_iter()
        .map(|f| (f.module, f.hash))
        .collect();
    assert_eq!(
        prints,
        [("zeta".into(), "01".into()), ("alpha".into(), "02".into())]
    );
}

#[test]
fn restart_play_discards_the_play_world_and_starts_at_tick_zero() {
    let mut h = Harness::new().ready();
    h.spawn("A", 1.0);
    h.ok("sim.step", json!({"ticks": 5}));
    let rate = concordia_core::time::TickRate::from_hz(30).unwrap();
    let world = h.engine.restart_play(Some(rate)).unwrap();
    let clock = *world.resource::<concordia_terra::SimClock>().unwrap();
    assert_eq!((clock.tick.0, clock.rate), (0, rate));
    let state = h.ok("sim.pause", json!({}));
    assert_eq!(state["state"], "paused");
}

/// Every stepping path runs the `after_sim` hooks once per call that advanced (M21 21.9: script
/// asset commands apply on replays and diagnostics stepping too), and none for zero ticks.
#[test]
fn every_stepping_path_runs_after_sim_once_per_advance() {
    let seen = Arc::new(AtomicUsize::new(0));
    let mut h = with_modules(vec![Arc::new(SimWatcher(seen.clone()))]).ready();
    h.ok("sim.step", json!({"ticks": 3}));
    assert_eq!(seen.load(Ordering::SeqCst), 1, "sim.step");
    h.engine.step_play(4).unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 2, "step_play");
    h.engine.step_play_observed(&mut |_, _| {}).unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 3, "step_play_observed");
    h.engine.run_play(2).unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 4, "run_play");
    h.engine.step_play(0).unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 4, "zero ticks advance nothing");
}

#[test]
fn step_play_returns_the_hash_sim_step_reports() {
    let mut a = Harness::new().ready();
    a.spawn("A", 1.0);
    let mut b = Harness::new().ready();
    b.spawn("A", 1.0);
    let reported = a.ok("sim.step", json!({"ticks": 7}))["world_hash"].clone();
    let stepped = b.engine.step_play(7).unwrap();
    assert_eq!(json!(stepped.to_string()), reported);
    assert_eq!(
        b.engine
            .world(WorldSel::play)
            .unwrap()
            .state_hash()
            .unwrap(),
        stepped
    );
}

#[test]
fn project_file_accepts_inside_paths_with_the_extension_only() {
    let h = Harness::new().ready();
    let ok = h
        .engine
        .project_file("tests/replays/a.replay.ron", ".replay.ron")
        .unwrap();
    assert!(ok.starts_with(h.engine.project()), "{ok:?}");
    for bad in ["../a.replay.ron", "/tmp/a.replay.ron", "tests/a.scene.ron"] {
        let err = h.engine.project_file(bad, ".replay.ron").unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{bad}");
        assert!(err.message.contains(".replay.ron"), "{bad}: {err:?}");
    }
}

/// Counts its polls; asks to be polled every 10 ms.
#[derive(Debug, Default)]
struct Poller {
    polls: Arc<AtomicUsize>,
}

impl EngineModule for Poller {
    fn name(&self) -> &'static str {
        "poller"
    }

    fn poll(&self, _engine: &mut Engine) {
        self.polls.fetch_add(1, Ordering::SeqCst);
    }

    fn poll_interval(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_millis(10))
    }
}

#[test]
fn an_idle_engine_polls_modules_at_their_interval() {
    let dir = tempfile::tempdir().unwrap();
    let polls = Arc::new(AtomicUsize::new(0));
    let mut config = concordia_api::EngineConfig::new(dir.path());
    config.modules = vec![Arc::new(Poller {
        polls: Arc::clone(&polls),
    })];
    // No request, no play: only the module's interval wakes the engine thread.
    let (handle, thread) = Engine::new(config).unwrap().spawn_with_thread();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let seen = polls.load(Ordering::SeqCst);
    assert!(
        seen >= 5,
        "polled {seen} times in 300 ms at a 10 ms interval"
    );
    drop(handle);
    assert!(concordia_api::join_engine(
        thread,
        std::time::Duration::from_secs(5)
    ));
}

/// Serves the given resources (M12 R6).
#[derive(Debug)]
struct Serving(&'static str, Vec<(&'static str, &'static str)>);

impl EngineModule for Serving {
    fn name(&self) -> &'static str {
        self.0
    }

    fn resources(&self) -> Vec<concordia_api::ModuleResource> {
        self.1
            .iter()
            .map(|&(uri, mime)| {
                concordia_api::ModuleResource::new(uri, "probe", "A probe.", mime, move |e| {
                    Ok(format!("{uri} from {}", e.project().display()))
                })
            })
            .collect()
    }
}

#[test]
fn module_resources_are_read_by_uri_and_checked_at_start() {
    let serving = |name, list| Arc::new(Serving(name, list)) as Arc<dyn EngineModule>;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().display().to_string();
    let module = serving("probe", vec![("concordia://probe/a", "text/plain")]);
    let mut h = Harness::with_config(dir, |c| c.modules = vec![module]).ready();
    let read = h.ok("resource.read", json!({"uri": "concordia://probe/a"}));
    assert_eq!(read["mime_type"], "text/plain");
    assert_eq!(read["text"], format!("concordia://probe/a from {root}"));
    let missing = h.err("resource.read", json!({"uri": "concordia://probe/b"}));
    assert_eq!(missing.kind, ApiErrorKind::InvalidParams);
    assert_eq!(missing.data.pointer.as_deref(), Some("/uri"));
    assert_eq!(
        missing.data.suggestions.first().map(String::as_str),
        Some("did you mean concordia://probe/a?")
    );
    assert!(
        !h.engine
            .methods()
            .get("resource.read")
            .unwrap()
            .is_agent_tool(),
        "MCP reads resources itself; resource.read is no tool"
    );

    for (label, modules) in [
        (
            "outside concordia://",
            vec![serving("p", vec![("file:///etc/passwd", "text/plain")])],
        ),
        (
            "no path",
            vec![serving("p", vec![("concordia://", "text/plain")])],
        ),
        (
            "no MIME type",
            vec![serving("p", vec![("concordia://p/x", " ")])],
        ),
        (
            "served twice",
            vec![
                serving("p", vec![("concordia://p/x", "text/plain")]),
                serving("q", vec![("concordia://p/x", "text/plain")]),
            ],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut config = common::config(&dir);
        config.modules = modules;
        assert!(Engine::new(config).is_err(), "{label} is refused");
    }
}

/// `Engine::insert_state` keeps engine-lifetime state beside the modules' own (M21 21.8: the last
/// play session's leak report), replacing an earlier value of the same type.
#[test]
fn inserted_state_replaces_its_type_and_leaves_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::new(concordia_api::EngineConfig::new(dir.path())).unwrap();
    assert!(engine.state::<Seen>().is_none());
    engine.insert_state(Seen(vec![1.0]));
    engine.insert_state(Health(3));
    engine.insert_state(Seen(vec![2.0]));
    assert_eq!(engine.state::<Seen>().map(|s| s.0.clone()), Some(vec![2.0]));
    assert_eq!(engine.state::<Health>().map(|h| h.0), Some(3));
}
