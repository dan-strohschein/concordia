//! M11 11.5 (ADR-0242): effects are presentation. Gameplay and scripts start, burst and
//! parameterize them through `VfxEffect` and `VfxBurst`, and neither the world hash nor a replay's
//! checkpoints change whether the `vfx` module runs or not. Headless, no GPU.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule, WorldSel};
use concordia_core::id::{EntityId, SessionId};
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_script_guest::{Module, ModuleDesc, Phase, RunCtx, describe_type, processor};
use concordia_scripting::{ScriptsConfig, ScriptsModule};
use concordia_sparx::engine::{PendingBurst, VfxModule, VfxRuntime, VfxSettings};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

/// Every `every` ticks, burst `count` particles from `emitter` and set the `intensity`
/// parameter to the tick; every 30th tick after 0, toggle `playing`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "vfxg.Pulse", default)]
pub struct Pulse {
    /// Ticks between bursts.
    pub every: u32,
    /// The emitter.
    pub emitter: String,
    /// Particles per burst.
    pub count: u32,
}

/// The engine's `VfxBurst`, mirrored field for field (ADR-0062: resolved by name).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "VfxBurst", default)]
pub struct VfxBurst {
    /// The emitter.
    pub emitter: String,
    /// Particles to spawn.
    pub count: u32,
}

/// The engine's `Value`, mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Value")]
pub enum Lit {
    /// A number.
    F32(f32),
    /// Two numbers.
    Float2([f32; 2]),
    /// Three numbers.
    Float3([f32; 3]),
    /// Four numbers.
    Float4([f32; 4]),
    /// An unsigned integer.
    U32(u32),
    /// A signed integer.
    I32(i32),
}

/// The engine's `ParamValue`, mirrored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ParamValue")]
pub enum ParamValue {
    /// A literal.
    Lit(Lit),
    /// An effect parameter.
    Param {
        /// Its name.
        name: String,
        /// A factor.
        scale: f32,
    },
    /// A curve asset.
    Curve(String),
    /// A texture asset.
    Texture(String),
    /// A random value.
    Random {
        /// Lower end.
        min: Lit,
        /// Upper end.
        max: Lit,
    },
}

/// The engine's `EffectCull`, mirrored.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "EffectCull")]
pub enum EffectCull {
    /// Keep simulating.
    #[default]
    Simulate,
    /// Pause while hidden.
    PauseWhenHidden,
}

/// The engine's `VfxEffect`, mirrored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "VfxEffect")]
pub struct VfxEffect {
    /// The effect asset.
    pub effect: String,
    /// Spawning.
    pub playing: bool,
    /// Parameter overrides.
    pub params: BTreeMap<String, ParamValue>,
    /// A fixed seed.
    pub seed: Option<u64>,
    /// Off-screen behaviour.
    pub cull: EffectCull,
}

/// A gameplay module driving effects by name only: no WIT change.
pub struct VfxGuest;

impl Module for VfxGuest {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "vfxg".into(),
            version: 1,
            types: Vec::new(),
            components: vec![describe_type::<Pulse>()],
            signals: Vec::new(),
            traits: Vec::new(),
            processors: vec![
                processor("vfxg.pulse", Phase::PostPhysics)
                    .reads::<Pulse>()
                    .writes::<VfxEffect>()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        match name {
            "vfxg.pulse" => pulse(ctx),
            other => Err(format!("unknown processor {other}")),
        }
    }
}

fn pulse(ctx: &mut RunCtx<'_>) -> Result<(), String> {
    let tick = ctx.tick();
    let ids = ctx.ids().to_vec();
    let pulses: Vec<Pulse> = ctx.read()?;
    let mut effects: Vec<VfxEffect> = ctx.read()?;
    for ((id, pulse), effect) in ids.into_iter().zip(pulses).zip(&mut effects) {
        if pulse.every > 0 && tick % u64::from(pulse.every) == 0 {
            let burst = VfxBurst {
                emitter: pulse.emitter.clone(),
                count: pulse.count,
            };
            ctx.signal(id, &burst)?;
            effect
                .params
                .insert("intensity".into(), ParamValue::Lit(Lit::F32(tick as f32)));
        }
        if tick > 0 && tick % 30 == 0 {
            effect.playing = !effect.playing;
        }
    }
    ctx.write(&effects)
}

/// The vfx types without the module's play setup: the scene loads, nothing simulates effects.
#[derive(Debug)]
struct VfxTypesOnly;

