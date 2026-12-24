//! Scripts' end of play (M21 21.111, ADR-0546; Unreal's `AActor::EndPlay`): an `EndPlay`
//! processor runs once as play stops, never per tick, and its releases apply before the leak
//! report; what a script never releases is reported with the processor that made it.

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_core::transient::TransientId;
use concordia_reflect::Reflect;
use concordia_script_guest::{
    MeshBuilder, Module, ModuleDesc, Phase, RunCtx, SubsystemDesc, describe_type, processor,
};
use concordia_scripting::{ScriptsConfig, ScriptsModule};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The level's built mesh and how often the end-play processor ran.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ep.Built", default)]
struct Built {
    mesh: String,
    ends: u32,
}

/// Builds a mesh on the first tick; with `END`, releases it at end of play.
struct Level<const END: bool>;

impl<const END: bool> Module for Level<END> {
    fn describe() -> ModuleDesc {
        let mut processors = vec![
            processor("ep.build", Phase::PostPhysics)
                .writes_subsystem::<Built>()
                .build(),
        ];
        if END {
            processors.push(
                processor("ep.end", Phase::EndPlay)
                    .writes_subsystem::<Built>()
                    .build(),
            );
        }
        ModuleDesc {
            name: "ep".into(),
            version: 1,
            components: vec![describe_type::<Built>()],
            subsystems: vec![SubsystemDesc::world::<Built>()],
            processors,
            ..ModuleDesc::default()
        }
    }

    fn run(processor: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        let mut built = ctx.subsystem::<Built>()?;
        match processor {
            "ep.end" => {
                built.ends += 1;
                let mesh: TransientId = built.mesh.parse().map_err(|e| format!("{e}"))?;
                ctx.release(mesh)?;
            }
            _ if built.mesh.is_empty() => {
                let mut b = MeshBuilder::new();
                for p in [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
                    b.add_vertex(p);
                }
                built.mesh = b.commit(ctx)?.to_string();
            }
            _ => {}
        }
        ctx.set_subsystem(&built)
    }
}

struct Project {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Project {
    fn new<M: Module>() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let scripts = ScriptsModule::new(ScriptsConfig::for_project(dir.path(), 11)).link::<M>();
        let mut config = EngineConfig::new(dir.path());
        config.threads = NonZeroUsize::MIN;
        config.journal.sync = false;
        config.modules = vec![Arc::new(AssetsModule::new(dir.path())), Arc::new(scripts)];
        let mut engine = Engine::new(config).unwrap();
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
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
        );
        p
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    /// Plays three ticks, then stops; returns the leak report.
    fn play_and_stop(&mut self) -> Vec<Value> {
        self.ok("sim.step", json!({"ticks": 3}));
        let live = self.ok("asset.transient_list", json!({}))["assets"].clone();
        assert_eq!(
            live.as_array().unwrap().len(),
            1,
            "the level's mesh: {live}"
        );
        self.ok("sim.stop", json!({}));
        self.ok("asset.transient_list", json!({}))["leaked"]
            .as_array()
            .unwrap()
            .clone()
    }
}

#[test]
fn a_mesh_made_at_build_and_released_at_end_of_play_leaks_nothing() {
    let mut p = Project::new::<Level<true>>();
    assert_eq!(p.play_and_stop(), Vec::<Value>::new());
}

#[test]
fn an_unreleased_mesh_is_reported_with_the_processor_that_made_it() {
    let mut p = Project::new::<Level<false>>();
    let leaked = p.play_and_stop();
    assert_eq!(leaked.len(), 1, "{leaked:?}");
    assert_eq!(leaked[0]["made_by"], "ep.build");
    assert_eq!(leaked[0]["created_by"], "script:ep");
    assert!(
        leaked[0]["reference"]
            .as_str()
            .unwrap()
            .starts_with("transient:mesh/")
    );
}

#[test]
fn end_play_runs_once_at_stop_and_never_per_tick() {
    let mut p = Project::new::<Level<true>>();
    p.ok("sim.step", json!({"ticks": 5}));
    let id = concordia_script::subsystem_id("ep.Built")
        .unwrap()
        .to_string();
    let built = p.ok(
        "component.get",
        json!({"entity": id, "component": "ep.Built", "world": "play"}),
    )["value"]
        .clone();
    assert_eq!(built["ends"], 0, "no end-play run while playing: {built}");
    p.ok("sim.stop", json!({}));
    let leaked = p.ok("asset.transient_list", json!({}))["leaked"].clone();
    assert_eq!(leaked, json!([]));
}
