//! `vfx.validate` and kernel hot reload through the Engine API (M11 11.11), headless: no device
//! is opened anywhere here (compiling a kernel needs `slangc`, not a GPU).

mod support;

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule, WorldSel, params_schema, result_schema};
use concordia_assets::{AssetDb, AssetRef, AssetsModule};
use concordia_core::id::SessionId;
use concordia_core::log::LogRing;
use concordia_sparx::codegen::{CheckOnly, KernelTarget};
use concordia_sparx::engine::{
    ReloadOutcome, VfxCompiler, VfxModule, VfxRuntime, VfxSettings, VfxState, importers,
};
use concordia_sparx::interface::Requirement;
use serde_json::{Value, json};
use tracing_subscriber::layer::SubscriberExt;

const MODULE: &str = "assets/vfx/modules/wobble.vfxmod.ron";
const SOURCE: &str = "assets/vfx/modules/wobble.slang";
const EFFECT: &str = "assets/vfx/wobbly.vfx.ron";

const WOBBLE_DESCRIPTOR: &str = r#"ModuleDescriptor(doc: "Scales velocity.", stages: [Update],
    reads: { "velocity": Float3 }, writes: { "velocity": Float3 },
    params: { "strength": (ty: F32, default: F32(1.0), doc: "A factor.") })"#;

const WOBBLE: &str = "void wobble(in WobbleReads r, inout WobbleWrites w, WobbleParams p, SparxCtx ctx)\n{\n    w.velocity = r.velocity * p.strength;\n}\n";

/// The wobble module with a compile error on line 3.
const BROKEN_WOBBLE: &str = "void wobble(in WobbleReads r, inout WobbleWrites w, WobbleParams p, SparxCtx ctx)\n{\n    w.velocity = r.velocity * missing_wind;\n}\n";

/// An effect with a built-in Spawn stack and `update` as its Update stack.
fn effect(update: &str) -> String {
    format!(
        r#"Effect(
  version: 1,
  params: {{ "size": F32(1.0) }},
  emitters: {{
    "e": Emitter(
      capacity: 64,
      bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
      spawn: [Rate(per_second: Lit(F32(30.0)))],
      spawn_stack: [
        (module: "builtin:vfx-module/spawn_sphere", args: {{ "radius": Lit(F32(0.2)) }}),
        (module: "builtin:vfx-module/init_lifetime", args: {{}}),
      ],
      update_stack: [{update}],
      renderers: [],
    ),
  }},
)
"#
    )
}

/// The device's kernel target here.
fn target() -> KernelTarget {
    if cfg!(target_os = "macos") {
        KernelTarget::Msl
    } else {
        KernelTarget::SpirV
    }
}

fn compiler() -> VfxCompiler {
    let (slang, _) = support::shared();
    VfxCompiler {
        compiler: Arc::new(CheckOnly(slang)),
        target: target(),
    }
}

struct Fx {
    engine: Engine,
    session: SessionId,
    dir: tempfile::TempDir,
}

