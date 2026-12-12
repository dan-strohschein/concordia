//! `script.signal` (M21 21.32): the Engine API raises a script signal into the play world, on an
//! entity or a subsystem, delivered the next tick; and `entity.spawn` fills a script component's
//! missing fields from its declared defaults.

use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig};
use concordia_core::id::SessionId;
use concordia_reflect::Reflect;
use concordia_script_guest::{
    Module, ModuleDesc, Phase, RunCtx, SubsystemDesc, describe_type, processor,
};
use concordia_scripting::{ScriptsConfig, ScriptsModule};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The score (a game-instance subsystem).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "sig.Score", default)]
struct Score {
    points: i32,
    raised: u32,
}

/// A counter on ordinary entities.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "sig.Counter", default)]
struct Counter {
    hits: u32,
    step: u32,
}

impl Default for Counter {
    fn default() -> Self {
        Self { hits: 0, step: 3 }
    }
}

/// Adds points (the default is 5).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "sig.AddPoints", default)]
struct AddPoints {
    amount: i32,
    bonus: i32,
}

impl Default for AddPoints {
    fn default() -> Self {
        Self {
            amount: 5,
            bonus: 0,
        }
    }
}

/// Adds every delivered `AddPoints` (wherever it was raised) to the score, and counts hits on
/// counters.
struct Points;

impl Module for Points {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "sig".into(),
            version: 1,
            components: vec![describe_type::<Score>(), describe_type::<Counter>()],
            signals: vec![describe_type::<AddPoints>()],
            subsystems: vec![SubsystemDesc::game_instance::<Score>()],
            processors: vec![
                processor("sig.score", Phase::PrePhysics)
                    .writes_subsystem::<Score>()
                    .receives::<AddPoints>()
                    .build(),
                processor("sig.count", Phase::PostPhysics)
                    .writes::<Counter>()
                    .receives::<AddPoints>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let signals = ctx.signals::<AddPoints>()?;
        match processor {
            "sig.score" => {
                let mut score = ctx.subsystem::<Score>()?;
                for (_, s) in &signals {
                    score.points += s.amount + s.bonus;
                    score.raised += 1;
                }
                ctx.set_subsystem(&score)
            }
            _ => {
                let mut counters = ctx.read::<Counter>()?;
                for (row, id) in ctx.ids().to_vec().into_iter().enumerate() {
                    let hits = signals.iter().filter(|(t, _)| *t == id).count() as u32;
                    counters[row].hits += hits * counters[row].step;
                }
                ctx.write(&counters)
            }
        }
    }
}

struct Project {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = ScriptsConfig::for_project(dir.path(), 11);
        let module = ScriptsModule::new(config).link::<Points>();
        let mut engine_config = EngineConfig::new(dir.path());
        engine_config.deterministic_ids = Some(7);
        engine_config.threads = NonZeroUsize::new(1).unwrap();
        engine_config.journal.sync = false;
        engine_config.txn_timeout = Duration::from_secs(120);
        engine_config.sim_seed = 11;
        engine_config.modules = vec![Arc::new(module)];
        let mut engine = Engine::new(engine_config).unwrap();
        let session = engine.open_session();
        let mut p = Self {
            _dir: dir,
            engine,
            session,
        };
        p.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        p.ok(
            "scene.new",
            json!({"path": "scenes/test.scene.ron", "name": "Test"}),
        );
        p
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn err(&mut self, params: Value) -> ApiError {
        self.call("script.signal", params.clone())
            .expect_err(&params.to_string())
    }

    fn get(&mut self, id: &str, component: &str) -> Value {
        self.ok(
            "component.get",
            json!({"entity": id, "component": component, "world": "play"}),
        )["value"]
            .clone()
    }

    fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({"ticks": ticks}));
    }

    fn score_id(&self) -> String {
        concordia_script::subsystem_id("sig.Score")
            .unwrap()
            .to_string()
    }
}

