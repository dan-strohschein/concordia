//! File watching in a served engine (M11 11.11): a module edited on disk is re-imported and its
//! effects' kernels swapped in with no `asset.import` call; engines built for tests don't watch.

use std::path::Path;
use std::time::{Duration, Instant};

use concordia_api::{Engine, WorldSel};
use concordia_app::Project;
use concordia_assets::{AssetDb, AssetRef};
use concordia_core::id::SessionId;
use concordia_sparx::engine::VfxState;
use serde_json::{Value, json};

const MODULE: &str = "assets/vfx/modules/wobble.vfxmod.ron";
const SOURCE: &str = "assets/vfx/modules/wobble.slang";
const EFFECT: &str = "assets/vfx/wobbly.vfx.ron";

const DESCRIPTOR: &str = r#"ModuleDescriptor(doc: "Scales velocity.", stages: [Update],
    reads: { "velocity": Float3 }, writes: { "velocity": Float3 },
    params: { "strength": (ty: F32, default: F32(1.0), doc: "A factor.") })"#;

const WOBBLE: &str = "void wobble(in WobbleReads r, inout WobbleWrites w, WobbleParams p, SparxCtx ctx)\n{\n    w.velocity = r.velocity * p.strength;\n}\n";

/// How long a test waits for the watcher before calling it a failure (the gate's budget is 2 s,
/// reported, not asserted: V10).
const PATIENCE: Duration = Duration::from_secs(20);

fn effect(module: &str) -> String {
    format!(
        r#"Effect(version: 1, emitters: {{ "e": Emitter(capacity: 64,
            bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)), spawn: [Rate(per_second: Lit(F32(30.0)))],
            spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: {{}})],
            update_stack: [(module: "{module}", args: {{ "strength": Lit(F32(0.5)) }})], renderers: []) }})"#
    )
}

struct Fx {
    engine: Engine,
    session: SessionId,
    dir: tempfile::TempDir,
}

impl Fx {
    fn new(watch: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), "[assets]\n\n[vfx]\n").unwrap();
        let project = Project::load(dir.path()).unwrap().with_file_watching(watch);
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(4);
        config.journal.sync = false;
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut fx = Self {
            engine,
            session,
            dir,
        };
        fx.ok(
            "session.open",
            json!({"client": "watch-test", "actor": "agent:vfx"}),
        );
        fx
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// The module and an effect using it, imported once, playing on one entity.
    fn playing(&mut self) -> (String, String) {
        self.write(MODULE, DESCRIPTOR);
        self.write(SOURCE, WOBBLE);
        let module = self.import(MODULE);
        self.write(EFFECT, &effect(&module));
        let effect = self.import(EFFECT);
        self.ok(
            "scene.new",
            json!({"path": "scenes/fx.scene.ron", "name": "Fx"}),
        );
        self.ok(
            "entity.spawn",
            json!({"components": {"VfxEffect": {"effect": effect}}}),
        );
        self.ok("sim.step", json!({"ticks": 2}));
        assert_eq!(self.generation(&effect), 1, "loaded");
        (module, effect)
    }

    fn import(&mut self, rel: &str) -> String {
        format!(
            "asset:{}",
            self.ok("asset.import", json!({"path": rel}))["id"]
                .as_str()
                .unwrap()
        )
    }

    fn generation(&self, effect: &str) -> u32 {
        let r: AssetRef = effect.parse().unwrap();
        self.engine
            .state::<VfxState>()
            .unwrap()
            .reloads()
            .effect(&r)
            .map_or(0, |s| s.generation)
    }

    fn asset_generation(&self, reference: &str) -> u64 {
        let AssetRef::Asset { id, .. } = reference.parse().unwrap() else {
            panic!("{reference}")
        };
        self.engine.state::<AssetDb>().unwrap().generation(id)
    }

    /// Polls the engine as its thread does while idle, until `done` or `limit`; the time taken.
    fn poll_until(&mut self, limit: Duration, done: impl Fn(&Self) -> bool) -> Option<Duration> {
        let start = Instant::now();
        while start.elapsed() < limit {
            self.engine.poll(Instant::now());
            if done(self) {
                return Some(start.elapsed());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

#[test]
fn writing_a_module_file_reloads_its_effects_without_an_import() {
    let mut fx = Fx::new(true);
    assert!(fx.engine.state::<AssetDb>().unwrap().is_watched());
    let (module, effect) = fx.playing();
    let module_generation = fx.asset_generation(&module);
    // Let the watcher's first scan settle so the edit is a change, not the initial state.
    std::thread::sleep(Duration::from_millis(300));

    fx.write(
        SOURCE,
        &WOBBLE.replace("* p.strength", "* p.strength * 0.25"),
    );
    let took = fx
        .poll_until(PATIENCE, |fx| fx.generation(&effect) == 2)
        .unwrap_or_else(|| panic!("no reload within {PATIENCE:?}"));
    eprintln!(
        "reload_after_save: {} ms (gate budget 2000 ms; reported, not asserted)",
        took.as_millis()
    );
    assert_eq!(
        fx.asset_generation(&module),
        module_generation + 1,
        "re-imported"
    );
    // The play world goes on: the renderer swaps the kernels under the running instance, so its
    // generation (a restart) doesn't move and its time keeps running (11.11b).
    let runtime = |fx: &Fx| {
        let world = fx.engine.world(WorldSel::play).unwrap();
        world
            .entity_ids_sorted()
            .into_iter()
            .find_map(|id| {
                world
                    .get::<concordia_sparx::engine::VfxRuntime>(id)
                    .cloned()
            })
            .unwrap()
    };
    let before = runtime(&fx);
    fx.ok("sim.step", json!({"ticks": 1}));
    let after = runtime(&fx);
    assert_eq!(after.generation, before.generation);
    assert!(after.local_time > before.local_time);
    let _ = Path::new(EFFECT);
}

#[test]
fn engines_built_for_tests_do_not_watch() {
    let mut fx = Fx::new(false);
    assert!(!fx.engine.state::<AssetDb>().unwrap().is_watched());
    let (module, effect) = fx.playing();
    fx.write(
        SOURCE,
        &WOBBLE.replace("* p.strength", "* p.strength * 0.25"),
    );
    let reloaded = fx.poll_until(Duration::from_secs(1), |fx| fx.generation(&effect) != 1);
    assert_eq!(reloaded, None, "nothing watches the files");
    assert_eq!(fx.asset_generation(&module), 0);
}
