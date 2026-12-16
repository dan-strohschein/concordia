//! M21 21.43 acceptance: teleports and widgets' laid-out geometry, the Unreal way, end to end
//! through a play world (the `runtime-guest` WASM fixture):
//! - an Engine API `component.patch` of a character's and a dynamic body's `Transform` moves the
//!   Jolt character and body there (before, the next step wrote the old position back); the
//!   sliding body keeps its velocity (`TeleportPhysics`);
//! - a script's `teleport` (Godot's `global_position = …`) moves a character, a kinematic body
//!   (no sweep: it stands at its target) and a dynamic body whose `teleport_and_stop` drops its
//!   velocity (`ResetPhysics`);
//! - `ui.interact` publishes each widget's `UiGeometry` (local, canvas, content and viewport
//!   boxes); a script reads its own in its batch and another widget's through a lookup
//!   (`GetCachedGeometry`);
//! - the same positions, velocities and geometry at 1 and 8 threads.

use std::num::NonZeroUsize;

use concordia_api::Engine;
use concordia_app::Project;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";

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
            concordia_tests::wasm_fixture_path("runtime_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/runtime_guest.wasm")).unwrap();
        let manifest = "[project]\nname = \"runtime\"\n\n[ui]\n\n[physics]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/runtime_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(43);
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
            json!({"path": "scenes/runtime.scene.ron", "name": "Runtime", "actor": ACTOR}),
        );
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn spawn(&mut self, components: Value) -> String {
        self.ok(
            "entity.spawn",
            json!({"components": components, "actor": ACTOR}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn play(&mut self, entity: &str, component: &str) -> Value {
        self.ok(
            "component.get",
            json!({"entity": entity, "component": component, "world": "play"}),
        )["value"]
            .clone()
    }

    fn position(&mut self, entity: &str) -> [f64; 3] {
        triple(&self.play(entity, "Transform")["translation"])
    }

    /// Moves `entity` in the running play world through the Engine API.
    fn move_to(&mut self, entity: &str, to: [f32; 3]) {
        self.ok(
            "component.patch",
            json!({"entity": entity, "component": "Transform", "patch": {"translation": to}, "world": "play", "actor": ACTOR}),
        );
    }
}

fn triple(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap_or_else(|| panic!("not a vector: {v}"));
    [0, 1, 2].map(|i| a[i].as_f64().unwrap())
}

fn at(x: f32, y: f32, z: f32) -> Value {
    json!({"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

fn character(x: f32, z: f32) -> Value {
    json!({"Transform": at(x, 0.05, z), "CharacterController": {}, "CharacterMotion": {}})
}

fn ball(kind: &str, x: f32, y: f32, z: f32, gravity: f32) -> Value {
    json!({
        "Transform": at(x, y, z),
        "RigidBody": {"kind": kind, "mass": 1.0, "gravity_scale": gravity},
        "Collider": {"shape": {"Sphere": {"radius": 0.5}}},
    })
}

/// What one run produced.
#[derive(Debug, PartialEq)]
struct Outcome {
    /// The API-moved character and sliding body, then the script-moved character, kinematic
    /// body and stopped body, after their teleports.
    positions: Vec<[f64; 3]>,
    /// The sliding body's velocity after its teleport, then the stopped body's.
    velocities: Vec<[f64; 3]>,
    /// The panel's `UiGeometry`, the measuring widget's, and what its script read.
    panel: Value,
    measurer: Value,
    measure: Value,
}

fn run(threads: usize) -> Outcome {
    let mut s = Stage::new(threads);
    s.spawn(json!({
        "Transform": at(0.0, -0.5, 0.0),
        "RigidBody": {"kind": "Static"},
        "Collider": {"shape": {"Box": {"half_extents": [30.0, 0.5, 30.0]}}},
    }));
    let hero = s.spawn(character(0.0, 0.0));
    let mut slider = ball("Dynamic", 5.0, 3.0, 0.0, 0.0);
    slider["Impulse"] = json!({"linear": [2.0, 0.0, 0.0], "angular": [0.0, 0.0, 0.0]});
    let slider = s.spawn(slider);
    let mut walker = character(0.0, 5.0);
    walker["runtime.Warp"] = json!({"to": [3.0, 0.05, 8.0]});
    let walker = s.spawn(walker);
    let mut lift = ball("Kinematic", -5.0, 1.0, 0.0, 0.0);
    lift["runtime.Warp"] = json!({"to": [-5.0, 4.0, -5.0]});
    let lift = s.spawn(lift);
    let mut stopped = ball("Dynamic", 8.0, 3.0, 0.0, 0.0);
    stopped["Impulse"] = json!({"linear": [0.0, 0.0, 3.0], "angular": [0.0, 0.0, 0.0]});
    stopped["runtime.Warp"] = json!({"to": [8.0, 3.0, -6.0], "stop": true});
    let stopped = s.spawn(stopped);

    let root = s.spawn(json!({"UiRoot": {"canvas": [800.0, 600.0]}, "UiNode": {}}));
    let mut panel = json!({"UiNode": {
        "width": {"Px": 200.0}, "height": {"Px": 50.0},
        "margin": {"left": 30.0, "top": 20.0, "right": 0.0, "bottom": 0.0},
        "padding": {"left": 4.0, "top": 6.0, "right": 4.0, "bottom": 6.0},
    }});
    panel["Parent"] = json!(root);
    let panel = s.spawn(panel);
    let measurer = s.spawn(json!({
        "UiNode": {"width": {"Px": 120.0}, "height": {"Px": 30.0}},
        "Parent": root,
        "runtime.Measure": {"other": panel},
    }));

    s.ok("sim.step", json!({"ticks": 10}));
    s.move_to(&hero, [10.0, 0.05, 10.0]);
    let before = s.position(&slider);
    s.move_to(&slider, [before[0] as f32, 3.0, 12.0]);
    s.ok("sim.step", json!({"ticks": 1}));

    let positions = vec![
        s.position(&hero),
        s.position(&slider),
        s.position(&walker),
        s.position(&lift),
        s.position(&stopped),
    ];
    let velocities = [&slider, &stopped]
        .iter()
        .map(|id| triple(&s.play(id, "Velocity")["linear"]))
        .collect();
    Outcome {
        positions,
        velocities,
        panel: s.play(&panel, "UiGeometry"),
        measurer: s.play(&measurer, "UiGeometry"),
        measure: s.play(&measurer, "runtime.Measure"),
    }
}

fn near(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// A character's ground position (its height follows the floor).
fn near_xz(a: [f64; 3], xz: [f64; 2]) -> bool {
    (a[0] - xz[0]).abs() < 1e-3 && (a[2] - xz[1]).abs() < 1e-3
}

fn rect(v: &Value) -> [f64; 4] {
    ["x", "y", "w", "h"].map(|k| v[k].as_f64().unwrap())
}

#[test]
fn api_and_script_teleports_move_bodies_and_characters_and_scripts_read_widget_geometry() {
    let out = run(1);
    let p = &out.positions;
    // The API-moved character stands where it was put.
    assert!(near_xz(p[0], [10.0, 10.0]), "{p:?}");
    // The sliding body moved to z = 12 and kept sliding along x at about 2 m/s.
    assert!((p[1][2] - 12.0).abs() < 1e-4, "{p:?}");
    // (Its own linear damping takes a little off each step.)
    assert!(
        (out.velocities[0][0] - 2.0).abs() < 0.05,
        "{:?}",
        out.velocities
    );
    // Script teleports: a character, a kinematic body that stands still at its target, and a
    // body that stopped there.
    assert!(near_xz(p[2], [3.0, 8.0]), "{p:?}");
    assert!(near(p[3], [-5.0, 4.0, -5.0], 1e-4), "{p:?}");
    assert!(near(p[4], [8.0, 3.0, -6.0], 1e-4), "{p:?}");
    assert!(
        near(out.velocities[1], [0.0; 3], 1e-4),
        "{:?}",
        out.velocities
    );

    // Geometry: the panel's box in its parent (the root spans the canvas), its content box
    // less padding, and the viewport at the canvas's own size (scale 1).
    let local = rect(&out.panel["local"]);
    assert_eq!(local, [30.0, 20.0, 200.0, 50.0], "{}", out.panel);
    assert_eq!(rect(&out.panel["canvas"]), local, "{}", out.panel);
    assert_eq!(rect(&out.panel["viewport"]), local, "{}", out.panel);
    assert_eq!(
        rect(&out.panel["content"]),
        [34.0, 26.0, 192.0, 38.0],
        "{}",
        out.panel
    );
    let size = rect(&out.measurer["local"]);
    assert_eq!([size[2], size[3]], [120.0, 30.0], "{}", out.measurer);
    // The script read the same values: its own in its batch, the panel's through a lookup.
    assert_eq!(out.measure["own"], out.measurer, "{}", out.measure);
    assert_eq!(out.measure["seen"], out.panel, "{}", out.measure);
    assert!(
        out.measure["ticks"].as_u64().unwrap() >= 9,
        "{}",
        out.measure
    );
}

#[test]
fn teleports_and_geometry_are_the_same_at_1_and_8_threads() {
    assert_eq!(run(1), run(8));
}