#[test]
fn a_signal_raised_on_a_subsystem_reaches_its_processor_next_tick_with_defaults() {
    let mut p = Project::new();
    p.step(1);
    let score = p.score_id();
    assert_eq!(
        p.get(&score, "sig.Score"),
        json!({"points": 0, "raised": 0})
    );
    let raised = p.ok(
        "script.signal",
        json!({"signal": "sig.AddPoints", "subsystem": "sig.Score", "value": {"bonus": 2}}),
    );
    assert_eq!(raised["target"], json!(score));
    assert_eq!(raised["deliver_tick"], json!(2));
    assert_eq!(
        p.get(&score, "sig.Score")["points"],
        json!(0),
        "not before the next tick"
    );
    p.step(1);
    assert_eq!(
        p.get(&score, "sig.Score"),
        json!({"points": 7, "raised": 1})
    );
    p.ok(
        "script.signal",
        json!({"signal": "sig.AddPoints", "subsystem": "sig.Score"}),
    );
    p.step(1);
    assert_eq!(
        p.get(&score, "sig.Score"),
        json!({"points": 12, "raised": 2})
    );
}

#[test]
fn a_signal_raised_on_an_entity_reaches_it() {
    let mut p = Project::new();
    let id = p.ok(
        "entity.spawn",
        json!({"components": {"sig.Counter": {"hits": 0}}}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    p.step(1);
    assert_eq!(p.get(&id, "sig.Counter"), json!({"hits": 0, "step": 3}));
    let raised = p.ok(
        "script.signal",
        json!({"signal": "sig.AddPoints", "target": id, "value": {"amount": 1}}),
    );
    assert_eq!(raised["target"], json!(id));
    p.step(1);
    assert_eq!(p.get(&id, "sig.Counter")["hits"], json!(3));
    let score = p.score_id();
    assert_eq!(
        p.get(&score, "sig.Score"),
        json!({"points": 1, "raised": 1})
    );
}

#[test]
fn entity_spawn_fills_a_script_components_missing_fields_from_its_defaults() {
    let mut p = Project::new();
    let id = p.ok("entity.spawn", json!({"components": {"sig.Counter": {}}}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let got = p.ok(
        "component.get",
        json!({"entity": id, "component": "sig.Counter"}),
    )["value"]
        .clone();
    assert_eq!(got, json!({"hits": 0, "step": 3}));
}

#[test]
fn bad_signal_calls_are_refused_with_a_pointer() {
    let mut p = Project::new();
    let none = p.err(json!({"signal": "sig.AddPoints", "subsystem": "sig.Score"}));
    assert_eq!(none.kind, ApiErrorKind::NotPlaying, "{none:?}");
    p.step(1);
    let score = p.score_id();
    let cases = [
        (
            json!({"signal": "sig.Counter", "subsystem": "sig.Score"}),
            "/signal",
            "not a signal",
        ),
        (
            json!({"signal": "sig.Nope", "subsystem": "sig.Score"}),
            "/signal",
            "not a registered type",
        ),
        (
            json!({"signal": "sig.AddPoints", "subsystem": "sig.Score", "target": score}),
            "/subsystem",
            "not both",
        ),
        (json!({"signal": "sig.AddPoints"}), "", "give target"),
        (
            json!({"signal": "sig.AddPoints", "subsystem": "sig.Counter"}),
            "/subsystem",
            "not a subsystem",
        ),
        (
            json!({"signal": "sig.AddPoints", "subsystem": "sig.Score", "value": {"amount": "x"}}),
            "/value",
            "sig.AddPoints",
        ),
        (
            json!({"signal": "sig.AddPoints", "target": "00000000-0000-7000-8000-000000000001"}),
            "/target",
            "no entity",
        ),
    ];
    for (params, pointer, needle) in cases {
        let e = p.err(params.clone());
        assert_eq!(
            e.kind,
            if pointer == "/target" {
                ApiErrorKind::EntityNotFound
            } else {
                ApiErrorKind::InvalidParams
            },
            "{params}: {e:?}"
        );
        assert!(e.message.contains(needle), "{params}: {e:?}");
        if !pointer.is_empty() {
            assert_eq!(e.data.pointer.as_deref(), Some(pointer), "{params}: {e:?}");
        }
    }
}