impl Fx {
    /// A project with `[assets]` (and the effect importers) and `vfx` as given.
    fn new(vfx: VfxModule, ring: Option<Arc<LogRing>>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let assets = importers()
            .into_iter()
            .fold(AssetsModule::new(dir.path()), AssetsModule::with_importer);
        let mut config = EngineConfig::new(dir.path());
        config.threads = NonZeroUsize::MIN;
        config.deterministic_ids = Some(3);
        config.journal.sync = false;
        config.log_ring = ring;
        config.modules = vec![Arc::new(assets), Arc::new(vfx)];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut fx = Self {
            engine,
            session,
            dir,
        };
        fx.ok(
            "session.open",
            json!({"client": "vfx-test", "actor": "agent:vfx"}),
        );
        fx
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn write(&self, rel: &str, text: &str) -> std::path::PathBuf {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn import(&mut self, rel: &str) -> String {
        let id = self.ok("asset.import", json!({"path": rel}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        format!("asset:{id}")
    }

    /// The wobble module and an effect using it, imported; the effect's reference.
    fn wobbly(&mut self, source: &str) -> String {
        self.write(MODULE, WOBBLE_DESCRIPTOR);
        self.write(SOURCE, source);
        let module = self.import(MODULE);
        self.write(
            EFFECT,
            &effect(&format!(
                r#"(module: "{module}", args: {{ "strength": Lit(F32(0.5)) }})"#
            )),
        );
        self.import(EFFECT)
    }

    fn validate(&mut self, params: Value) -> Value {
        self.ok("vfx.validate", params)
    }

    /// Reported file changes, as the watcher reports them.
    fn changed(&mut self, rel: &str) -> Vec<concordia_core::id::AssetId> {
        let path = self.dir.path().join(rel);
        self.engine
            .state_mut::<AssetDb>()
            .unwrap()
            .on_files_changed(&[path])
    }

    /// A scene playing `effect` on one entity.
    fn play(&mut self, effect: &str) {
        self.ok(
            "scene.new",
            json!({"path": "scenes/fx.scene.ron", "name": "Fx"}),
        );
        self.ok(
            "entity.spawn",
            json!({"components": {"VfxEffect": {"effect": effect}}}),
        );
        self.step();
    }

    fn step(&mut self) {
        self.ok("sim.step", json!({"ticks": 1}));
    }

    fn runtime(&self) -> VfxRuntime {
        let world = self.engine.world(WorldSel::play).unwrap();
        world
            .entity_ids_sorted()
            .into_iter()
            .find_map(|id| world.get::<VfxRuntime>(id).cloned())
            .expect("a runtime")
    }

    fn status(&self, effect: &str) -> concordia_sparx::engine::EffectStatus {
        let r: AssetRef = effect.parse().unwrap();
        self.engine
            .state::<VfxState>()
            .unwrap()
            .reloads()
            .effect(&r)
            .cloned()
            .expect("the effect was seen")
    }
}

fn diagnostics(result: &Value) -> &Vec<Value> {
    result["diagnostics"].as_array().unwrap()
}

#[test]
fn validate_works_without_a_gpu() {
    // No compiler injected, no device anywhere: schema, modules, contract, layout and generated
    // kernels are all checked; compiling is skipped and said so.
    let mut fx = Fx::new(VfxModule::new(VfxSettings::default()), None);
    let effect = fx.wobbly(WOBBLE);
    let by_path = fx.validate(json!({"path": EFFECT}));
    assert_eq!(by_path["ok"], true, "{by_path:#}");
    assert_eq!(by_path["compiled"], false);
    assert!(
        by_path["note"]
            .as_str()
            .unwrap()
            .contains("compile skipped")
    );
    let emitter = &by_path["emitters"][0];
    assert_eq!(emitter["name"], "e");
    assert_eq!(emitter["capacity"], 64);
    assert!(
        emitter["bytes_per_particle"].as_u64().unwrap() >= 40,
        "{emitter}"
    );
    assert_eq!(emitter["kernels"]["spawn"].as_str().unwrap().len(), 64);
    assert_ne!(emitter["kernels"]["spawn"], emitter["kernels"]["update"]);
    // The imported asset names the same file.
    assert_eq!(fx.validate(json!({"effect": effect})), by_path);
    // Exactly one of the two.
    let err = fx.call("vfx.validate", json!({})).unwrap_err();
    assert_eq!(err.code(), -32602, "{err:?}");
}

#[test]
fn validate_reports_compile_errors_with_module_file_and_line() {
    let mut fx = Fx::new(
        VfxModule::new(VfxSettings::default()).with_compiler(compiler()),
        None,
    );
    let module_line = 3;
    let effect = fx.wobbly(BROKEN_WOBBLE);
    let result = fx.validate(json!({"path": EFFECT}));
    assert_eq!(result["ok"], false);
    assert_eq!(result["compiled"], true);
    let found = diagnostics(&result);
    let at_module = found
        .iter()
        .find(|d| d["kind"] == "Compile" && d["location"]["file"] == SOURCE)
        .unwrap_or_else(|| panic!("a compile error in the module: {result:#}"));
    assert_eq!(at_module["location"]["line"], module_line, "{at_module:#}");
    assert_eq!(at_module["path"], "/emitters/e/update_stack/0");
    let module = fx.engine.state::<AssetDb>().unwrap().list();
    let module_ref = format!(
        "asset:{}",
        module.iter().find(|a| a.path == MODULE).unwrap().id
    );
    assert_eq!(at_module["compile"]["module"], module_ref.as_str());
    assert!(
        at_module["message"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{SOURCE}:{module_line}:")),
        "{at_module:#}"
    );
    // The emitter is still described; its kernels were generated.
    assert!(result["emitters"][0]["kernels"].is_object(), "{result:#}");
    let _ = effect;
}

#[test]
fn validate_reports_schema_and_contract_errors_together() {
    let mut fx = Fx::new(VfxModule::new(VfxSettings::default()), None);
    // An unknown parameter (Schema) in one emitter, a read with no writer (Contract) in another.
    let text = r#"Effect(
  version: 1,
  params: { "size": F32(1.0) },
  emitters: {
    "a": Emitter(
      capacity: 8,
      bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
      spawn: [Rate(per_second: Lit(F32(1.0)))],
      update_stack: [(module: "builtin:vfx-module/drag", args: { "coefficient": Param(name: "sise") })],
      renderers: [],
    ),
    "b": Emitter(
      capacity: 8,
      bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
      spawn: [Rate(per_second: Lit(F32(1.0)))],
      update_stack: [(module: "builtin:vfx-module/rotate", args: {})],
      renderers: [],
    ),
  },
)
"#;
    fx.write(EFFECT, text);
    let result = fx.validate(json!({"path": EFFECT}));
    assert_eq!(result["ok"], false);
    let found = diagnostics(&result);
    let kinds: Vec<&str> = found.iter().map(|d| d["kind"].as_str().unwrap()).collect();
    assert!(
        kinds.contains(&"Schema") && kinds.contains(&"Contract"),
        "{result:#}"
    );
    let schema = found.iter().find(|d| d["kind"] == "Schema").unwrap();
    assert!(
        schema["path"]
            .as_str()
            .unwrap()
            .starts_with("/emitters/a/update_stack/0/args/coefficient"),
        "{schema}"
    );
    assert!(
        schema["suggestion"].as_str().unwrap().contains("size"),
        "{schema}"
    );
    for d in found {
        let location = &d["location"];
        assert_eq!(location["file"], EFFECT, "{d}");
        let line = location["line"].as_u64().unwrap() as usize;
        let text_line = text.lines().nth(line - 1).unwrap();
        let key = if d["kind"] == "Schema" {
            "drag"
        } else {
            "rotate"
        };
        assert!(text_line.contains(key), "{d} at {line}: {text_line}");
    }
    // Both emitters are listed; neither has kernels.
    let emitters = result["emitters"].as_array().unwrap();
    assert_eq!(emitters.len(), 2);
    assert!(
        emitters.iter().all(|e| e["kernels"].is_null()),
        "{result:#}"
    );
}

#[test]
fn validate_checks_the_interfaces_this_engine_provides() {
    let collide = r#"(module: "builtin:vfx-module/collide_sdf", args: {})"#;
    let mut without = Fx::new(
        VfxModule::new(VfxSettings::default()).with_requirements(&Default::default()),
        None,
    );
    without.write(EFFECT, &effect(collide));
    let result = without.validate(json!({"path": EFFECT}));
    assert_eq!(result["ok"], false);
    let d = &diagnostics(&result)[0];
    assert_eq!(d["kind"], "Contract", "{result:#}");
    assert_eq!(d["path"], "/emitters/e/update_stack/0");
    assert!(d["message"].as_str().unwrap().contains("clipmap"), "{d}");
    assert!(
        d["suggestion"].as_str().unwrap().contains("scene_depth"),
        "{d}"
    );

    let provided = [Requirement::SdfClipmap].into_iter().collect();
    let mut with = Fx::new(
        VfxModule::new(VfxSettings::default()).with_requirements(&provided),
        None,
    );
    with.write(EFFECT, &effect(collide));
    let result = with.validate(json!({"path": EFFECT}));
    assert_eq!(result["ok"], true, "{result:#}");
}

#[test]
fn editing_a_module_reloads_its_emitters_without_restart() {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(256).unwrap()));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        let vfx = VfxModule::new(VfxSettings::default()).with_compiler(compiler());
        let mut fx = Fx::new(vfx, Some(Arc::clone(&ring)));
        let effect = fx.wobbly(WOBBLE);
        fx.play(&effect);
        let loaded = fx.status(&effect);
        assert_eq!(loaded.outcome, ReloadOutcome::loaded, "{loaded:#?}");
        assert_eq!(loaded.generation, 1);
        fx.step();
        let runtime = fx.runtime();

        // Edit the module's source only, as the watcher reports it: the next tick swaps kernels.
        fx.write(
            SOURCE,
            &WOBBLE.replace("* p.strength", "* p.strength * 0.5"),
        );
        fx.changed(SOURCE);
        fx.step();
        let reloaded = fx.status(&effect);
        assert_eq!(reloaded.outcome, ReloadOutcome::reloaded, "{reloaded:#?}");
        assert_eq!(reloaded.generation, 2);
        assert_eq!(loaded.kernels["e"].spawn, reloaded.kernels["e"].spawn);
        assert_ne!(loaded.kernels["e"].update, reloaded.kernels["e"].update);
        assert!(reloaded.pool_reset.is_empty(), "same layout");
        // The instance isn't restarted (its particles carry on under the new kernels): its
        // generation stays and its time keeps running.
        fx.step();
        let after = fx.runtime();
        assert_eq!(after.generation, runtime.generation);
        assert!(after.local_time > runtime.local_time);

        // A layout change: the module now also writes `size`, so the emitter's pool restarts.
        fx.write(
            MODULE,
            &WOBBLE_DESCRIPTOR.replace(
                r#"writes: { "velocity": Float3 }"#,
                r#"writes: { "velocity": Float3, "size": Float2 }"#,
            ),
        );
        fx.write(
            SOURCE,
            &WOBBLE.replace(
                "* p.strength;",
                "* p.strength;\n    w.size = float2(1.0, 1.0);",
            ),
        );
        fx.changed(MODULE);
        fx.step();
        let relaid = fx.status(&effect);
        assert_eq!(relaid.generation, 3, "{relaid:#?}");
        assert_eq!(relaid.pool_reset, vec!["e".to_owned()]);
        assert_ne!(relaid.kernels["e"].layout, reloaded.kernels["e"].layout);

        let records = fx.ok("log.tail", json!({"level": "info"}))["records"].clone();
        let reload_logs: Vec<&Value> = records
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["target"] == "concordia::vfx" && r["message"] == "effect reloaded")
            .collect();
        assert_eq!(reload_logs.len(), 2, "{records:#}");
    });
}