impl EngineModule for VfxTypesOnly {
    fn name(&self) -> &'static str {
        "vfx"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        concordia_sparx::engine::register_types(registry)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Vfx {
    Running,
    TypesOnly,
}

const SCENE: &str = "scenes/effects.scene.ron";
const EFFECTS: usize = 3;

struct Game {
    engine: Engine,
    session: SessionId,
    ids: Vec<String>,
}

impl Game {
    /// An engine on `dir` with `vfx`, replay and the linked guest; the scene saved there
    /// first if it doesn't exist.
    fn new(dir: &Path, vfx: Vfx, threads: usize) -> Self {
        let vfx: Arc<dyn EngineModule> = match vfx {
            Vfx::Running => Arc::new(VfxModule::new(VfxSettings::default())),
            Vfx::TypesOnly => Arc::new(VfxTypesOnly),
        };
        let scripts = ScriptsModule::new(ScriptsConfig::for_project(dir, 11)).link::<VfxGuest>();
        let mut config = EngineConfig::new(dir);
        config.deterministic_ids = Some(5);
        config.threads = NonZeroUsize::new(threads).unwrap();
        config.journal.sync = false;
        config.sim_seed = 11;
        config.modules = vec![
            vfx,
            Arc::new(concordia_replay::ReplayModule::new()),
            Arc::new(scripts),
        ];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut game = Self {
            engine,
            session,
            ids: Vec::new(),
        };
        game.ok(
            "session.open",
            json!({"client": "vfx-test", "actor": "agent:qa"}),
        );
        if dir.join(SCENE).exists() {
            game.ok("scene.open", json!({"path": SCENE}));
        } else {
            game.ok("scene.new", json!({"path": SCENE, "name": "Effects"}));
            for i in 0..EFFECTS {
                game.ok(
                    "entity.spawn",
                    json!({"components": {
                        "Transform": {"translation": [i as f32, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                        "VfxEffect": {"effect": "builtin:vfx/puff"},
                        "vfxg.Pulse": {"every": 7 + i as u32, "emitter": "puff", "count": 4 + i as u32},
                    }}),
                );
            }
            game.ok("scene.save", json!({}));
        }
        let rows = game.ok(
            "query.run",
            json!({"with": ["VfxEffect"], "select": ["VfxEffect"], "world": "edit"}),
        );
        game.ids = rows["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect();
        game.ids.sort();
        assert_eq!(game.ids.len(), EFFECTS);
        game
    }

    fn ok(&mut self, method: &str, params: Json) -> Json {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn step(&mut self, ticks: u32) -> String {
        self.ok("sim.step", json!({"ticks": ticks}))["world_hash"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn play(&mut self, n: usize, component: &str) -> Json {
        let id = self.ids[n].clone();
        self.ok(
            "component.get",
            json!({"entity": id, "component": component, "world": "play"}),
        )["value"]
            .clone()
    }

    fn runtime(&self, n: usize) -> Option<VfxRuntime> {
        let id: EntityId = self.ids[n].parse().unwrap();
        let world = self.engine.world(WorldSel::play).unwrap();
        world.get::<VfxRuntime>(id).cloned()
    }
}

#[test]
fn vfx_effects_script_module_can_burst_and_set_params() {
    let dir = tempfile::tempdir().unwrap();
    let mut game = Game::new(dir.path(), Vfx::Running, 2);
    game.step(1);
    assert_eq!(
        game.play(0, "VfxEffect")["params"]["intensity"],
        json!({"Lit": {"F32": 0.0}}),
        "the script set a parameter by component name"
    );
    assert!(
        game.runtime(0).unwrap().bursts.is_empty(),
        "raised on tick 0, not yet delivered"
    );
    game.step(1);
    for n in 0..EFFECTS {
        assert_eq!(
            game.runtime(n).unwrap().bursts,
            vec![PendingBurst {
                emitter: "puff".into(),
                count: 4 + n as u32,
                step: 2,
            }],
            "effect {n}: the script's burst, on the next tick"
        );
    }
    game.step(29);
    assert_eq!(
        game.play(0, "VfxEffect")["playing"],
        json!(false),
        "stopped"
    );
    game.step(30);
    assert_eq!(game.play(0, "VfxEffect")["playing"], json!(true));
    assert_eq!(game.runtime(0).unwrap().generation, 1, "restarted");
}

#[test]
fn vfx_effects_world_hash_is_identical_with_and_without_the_vfx_module_running() {
    let dir = tempfile::tempdir().unwrap();
    let mut running = Game::new(dir.path(), Vfx::Running, 4);
    let mut quiet = Game::new(dir.path(), Vfx::TypesOnly, 4);
    for ticks in [1, 1, 58, 240] {
        assert_eq!(
            running.step(ticks),
            quiet.step(ticks),
            "after {ticks} more ticks"
        );
    }
    assert!(running.runtime(0).is_some(), "effects ran");
    assert!(quiet.runtime(0).is_none(), "effects didn't run");
    let digest = |g: &Game| {
        g.engine
            .world(WorldSel::play)
            .unwrap()
            .state_digest()
            .unwrap()
    };
    assert_eq!(digest(&running), digest(&quiet), "every part matches");
}

#[test]
fn vfx_effects_replay_checkpoints_are_unchanged_by_effects() {
    const REPLAY: &str = "replays/effects.replay.ron";
    let dir = tempfile::tempdir().unwrap();
    let mut recorder = Game::new(dir.path(), Vfx::Running, 4);
    recorder.ok(
        "replay.record",
        json!({"path": REPLAY, "checkpoint_every": 60}),
    );
    let recorded = recorder.step(600);
    recorder.ok("replay.record", json!({"action": "stop"}));
    assert!(
        recorder.runtime(0).is_some_and(|r| r.generation > 0),
        "effects ran, stopped and restarted while recording"
    );
    for (vfx, threads) in [(Vfx::Running, 1), (Vfx::TypesOnly, 8), (Vfx::Running, 8)] {
        let mut game = Game::new(dir.path(), vfx, threads);
        let run = game.ok("replay.run", json!({"path": REPLAY}));
        assert_eq!(run["ok"], true, "{vfx:?} at {threads} threads: {run}");
        assert_eq!(run["matched"], 11, "ticks 0, 60, …, 600: {run}");
        assert_eq!(
            run["world_hash"],
            recorded.as_str(),
            "{vfx:?} at {threads} threads"
        );
    }
}
