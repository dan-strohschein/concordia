//! M21 21.37 acceptance: a WASM gameplay module reaches engine features it couldn't before, the
//! Unreal way, end to end through the gameplay world's imports (the `reach-guest` fixture):
//! - a typed widget tree (`CreateWidget`/`AddToViewport`): a screen root with a text label and a
//!   button, parented in the same run; the label's text replaced (a typed edit); the whole tree
//!   removed (`RemoveFromParent`);
//! - navigation queries (`ProjectPointToNavigation`, `FindPathToLocationSynchronously`) on a
//!   10 m floor: the point (0, 1, 0.3) projects onto the floor's top at y = 0 within the cell
//!   size, and the path from x = -5 to 5 is straight, about 10 m;
//! - the camera's vertical field of view set to 50° (a patch of `Camera`);
//! - two script impulses of 10 N·s add up to what a 20 N·s `Impulse` component gives an equal
//!   body; a 600 N force for one 1/60 s step equals a 10 N·s impulse; a body that ignores the
//!   floor falls through it while its twin rests on it;
//! - the date: the session's wall-clock start plus real time, so each tick's date is the first
//!   tick's plus whole steps of 1/60 s (rounded to the millisecond);
//! - the same probe, bodies and widgets at 1 and 8 threads (navigation and impulses are
//!   deterministic).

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
            concordia_tests::wasm_fixture_path("reach_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/reach_guest.wasm")).unwrap();
        let manifest = "[project]\nname = \"reach\"\n\n[render]\n\n[ui]\n\n[physics]\n\n[nav]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/reach_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(37);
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
            json!({"path": "scenes/reach.scene.ron", "name": "Reach", "actor": ACTOR}),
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

    /// Play-world entities with `component`, sorted.
    fn with(&mut self, component: &str) -> Vec<String> {
        let found = self.ok("query.run", json!({"with": [component], "world": "play"}));
        let mut ids: Vec<String> = found["rows"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|e| e["id"].as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        ids.sort();
        ids
    }
}