#[test]
fn broken_module_keeps_the_last_good_kernels_and_reports_why() {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(256).unwrap()));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        let vfx = VfxModule::new(VfxSettings::default()).with_compiler(compiler());
        let mut fx = Fx::new(vfx, Some(Arc::clone(&ring)));
        let effect = fx.wobbly(WOBBLE);
        fx.play(&effect);
        fx.step();
        let good = fx.status(&effect);
        let runtime = fx.runtime();

        fx.write(SOURCE, BROKEN_WOBBLE);
        fx.changed(SOURCE);
        // Ticks go on; the effect keeps its kernels and generation, and says why.
        for _ in 0..3 {
            fx.step();
        }
        let broken = fx.status(&effect);
        assert_eq!(broken.outcome, ReloadOutcome::failed, "{broken:#?}");
        assert_eq!(broken.generation, good.generation);
        assert_eq!(broken.kernels, good.kernels, "the last good kernels");
        let d = broken
            .diagnostics
            .iter()
            .find(|d| d.location.as_ref().is_some_and(|l| l.file == SOURCE))
            .unwrap_or_else(|| panic!("an error in the module: {broken:#?}"));
        assert_eq!(d.location.as_ref().unwrap().line, 3);
        assert_eq!(
            fx.runtime().generation,
            runtime.generation,
            "no new kernels"
        );

        let records = fx.ok("log.tail", json!({"level": "warn"}))["records"].clone();
        assert!(
            records
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["target"] == "concordia::vfx"
                    && r["message"]
                        .as_str()
                        .unwrap()
                        .starts_with("effect reload failed")),
            "{records:#}"
        );

        // Fixed again: back to working kernels, one generation on.
        fx.write(SOURCE, WOBBLE);
        fx.changed(SOURCE);
        fx.step();
        let fixed = fx.status(&effect);
        assert_eq!(fixed.outcome, ReloadOutcome::reloaded, "{fixed:#?}");
        assert_eq!(fixed.generation, good.generation + 1);
        assert!(fixed.diagnostics.is_empty());
    });
}

