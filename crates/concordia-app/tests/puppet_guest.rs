//! M21 21.39 acceptance: a WASM gameplay module, through the gameplay world's imports,
//! - resolves an imported model by the Godot path it came from (`res://…`) and its clips by
//!   sub-path, and reads the model's bounds, surfaces with their materials and one surface's
//!   vertex streams;
//! - loops a clip, plays a montage over it (its position read back, `MontageEnded` received) and
//!   a one-shot clip (`AnimFinished` received);
//! - sends a second character's state machine travelling and then straight into a state, and
//!   reads the current state back;
//! - attaches an entity to a bone with an offset (it follows the hand as the walk plays);
//! - draws an overlay material over the body and flashes a material parameter;
//! - and all of it ends the same at 1 and 8 threads.

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use concordia_api::Engine;
use concordia_app::Project;
use concordia_assets::{AssetEntry, AssetRegistryDoc, REGISTRY_VERSION, write_registry};
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";
const MODEL: &str = "assets/models/character.fbx";

fn character(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/character")
        .join(file)
}

struct Stage {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

impl Stage {
    fn new(threads: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let guest =
            concordia_tests::wasm_fixture_path("puppet_guest").unwrap_or_else(|e| panic!("{e}"));
        let copy = |from: &Path, to: &str| {
            let path = root.join(to);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::copy(from, path).unwrap();
        };
        copy(&guest, "scripts/puppet_guest.wasm");
        copy(&character("character.fbx"), MODEL);
        copy(
            &character("character.fbx.import.ron"),
            "assets/models/character.fbx.import.ron",
        );
        copy(
            &character("character.animgraph.ron"),
            "assets/anim/character.animgraph.ron",
        );
        let registry = AssetRegistryDoc {
            version: REGISTRY_VERSION,
            entries: vec![AssetEntry {
                source: "godot:res://models/character.fbx".into(),
                path: MODEL.into(),
                class: "PackedScene".into(),
            }],
        };
        std::fs::create_dir_all(root.join("imported")).unwrap();
        std::fs::write(
            root.join("imported/asset-registry.ron"),
            write_registry(&registry).unwrap(),
        )
        .unwrap();
        let manifest = "[project]\nname = \"puppet\"\n\n[assets]\n\n[anim]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/puppet_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(39);
        config.threads = NonZeroUsize::new(threads).unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            _dir: dir,
            engine,
            session,
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/puppet.scene.ron", "name": "Puppet", "actor": ACTOR}),
        );
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn import(&mut self, path: &str) -> String {
        self.ok("asset.import", json!({"path": path, "actor": ACTOR}))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// The first skinned entity of a new instance of `model`.
    fn instance(&mut self, model: &str) -> String {
        let made = self.ok(
            "prefab.instantiate",
            json!({"asset": format!("asset:{model}"), "actor": ACTOR}),
        );
        let entities: Vec<String> = made["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.as_str().unwrap().to_owned())
            .collect();
        entities
            .into_iter()
            .find(|e| {
                self.ok("entity.get", json!({"id": e}))["components"]
                    .get("Skinned")
                    .is_some()
            })
            .expect("the instance has a skinned body")
    }

    fn set(&mut self, entity: &str, component: &str, value: Value) {
        self.ok(
            "component.set",
            json!({"entity": entity, "component": component, "value": value, "actor": ACTOR}),
        );
    }

    fn play(&mut self, entity: &str, component: &str) -> Value {
        self.ok(
            "component.get",
            json!({"entity": entity, "component": component, "world": "play"}),
        )["value"]
            .clone()
    }

    fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({"ticks": ticks}));
    }
}

/// What a run leaves: the probe, the sword's placement and flashes and poses along the way.
struct Outcome {
    probe: Value,
    model: String,
    /// The sword's translation after 5 and 20 ticks.
    sword: [Value; 2],
    /// The body's `flash` after 1, 5 and 40 ticks.
    flash: [f64; 3],
    overlay: Value,
    /// The body's and the rival's poses at the end.
    poses: [Value; 2],
}

fn run(threads: usize) -> Outcome {
    let mut s = Stage::new(threads);
    let model = s.import(MODEL);
    let graph = format!("asset:{}", s.import("assets/anim/character.animgraph.ron"));
    let body = s.instance(&model);
    let rival = s.instance(&model);
    s.set(&rival, "AnimGraphPlayer", json!({"graph": graph}));
    let sword = s
        .ok(
            "entity.spawn",
            json!({"components": {"Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}}, "actor": ACTOR}),
        )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    s.set(
        &body,
        "MaterialParams",
        json!({"values": {"flash": {"Float": 0.0}}}),
    );
    s.set(
        &body,
        "puppet.Probe",
        json!({"sword": sword, "rival": rival}),
    );
    let flash = |s: &mut Stage| {
        s.play(&body, "MaterialParams")["values"]["flash"]["Float"]
            .as_f64()
            .unwrap_or(f64::NAN)
    };
    s.step(1);
    let flash_1 = flash(&mut s);
    s.step(4);
    let flash_5 = flash(&mut s);
    let sword_5 = s.play(&sword, "Transform")["translation"].clone();
    s.step(15);
    let sword_20 = s.play(&sword, "Transform")["translation"].clone();
    s.step(20);
    let flash_40 = flash(&mut s);
    let overlay = s.play(&body, "MaterialOverlay");
    s.step(80);
    Outcome {
        probe: s.play(&body, "puppet.Probe"),
        model,
        sword: [sword_5, sword_20],
        flash: [flash_1, flash_5, flash_40],
        overlay,
        poses: [s.play(&body, "Pose"), s.play(&rival, "Pose")],
    }
}

#[test]
fn a_wasm_module_drives_animation_attachments_overlays_and_reads_meshes() {
    let out = run(2);
    let p = &out.probe;
    assert_eq!(p["errors"], json!([]), "{p:#}");
    assert_eq!(
        p["model"],
        json!(format!("asset:{}", out.model)),
        "by Godot path"
    );
    assert_eq!(p["surfaces"], 4, "four materials, four parts: {p:#}");
    assert_eq!(p["with_material"], 4, "{p:#}");
    // The mesh's own space: the FBX's centimetres, Z up (its node scales and turns it).
    let extent = (0..3)
        .map(|i| p["max"][i].as_f64().unwrap() - p["min"][i].as_f64().unwrap())
        .fold(0.0, f64::max);
    assert!((extent - 0.0185).abs() < 1e-3, "1.85 m tall: {p:#}");
    let (vertices, indices) = (
        p["vertices"].as_u64().unwrap(),
        p["indices"].as_u64().unwrap(),
    );
    assert!(vertices > 0 && indices > 0 && indices % 3 == 0, "{p:#}");

    let montage: Vec<f64> = serde_json::from_value(p["montage"].clone()).unwrap();
    assert!(montage.len() > 10, "the montage played: {montage:?}");
    assert!(
        montage.windows(2).all(|w| w[1] > w[0]),
        "its position advances: {montage:?}"
    );
    assert_eq!(p["ended"], json!(["Hit:false"]), "it ran to its end");
    let finished: Vec<u32> = serde_json::from_value(p["finished"].clone()).unwrap();
    assert_eq!(finished.len(), 1, "the attack ended once: {finished:?}");
    assert!(finished[0] > 60, "{finished:?}");

    let states: Vec<String> = serde_json::from_value(p["states"].clone()).unwrap();
    // Each tick records the state as of the last evaluation (none before the first).
    assert_eq!(states[0], "", "{states:?}");
    assert_eq!(
        states[1], "walk",
        "travel reaches walk the tick it is asked"
    );
    assert_eq!(states[40], "walk", "{states:?}");
    assert_eq!(
        states[41], "death",
        "start enters death at once: {states:?}"
    );

    assert_ne!(
        out.sword[0], out.sword[1],
        "the sword follows the walking hand"
    );
    let [f1, f5, f40] = out.flash;
    assert!(f1 > 0.5 && f1 <= 1.0, "flash set: {f1}");
    assert!(f5 < f1 && f5 > 0.0, "flash easing back: {f5}");
    assert!(f40.abs() < 1e-6, "flash back at rest: {f40}");
    assert!(
        out.overlay["material"]
            .as_str()
            .is_some_and(|m| m.starts_with("asset:")),
        "{}",
        out.overlay
    );
}

#[test]
fn script_driven_animation_is_the_same_at_1_and_8_threads() {
    let one = run(1);
    let eight = run(8);
    assert_eq!(one.probe, eight.probe);
    assert_eq!(one.sword, eight.sword);
    assert_eq!(one.poses, eight.poses);
}