fn at(x: f32, y: f32, z: f32) -> Value {
    json!({"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

fn ball(x: f32, y: f32, gravity: f32) -> Value {
    json!({
        "Transform": at(x, y, 0.0),
        "RigidBody": {"kind": "Dynamic", "mass": 2.0, "gravity_scale": gravity},
        "Collider": {"shape": {"Sphere": {"radius": 0.5}}},
    })
}

/// What one run produced: the probe, the bodies' state and the widgets over time.
#[derive(Debug, PartialEq)]
struct Outcome {
    probe: Value,
    velocities: Vec<Value>,
    heights: Vec<f64>,
    fov: Value,
    widgets: Vec<(usize, Vec<String>)>,
}

fn run(threads: usize) -> Outcome {
    let mut s = Stage::new(threads);
    let floor = s.spawn(json!({
        "Transform": at(0.0, -0.5, 0.0),
        "RigidBody": {"kind": "Static"},
        "Collider": {"shape": {"Box": {"half_extents": [10.0, 0.5, 10.0]}}},
    }));
    s.spawn(json!({
        "Transform": at(0.0, 0.0, 0.0),
        "NavMeshVolume": {"half_extents": [12.0, 3.0, 12.0]},
    }));
    let camera = s.spawn(json!({"Transform": at(0.0, 5.0, 10.0), "Camera": {}}));
    let pushed = s.spawn(ball(-30.0, 20.0, 0.0));
    let mut reference = ball(-40.0, 20.0, 0.0);
    reference["Impulse"] = json!({"linear": [0.0, 0.0, 20.0], "angular": [0.0, 0.0, 0.0]});
    let reference = s.spawn(reference);
    let forced = s.spawn(ball(30.0, 20.0, 0.0));
    let mut force_ref = ball(40.0, 20.0, 0.0);
    force_ref["Impulse"] = json!({"linear": [10.0, 0.0, 0.0], "angular": [0.0, 0.0, 0.0]});
    let force_ref = s.spawn(force_ref);
    let ghost = s.spawn(ball(-3.0, 1.0, 1.0));
    let twin = s.spawn(ball(3.0, 1.0, 1.0));
    let probe = s.spawn(json!({"reach.Probe": {
        "camera": camera, "pushed": pushed, "forced": forced, "ghost": ghost, "floor": floor,
    }}));

    let mut widgets = Vec::new();
    for _ in 0..6 {
        s.ok("sim.step", json!({"ticks": 1}));
        let texts: Vec<String> = s
            .with("UiText")
            .iter()
            .map(|id| {
                s.play(id, "UiText")["runs"][0]["text"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned()
            })
            .collect();
        widgets.push((s.with("UiNode").len(), texts));
    }
    // The fixed step is 1/60 s: let the balls fall and settle.
    s.ok("sim.step", json!({"ticks": 60}));
    let velocities = [&pushed, &reference, &forced, &force_ref]
        .iter()
        .map(|id| s.play(id, "Velocity")["linear"].clone())
        .collect();
    let heights = [&ghost, &twin]
        .iter()
        .map(|id| s.play(id, "Transform")["translation"][1].as_f64().unwrap())
        .collect();
    let fov = s.play(&camera, "Camera")["projection"].clone();
    let probe = s.play(&probe, "reach.Probe");
    Outcome {
        probe,
        velocities,
        heights,
        fov,
        widgets,
    }
}

fn close(a: &Value, b: &Value) -> bool {
    let a: Vec<f64> = a
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let b: Vec<f64> = b
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4)
}

#[test]
fn a_wasm_module_reaches_widgets_navigation_the_camera_bodies_and_the_date() {
    let out = run(1);
    let probe = &out.probe;
    assert_eq!(probe["errors"], json!([]), "{probe}");

    // Navigation.
    let projected = probe["projected"].as_array().expect("a projected point");
    assert!(projected[1].as_f64().unwrap().abs() < 0.3, "{projected:?}");
    assert!(
        (projected[2].as_f64().unwrap() - 0.3).abs() < 0.3,
        "{projected:?}"
    );
    assert_eq!(probe["partial"], false);
    let length = probe["path_length"].as_f64().unwrap();
    assert!((length - 10.0).abs() < 0.5, "{probe}");
    assert!(probe["path"].as_array().unwrap().len() >= 2);

    // Widgets: 3 nodes with 2 texts after tick 0; their processors first see them on tick 1,
    // so the label's third tick (tick 3) edits it and the root's fifth (tick 5) removes it all.
    assert_eq!(out.widgets[0].0, 3, "{:?}", out.widgets);
    assert_eq!(out.widgets[0].1.len(), 2, "{:?}", out.widgets);
    assert!(out.widgets[0].1.contains(&"Score: 0".to_owned()));
    assert!(out.widgets[0].1.contains(&"Pause".to_owned()));
    assert!(
        out.widgets[3].1.contains(&"Score: 10".to_owned()),
        "{:?}",
        out.widgets
    );
    assert!(
        out.widgets[2].1.contains(&"Score: 0".to_owned()),
        "{:?}",
        out.widgets
    );
    assert_eq!(out.widgets[4].0, 3, "{:?}", out.widgets);
    assert_eq!(out.widgets[5], (0, Vec::new()), "{:?}", out.widgets);

    // Camera.
    let fov = out.fov["Perspective"]["fov_y"].as_f64().unwrap();
    assert!((fov - 50f64.to_radians()).abs() < 1e-6, "{}", out.fov);

    // Bodies.
    assert!(
        close(&out.velocities[0], &out.velocities[1]),
        "{:?}",
        out.velocities
    );
    assert!(
        close(&out.velocities[2], &out.velocities[3]),
        "{:?}",
        out.velocities
    );
    assert!(
        out.velocities[0][2].as_f64().unwrap() > 5.0,
        "{:?}",
        out.velocities
    );
    assert!(
        out.heights[0] < -1.0,
        "the ghost fell through: {:?}",
        out.heights
    );
    assert!(
        (out.heights[1] - 0.5).abs() < 0.05,
        "the twin rests: {:?}",
        out.heights
    );

    // Dates: whole steps of real time after the first tick's.
    let dates: Vec<i64> = probe["dates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d.as_i64().unwrap())
        .collect();
    assert!(dates[0] > 1_700_000_000_000, "{dates:?}");
    for (n, d) in dates.iter().enumerate() {
        let expected = dates[0] + (n as f64 * 1000.0 / 60.0).round() as i64;
        assert!((d - expected).abs() <= 1, "tick {n}: {dates:?}");
    }
}

#[test]
fn navigation_impulses_and_widgets_are_the_same_at_1_and_8_threads() {
    let strip = |mut o: Outcome| {
        o.probe["dates"] = Value::Null;
        o
    };
    assert_eq!(strip(run(1)), strip(run(8)));
}
