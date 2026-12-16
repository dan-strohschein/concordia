//! Level travel and streaming (M21 21.35, ADR-0450): a script travels to another scene (Unreal's
//! `OpenLevel`), game-instance subsystems keep their values while world ones start again, the new
//! level reads its travel options, `level.open` travels and reloads from the Engine API, scenes
//! stream in and out, and every run is the same at 1 and 8 threads.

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

const A: &str = "scenes/a.scene.ron";
const B: &str = "scenes/b.scene.ron";
const C: &str = "scenes/c.scene.ron";

/// Lives as long as the game (a game-instance subsystem): counts every tick of the session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "lvl.Progress", default)]
struct Progress {
    coins: u32,
    first_ticks: u32,
    saw_loading: bool,
}

/// Lives with one level (a world subsystem): counts the level's ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "lvl.Stage", default)]
struct Stage {
    ticks: u32,
    hard: bool,
    lives: i64,
}

/// Counts ticks into both subsystems and, on level A's third tick, travels to B with options.
struct Travel;

impl Module for Travel {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "lvl".into(),
            version: 1,
            components: vec![describe_type::<Progress>(), describe_type::<Stage>()],
            subsystems: vec![
                SubsystemDesc::game_instance::<Progress>(),
                SubsystemDesc::world::<Stage>(),
            ],
            processors: vec![
                processor("lvl.count", Phase::PrePhysics)
                    .writes_subsystem::<Progress>()
                    .writes_subsystem::<Stage>()
                    .build(),
                processor("lvl.watch", Phase::FrameEnd)
                    .writes_subsystem::<Progress>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let level = ctx.level().ok_or("no level")?;
        let mut progress = ctx.subsystem::<Progress>()?;
        if processor == "lvl.watch" {
            progress.saw_loading |= level.loading.as_deref() == Some(B);
            return ctx.set_subsystem(&progress);
        }
        let mut stage = ctx.subsystem::<Stage>()?;
        progress.coins += 1;
        if level.is_first_tick(ctx.tick()) {
            progress.first_ticks += 1;
        }
        stage.ticks += 1;
        stage.hard = level.option("difficulty") == Some("hard");
        stage.lives = level.int_option("lives", 1);
        if level.scene == A && stage.ticks == 3 {
            ctx.open_level(B, "?difficulty=hard?lives=3")?;
        }
        ctx.set_subsystem(&progress)?;
        ctx.set_subsystem(&stage)
    }
}

/// A world subsystem that counts ticks; streams C in on the second and out on the fifth.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "strm.Clock", default)]
struct Clock {
    ticks: u32,
    streamed: u32,
}

struct Streamer;

impl Module for Streamer {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "strm".into(),
            version: 1,
            components: vec![describe_type::<Clock>()],
            subsystems: vec![SubsystemDesc::world::<Clock>()],
            processors: vec![
                processor("strm.drive", Phase::PrePhysics)
                    .writes_subsystem::<Clock>()
                    .build(),
            ],
            ..ModuleDesc::default()
        }
    }

    fn run(_: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let level = ctx.level().ok_or("no level")?;
        let mut clock = ctx.subsystem::<Clock>()?;
        clock.ticks += 1;
        clock.streamed = level.streamed.len() as u32;
        match clock.ticks {
            2 => ctx.load_stream_level(C)?,
            5 => ctx.unload_stream_level(C)?,
            _ => {}
        }
        ctx.set_subsystem(&clock)
    }
}

struct Project {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    /// The entity scene B holds, and the one scene C holds.
    in_b: String,
    in_c: String,
    in_a: String,
}