#[test]
fn method_schemas_snapshot() {
    let module = VfxModule::new(VfxSettings::default());
    let schemas: Vec<Value> = module
        .methods()
        .iter()
        .map(|m| {
            json!({"name": m.name, "mutates": m.mutates, "docs": m.docs,
                "params": params_schema(m), "result": result_schema(m)})
        })
        .collect();
    insta::assert_json_snapshot!(schemas);
}

#[test]
fn vfx_methods_are_read_only() {
    let module = VfxModule::new(VfxSettings::default());
    let names: Vec<_> = module
        .methods()
        .iter()
        .map(|m| (m.name, m.mutates))
        .collect();
    assert_eq!(names, vec![("vfx.validate", false), ("vfx.stats", false)]);
    let _ = Path::new(EFFECT);
}

/// A renderer's telemetry stand-in: counts the test sets.
#[derive(Debug, Default)]
struct FixedTelemetry(std::sync::Mutex<Option<concordia_sparx::engine::TelemetryFrame>>);

impl concordia_sparx::engine::VfxTelemetry for FixedTelemetry {
    fn latest(&self) -> Option<concordia_sparx::engine::TelemetryFrame> {
        self.0.lock().unwrap().clone()
    }
}

#[test]
fn dropped_spawns_are_logged_once_per_emitter_and_reported_by_stats() {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(256).unwrap()));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        let telemetry = Arc::new(FixedTelemetry::default());
        let vfx = VfxModule::new(VfxSettings::default()).with_telemetry(telemetry.clone());
        let mut fx = Fx::new(vfx, Some(Arc::clone(&ring)));
        let effect = fx.wobbly(WOBBLE);
        fx.play(&effect);
        let world = fx.engine.world(WorldSel::play).unwrap();
        let entity = world
            .entity_ids_sorted()
            .into_iter()
            .find(|id| world.get::<VfxRuntime>(*id).is_some())
            .unwrap();
        // The renderer read back a full pool dropping spawns.
        *telemetry.0.lock().unwrap() = Some(concordia_sparx::engine::TelemetryFrame {
            counts_frame: 9,
            emitters: vec![concordia_sparx::engine::EmitterCounts {
                entity,
                effect: effect.parse().unwrap(),
                emitter: "e".into(),
                alive: 64,
                capacity: 64,
                spawned: 69,
                killed: 0,
                dropped: 5,
            }],
            simulate_us: None,
            sort_us: None,
            draw_us: None,
            draw_timing: concordia_sparx::engine::DrawTiming::off,
        });
        fx.step();
        fx.step();
        let stats = fx.ok("vfx.stats", json!({}));
        assert_eq!(stats["counts_frame"], 9, "{stats:#}");
        let e = &stats["instances"][0]["emitters"][0];
        assert_eq!(e["dropped"], 5, "{stats:#}");
        assert_eq!(e["alive"], 64);
        let records = fx.ok("log.tail", json!({"level": "warn"}))["records"].clone();
        let drops: Vec<&Value> = records
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| {
                r["target"] == "concordia::vfx"
                    && r["message"]
                        .as_str()
                        .unwrap()
                        .starts_with("particle spawns dropped")
            })
            .collect();
        assert_eq!(drops.len(), 1, "once, however many polls: {records:#}");
        assert_eq!(drops[0]["fields"]["emitter"], "e");
        assert_eq!(drops[0]["fields"]["dropped"], "5");
    });
}