impl Project {
    fn new(threads: usize, link: impl FnOnce(ScriptsModule) -> ScriptsModule) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = ScriptsConfig::for_project(dir.path(), 11);
        let module = link(ScriptsModule::new(config));
        let mut engine_config = EngineConfig::new(dir.path());
        engine_config.deterministic_ids = Some(7);
        engine_config.threads = NonZeroUsize::new(threads).unwrap();
        engine_config.journal.sync = false;
        engine_config.txn_timeout = Duration::from_secs(120);
        engine_config.sim_seed = 11;
        engine_config.modules = vec![Arc::new(module)];
        let mut engine = Engine::new(engine_config).unwrap();
        let session = engine.open_session();
        let mut p = Self {
            _dir: dir,
            session,
            engine,
            in_b: String::new(),
            in_c: String::new(),
            in_a: String::new(),
        };
        p.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        p.in_c = p.saved_scene(C, "Rock");
        p.in_b = p.saved_scene(B, "Castle");
        p.ok("scene.new", json!({"path": A, "name": "A"}));
        p.in_a = p.spawn("Meadow");
        p
    }

    /// Writes scene `path` holding one named entity; returns its id.
    fn saved_scene(&mut self, path: &str, name: &str) -> String {
        self.ok(
            "scene.new",
            json!({"path": path, "name": name, "discard": true}),
        );
        let id = self.spawn(name);
        self.ok("scene.save", json!({}));
        id
    }

    fn spawn(&mut self, name: &str) -> String {
        self.ok("entity.spawn", json!({"components": {"Name": name}}))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn step(&mut self, ticks: u32) -> String {
        self.ok("sim.step", json!({"ticks": ticks}))["world_hash"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn subsystem(&mut self, name: &str) -> Value {
        let id = concordia_script::subsystem_id(name).unwrap().to_string();
        self.ok(
            "component.get",
            json!({"entity": id, "component": name, "world": "play"}),
        )["value"]
            .clone()
    }

    fn in_play(&mut self, id: &str) -> bool {
        self.call(
            "component.get",
            json!({"entity": id, "component": "Name", "world": "play"}),
        )
        .is_ok()
    }

    fn level(&self) -> concordia_terra::Level {
        self.engine.level().unwrap().clone()
    }
}

#[test]
fn a_script_travel_keeps_game_instance_subsystems_and_resets_world_ones() {
    let mut p = Project::new(1, |m| m.link::<Travel>());
    p.step(3);
    assert_eq!(p.level().scene, A);
    assert_eq!(
        p.level().travel.map(|t| t.scene),
        Some(B.to_owned()),
        "asked for, made before the next tick"
    );
    assert_eq!(
        p.subsystem("lvl.Progress")["saw_loading"],
        true,
        "a later phase sees the pending travel (a loading screen's cue)"
    );
    p.step(2);
    let level = p.level();
    assert_eq!(
        (level.scene.as_str(), level.travels, level.entered_tick),
        (B, 1, 3)
    );
    assert_eq!(level.options, "?difficulty=hard?lives=3");
    assert_eq!(
        p.subsystem("lvl.Progress"),
        json!({"coins": 5, "first_ticks": 2, "saw_loading": true}),
        "the game-instance subsystem kept counting across the travel"
    );
    assert_eq!(
        p.subsystem("lvl.Stage"),
        json!({"ticks": 2, "hard": true, "lives": 3}),
        "the world subsystem started again and read the travel options"
    );
    let (in_a, in_b) = (p.in_a.clone(), p.in_b.clone());
    assert!(!p.in_play(&in_a), "level A's entities are gone");
    assert!(p.in_play(&in_b), "level B's are loaded");
    assert_eq!(
        p.ok("sim.step", json!({"ticks": 1}))["tick"],
        6,
        "the session's tick count runs on"
    );
    let scene = p.ok("scene.info", json!({}));
    assert_eq!(scene["path"], A, "the open scene never changes: {scene}");
}

/// Every tick's world hash over a travel, at `threads`.
fn hashes(threads: usize) -> Vec<String> {
    let mut p = Project::new(threads, |m| m.link::<Travel>());
    (0..8).map(|_| p.step(1)).collect()
}

#[test]
fn travel_is_deterministic_at_1_and_8_threads() {
    let one = hashes(1);
    assert_eq!(one, hashes(8));
    assert_eq!(one, hashes(1), "and run to run");
    assert_ne!(one[2], one[3], "the level changed between ticks 3 and 4");
}

#[test]
fn level_open_travels_reloads_and_refuses_bad_scenes() {
    let mut p = Project::new(1, |m| m.link::<Travel>());
    let err = p
        .call("level.open", json!({"scene": B}))
        .expect_err("no play world");
    assert_eq!(err.kind, ApiErrorKind::NotPlaying, "{err:?}");
    p.step(1);
    let opened = p.ok("level.open", json!({"scene": B, "options": "?lives=9"}));
    assert_eq!(
        opened,
        json!({"scene": B, "options": "?lives=9", "travels": 1, "tick": 1})
    );
    p.step(1);
    assert_eq!(p.subsystem("lvl.Stage")["lives"], 9);
    assert_eq!(p.subsystem("lvl.Progress")["coins"], 2);
    let reloaded = p.ok("level.open", json!({}));
    assert_eq!(reloaded["scene"], B, "an empty scene reloads: {reloaded}");
    assert_eq!(reloaded["travels"], 2);
    p.step(1);
    assert_eq!(
        p.subsystem("lvl.Stage")["ticks"],
        1,
        "the reload reset the world subsystem"
    );
    assert_eq!(p.subsystem("lvl.Progress")["coins"], 3);
    for (params, kind) in [
        (
            json!({"scene": "../out.scene.ron"}),
            ApiErrorKind::InvalidParams,
        ),
        (
            json!({"scene": "scenes/b.ron"}),
            ApiErrorKind::InvalidParams,
        ),
        (
            json!({"scene": "scenes/missing.scene.ron"}),
            ApiErrorKind::SceneIo,
        ),
        (
            json!({"scene": B, "options": "x".repeat(5000)}),
            ApiErrorKind::InvalidParams,
        ),
    ] {
        let err = p.call("level.open", params.clone()).expect_err("refused");
        assert_eq!(err.kind, kind, "{params}: {err:?}");
    }
    assert_eq!(p.level().travels, 2, "a refused travel changes nothing");
    p.step(1);
    assert_eq!(p.subsystem("lvl.Progress")["coins"], 4);
    p.ok("level.open", json!({"scene": A}));
    let in_a = p.in_a.clone();
    assert!(
        p.in_play(&in_a),
        "travelling to the open scene starts from the edit world"
    );
}

#[test]
fn a_script_streams_a_scene_in_and_out() {
    let mut p = Project::new(1, |m| m.link::<Streamer>());
    let (in_a, in_c) = (p.in_a.clone(), p.in_c.clone());
    p.step(2);
    assert!(!p.in_play(&in_c), "loads before the next tick");
    p.step(1);
    assert!(p.in_play(&in_c), "streamed in beside the persistent level");
    assert!(p.in_play(&in_a));
    assert_eq!(p.level().streamed_scenes(), [C]);
    assert_eq!(p.subsystem("strm.Clock")["streamed"], 1, "scripts see it");
    p.step(3);
    assert!(!p.in_play(&in_c), "streamed out after the fifth tick");
    assert!(p.in_play(&in_a), "the persistent level stays");
    assert!(p.level().streamed.is_empty());
    assert_eq!(
        p.subsystem("strm.Clock")["ticks"],
        6,
        "streaming never resets world subsystems"
    );
}

#[test]
fn streaming_is_deterministic_at_1_and_8_threads() {
    let run = |threads| {
        let mut p = Project::new(threads, |m| m.link::<Streamer>());
        (0..7).map(|_| p.step(1)).collect::<Vec<_>>()
    };
    assert_eq!(run(1), run(8));
}
