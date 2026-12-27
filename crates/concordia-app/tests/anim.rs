//! `[anim]`: an imported character plays a clip in the play world through the Engine API (M2 2.4.1).

use std::path::Path;

use concordia_api::{Engine, EngineConfig};
use concordia_app::Project;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";

#[test]
fn anim_module_plays_an_imported_clip_through_sim_step() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("concordia.toml"), "[assets]\n\n[anim]\n").unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fbx");
    for (from, to) in [
        ("skinned.fbx", "hero.fbx"),
        ("anim_stacks.fbx", "moves.fbx"),
    ] {
        std::fs::copy(fixtures.join(from), root.join(to)).unwrap();
    }
    let project = Project::load(root).unwrap();
    let mut config = EngineConfig::new(root);
    config.modules = project.modules().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let mut ok = |method: &str, params: Value| {
        engine
            .call(s, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    };
    ok(
        "scene.new",
        json!({"path": "scenes/a.scene.ron", "name": "A", "actor": ACTOR}),
    );
    let mut import = |path: &str| {
        ok("asset.import", json!({"path": path, "actor": ACTOR}))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let hero = import("hero.fbx");
    let moves = import("moves.fbx");
    let made = ok(
        "prefab.instantiate",
        json!({"asset": format!("asset:{hero}"), "actor": ACTOR}),
    );
    let body = made["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| {
            ok("entity.get", json!({"id": e}))["components"]
                .get("Skinned")
                .is_some()
        })
        .expect("the instance has a skinned body")
        .clone();
    ok(
        "component.set",
        json!({
            "entity": body,
            "component": "AnimPlayer",
            "value": {"clip": format!("asset:{moves}#clip/Armature|Walk")},
            "actor": ACTOR,
        }),
    );
    ok("sim.step", json!({"ticks": 30}));
    let get = |ok: &mut dyn FnMut(&str, Value) -> Value, c: &str| {
        ok(
            "component.get",
            json!({"entity": body, "component": c, "world": "play"}),
        )["value"]
            .clone()
    };
    let player = get(&mut ok, "AnimPlayer");
    let t = player["time"].as_f64().unwrap();
    assert!((t - 0.5).abs() < 1e-4, "30 ticks at 60 Hz: {player}");
    let pose = get(&mut ok, "Pose");
    assert_eq!(pose["bones"].as_array().map(Vec::len), Some(7), "{pose}");
    ok("sim.step", json!({"ticks": 7}));
    assert_ne!(get(&mut ok, "Pose"), pose, "the pose follows the clip");
    let edit = ok("entity.get", json!({"id": body}));
    assert!(
        edit["components"].get("Pose").is_none(),
        "play never writes the edit world"
    );
}

/// Decodes a `capture.screenshot` result's PNG.
pub(crate) fn decode(shot: &Value) -> concordia_testkit::golden::RgbaImage {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(shot["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    concordia_testkit::golden::RgbaImage::from_png(&bytes).unwrap()
}

#[test]
fn gpu_skinning_golden() {
    if let Err(concordia_rhi::RhiError::NoDevice { reason }) = concordia_rhi_metal::new_headless() {
        assert!(
            !concordia_testkit::gpu_required(),
            "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("concordia.toml"),
        "[assets]\n\n[anim]\n\n[render]\n",
    )
    .unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fbx");
    for (from, to) in [
        ("skinned.fbx", "hero.fbx"),
        ("anim_stacks.fbx", "moves.fbx"),
    ] {
        std::fs::copy(fixtures.join(from), root.join(to)).unwrap();
    }
    let project = Project::load(root).unwrap();
    let mut config = EngineConfig::new(root);
    config.modules = project.modules().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();
    let mut ok = |method: &str, params: Value| {
        engine
            .call(s, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    };
    ok(
        "scene.new",
        json!({"path": "scenes/a.scene.ron", "name": "A", "actor": ACTOR}),
    );
    let mut import = |path: &str| {
        ok("asset.import", json!({"path": path, "actor": ACTOR}))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let hero = import("hero.fbx");
    let moves = import("moves.fbx");
    let made = ok(
        "prefab.instantiate",
        json!({"asset": format!("asset:{hero}"), "actor": ACTOR}),
    );
    let body = made["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| {
            ok("entity.get", json!({"id": e}))["components"]
                .get("Skinned")
                .is_some()
        })
        .expect("the instance has a skinned body")
        .clone();
    ok(
        "component.set",
        json!({
            "entity": body,
            "component": "AnimPlayer",
            "value": {"clip": format!("asset:{moves}#clip/Armature|Walk")},
            "actor": ACTOR,
        }),
    );
    // A camera to the side (the legs swing front to back), and a sun from the front left.
    let camera = json!({
        "Transform": {
            "translation": [2.6, 1.2, 0.8],
            "rotation": quat_looking([2.6, 1.2, 0.8], [0.0, 1.15, 0.0]),
            "scale": [1.0, 1.0, 1.0],
        },
        "Camera": concordia_tests::post_pin::post_off(json!({"exposure_ev100": 12.0})),
    });
    ok(
        "entity.spawn",
        json!({"components": camera, "actor": ACTOR}),
    );
    let sun = json!({
        "Transform": {
            "translation": [0.0, 0.0, 0.0],
            "rotation": quat_looking([0.0, 0.0, 0.0], [-0.5, -1.0, -0.7]),
            "scale": [1.0, 1.0, 1.0],
        },
        "DirectionalLight": {"color": [1.0, 1.0, 1.0], "illuminance_lux": 8000.0},
    });
    ok("entity.spawn", json!({"components": sun, "actor": ACTOR}));
    let shot = |ok: &mut dyn FnMut(&str, Value) -> Value, world: &str| {
        ok(
            "capture.screenshot",
            json!({"world": world, "width": 320, "height": 240}),
        )
    };
    let bind = decode(&shot(&mut ok, "edit"));
    // Mid-stride: the fixture's Walk swings by sin(t·τ), so 15 ticks at 60 Hz (0.25 s of the 1 s
    // clip) is its widest step; at 0.5 s every rotation is back at zero.
    ok("sim.step", json!({"ticks": 15}));
    let walking = shot(&mut ok, "play");
    assert_eq!(walking["sim_tick"], 15);
    let walking = decode(&walking);
    let moved = bind
        .pixels()
        .chunks(4)
        .zip(walking.pixels().chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        moved > 500,
        "the play world draws the pose, not the bind mesh ({moved} pixels)"
    );
    concordia_testkit::golden::assert_golden("anim", "gpu_skinning_walk", &walking);
}

/// A rotation whose -Z looks from `eye` toward `target` (Y up), as `[x, y, z, w]`.
fn quat_looking(eye: [f32; 3], target: [f32; 3]) -> [f32; 4] {
    use concordia_core::math::{Mat3, Quat, Vec3};
    let forward = (Vec3::from_array(target) - Vec3::from_array(eye)).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let rotation = Quat::from_mat3(&Mat3::from_cols(right, right.cross(forward), -forward));
    rotation.to_array()
}

/// An engine with `[assets]` and `[anim]`, the FBX character as `hero.fbx` and its actions as
/// `moves.fbx`, both imported, and one instance of the character.
struct Stage {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
    hero: String,
    moves: String,
    /// The instance's skinned entity.
    body: Value,
}

impl Stage {
    fn new() -> Self {
        Self::with("[assets]\n\n[anim]\n", Vec::new())
    }

    /// A stage with `manifest` and `extra` modules after the project's.
    fn with(manifest: &str, extra: Vec<std::sync::Arc<dyn concordia_api::EngineModule>>) -> Self {
        Self::configured(manifest, extra, |_| {})
    }

    /// [`Stage::with`], its engine config changed by `configure` first.
    fn configured(
        manifest: &str,
        extra: Vec<std::sync::Arc<dyn concordia_api::EngineModule>>,
        configure: impl FnOnce(&mut EngineConfig),
    ) -> Self {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/fbx");
        let mut stage = Self::empty_configured(
            manifest,
            extra,
            &[
                (fixtures.join("skinned.fbx"), "hero.fbx"),
                (fixtures.join("anim_stacks.fbx"), "moves.fbx"),
            ],
            configure,
        );
        stage.ok(
            "scene.new",
            json!({"path": "scenes/a.scene.ron", "name": "A", "actor": ACTOR}),
        );
        stage.hero = stage.import("hero.fbx");
        stage.moves = stage.import("moves.fbx");
        let hero = stage.hero.clone();
        stage.body = stage.instance(&hero);
        stage
    }

    /// An engine for a project with `manifest`, `extra` modules and `files` copied in
    /// (source, project path); nothing imported and no scene.
    fn empty(
        manifest: &str,
        extra: Vec<std::sync::Arc<dyn concordia_api::EngineModule>>,
        files: &[(std::path::PathBuf, &str)],
    ) -> Self {
        Self::empty_configured(manifest, extra, files, |_| {})
    }

    /// [`Stage::empty`], its engine config changed by `configure` first.
    fn empty_configured(
        manifest: &str,
        extra: Vec<std::sync::Arc<dyn concordia_api::EngineModule>>,
        files: &[(std::path::PathBuf, &str)],
        configure: impl FnOnce(&mut EngineConfig),
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        for (from, to) in files {
            let to = root.join(to);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(from, &to).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
        }
        let project = Project::load(root).unwrap();
        let mut config = EngineConfig::new(root);
        config.modules = project.modules().unwrap();
        config.modules.extend(extra);
        configure(&mut config);
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            _dir: dir,
            session,
            engine,
            hero: String::new(),
            moves: String::new(),
            body: Value::Null,
        }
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

    /// Instantiates `asset:<model>` and returns its topmost skinned entity (the one that plays;
    /// a model's other mesh parts are its children and follow its pose).
    fn instance(&mut self, model: &str) -> Value {
        let made = self.ok(
            "prefab.instantiate",
            json!({"asset": format!("asset:{model}"), "actor": ACTOR}),
        );
        let skinned: Vec<(Value, Value)> = made["entities"]
            .as_array()
            .unwrap()
            .clone()
            .into_iter()
            .filter_map(|e| {
                let got = self.ok("entity.get", json!({"id": e}))["components"].clone();
                got.get("Skinned")
                    .map(|_| (e, got.get("Parent").cloned().unwrap_or(Value::Null)))
            })
            .collect();
        skinned
            .iter()
            .find(|(_, parent)| !skinned.iter().any(|(e, _)| e == parent))
            .map(|(e, _)| e.clone())
            .expect("the instance has a skinned body")
    }

    /// Writes and imports `anim/<name>.animgraph.ron`; `{walk}` and `{idle}` name the clips.
    fn graph(&mut self, name: &str, text: &str) -> String {
        let clip = |n: &str| format!("asset:{}#clip/Armature|{n}", self.moves);
        let text = text
            .replace("{walk}", &clip("Walk"))
            .replace("{idle}", &clip("Idle"));
        let path = format!("anim/{name}.animgraph.ron");
        let root = self._dir.path();
        std::fs::create_dir_all(root.join("anim")).unwrap();
        std::fs::write(root.join(&path), text).unwrap();
        format!("asset:{}", self.import(&path))
    }

    fn play_get(&mut self, entity: &Value, component: &str) -> Value {
        self.ok(
            "component.get",
            json!({"entity": entity, "component": component, "world": "play"}),
        )["value"]
            .clone()
    }
}

const MOVES: &str = r#"(
    parameters: {"moving": Bool(false)},
    nodes: {
        "idle": Clip(clip: "{idle}"),
        "walk": Clip(clip: "{walk}"),
        "moves": StateMachine(
            states: {"idle": "idle", "walk": "walk"},
            start: "walk",
            transitions: [
                (from: "walk", to: "idle", xfade: 0.25),
                (from: "idle", to: "walk", advance: Auto, condition: Some("moving")),
            ],
        ),
    },
    root: "moves",
)"#;

#[test]
fn anim_graph_plays_an_imported_character_through_sim_step() {
    let mut stage = Stage::new();
    let graph = stage.graph("moves", MOVES);
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer", "value": {"graph": graph}, "actor": ACTOR}),
    );
    // A twin playing Walk as a clip: the graph's walk state must pose it identically.
    let hero = stage.ok("entity.get", json!({"id": body}))["components"]["Skinned"]["skin"]
        .as_str()
        .unwrap()
        .split('#')
        .next()
        .unwrap()
        .trim_start_matches("asset:")
        .to_owned();
    let twin = stage.instance(&hero);
    let walk = format!("asset:{}#clip/Armature|Walk", stage.moves);
    stage.ok(
        "component.set",
        json!({"entity": twin, "component": "AnimPlayer", "value": {"clip": walk}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 30}));
    let pose = stage.play_get(&body, "Pose");
    assert_eq!(pose["bones"].as_array().map(Vec::len), Some(7), "{pose}");
    assert_eq!(
        pose,
        stage.play_get(&twin, "Pose"),
        "the walk state is the Walk clip"
    );
    let state = stage.play_get(&body, "AnimGraphState");
    assert_eq!(state["nodes"].as_array().map(Vec::len), Some(3), "{state}");

    let edit = stage.ok("entity.get", json!({"id": body}));
    assert!(
        edit["components"].get("AnimGraphState").is_none()
            && edit["components"].get("Pose").is_none(),
        "play never writes the edit world"
    );
}

#[test]
fn graph_parameters_set_by_component_patch_take_effect_next_tick() {
    let mut stage = Stage::new();
    let graph = stage.graph("moves", MOVES);
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer", "value": {"graph": graph}, "actor": ACTOR}),
    );
    // Node order is by name (idle, moves, walk); the machine's states too (idle 0, walk 1).
    let current =
        |stage: &mut Stage| stage.play_get(&body, "AnimGraphState")["nodes"][1]["current"].clone();
    stage.ok("sim.step", json!({"ticks": 5}));
    assert_eq!(current(&mut stage), 1, "starts in walk");

    stage.ok(
        "component.patch",
        json!({"entity": body, "component": "AnimGraphPlayer", "patch": {"travel": {"moves": "idle"}}, "world": "play", "actor": ACTOR}),
    );
    let pose = stage.play_get(&body, "Pose");
    assert_eq!(current(&mut stage), 1, "nothing changes until a tick runs");
    stage.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(current(&mut stage), 0, "the next tick travels to idle");
    assert_ne!(stage.play_get(&body, "Pose"), pose);
    let player = stage.play_get(&body, "AnimGraphPlayer");
    assert_eq!(
        player["travel"],
        json!({}),
        "the request was consumed: {player}"
    );

    stage.ok("sim.step", json!({"ticks": 20}));
    stage.ok(
        "component.patch",
        json!({"entity": body, "component": "AnimGraphPlayer", "patch": {"bools": {"moving": true}}, "world": "play", "actor": ACTOR}),
    );
    assert_eq!(current(&mut stage), 0);
    stage.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(
        current(&mut stage),
        1,
        "moving takes the auto transition next tick"
    );
    let edit = stage.ok(
        "component.get",
        json!({"entity": body, "component": "AnimGraphPlayer"}),
    );
    assert_eq!(
        edit["value"]["bools"],
        json!({}),
        "the edit world keeps its value"
    );
}

/// A transition node auto-advancing from `walk` to `idle` (M13 13.4).
const ADVANCING: &str = r#"(
    version: 2,
    parameters: {"pick": Int(0)},
    nodes: {
        "idle": Clip(clip: "{idle}"),
        "walk": Clip(clip: "{walk}"),
        "pick": Transition(
            inputs: [(node: "walk", auto_advance: true), (node: "idle")],
            select: "pick",
        ),
    },
    root: "pick",
)"#;

#[test]
fn auto_advance_writes_select_and_inspect_reports_the_pending_input() {
    let mut stage = Stage::new();
    let graph = stage.graph("advancing", ADVANCING);
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer", "value": {"graph": graph}, "actor": ACTOR}),
    );
    let transition = |stage: &mut Stage| {
        stage.ok("anim.inspect", json!({"entity": body}))["graph"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == "pick")
            .cloned()
            .unwrap()
    };
    // Walk plays once (a loop's wrap ends it, by default); then the node asks for idle.
    stage.ok("sim.step", json!({"ticks": 1}));
    let mut ticks = 1;
    while transition(&mut stage)["pending"].is_null() {
        assert!(ticks < 600, "walk never advanced");
        stage.ok("sim.step", json!({"ticks": 1}));
        ticks += 1;
    }
    assert!(ticks > 1, "after one play, not at once");
    let node = transition(&mut stage);
    assert_eq!(
        (&node["current"], &node["pending"]),
        (&json!("walk"), &json!("idle")),
        "{node}"
    );
    let player = stage.play_get(&body, "AnimGraphPlayer");
    assert_eq!(
        player["ints"],
        json!({"pick": 1}),
        "written back to select: {player}"
    );

    stage.ok("sim.step", json!({"ticks": 1}));
    let node = transition(&mut stage);
    assert_eq!(
        (&node["current"], &node["pending"]),
        (&json!("idle"), &Value::Null),
        "{node}"
    );
    stage.ok("sim.step", json!({"ticks": 60}));
    assert_eq!(
        transition(&mut stage)["current"],
        "idle",
        "idle doesn't advance"
    );
}

#[test]
fn inspect_reports_each_one_shots_mix() {
    // M13 13.3b: `anim.inspect` reports a one-shot's `mix`, and no mix for other nodes.
    let mut stage = Stage::new();
    let graph = stage.graph(
        "shots",
        r#"(
            version: 2,
            parameters: {"fire": Trigger},
            nodes: {
                "idle": Clip(clip: "{idle}"),
                "walk": Clip(clip: "{walk}"),
                "stride": Clip(clip: "{walk}"),
                "added": OneShot(base: "idle", shot: "walk", request: "fire", mix: Add),
                "blended": OneShot(base: "added", shot: "stride", request: "fire"),
            },
            root: "blended",
        )"#,
    );
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer", "value": {"graph": graph}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let seen = stage.ok("anim.inspect", json!({"entity": body}));
    let mix = |name: &str| {
        seen["graph"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .unwrap_or_else(|| panic!("no node {name}: {seen}"))["mix"]
            .clone()
    };
    assert_eq!(mix("added"), json!("Add"));
    assert_eq!(mix("blended"), json!("Blend"));
    assert_eq!(mix("idle"), Value::Null, "clips have no mix");
}

#[test]
fn inspect_reports_a_machines_remaining_time() {
    // M13 13.6b: `anim.inspect` reports a state machine's `remaining`, the seconds left in its
    // current state's cycle (Unreal's "time remaining"), and none for other nodes.
    let mut stage = Stage::new();
    let graph = stage.graph("moves", MOVES);
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer", "value": {"graph": graph}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 10}));
    let seen = stage.ok("anim.inspect", json!({"entity": body}));
    let node = |name: &str| {
        seen["graph"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .cloned()
            .unwrap_or_else(|| panic!("no node {name}: {seen}"))
    };
    let walk = node("walk");
    let (time, duration) = (
        walk["clip"]["time"].as_f64().unwrap(),
        walk["clip"]["duration"].as_f64().unwrap(),
    );
    assert!(
        (time - 10.0 / 60.0).abs() < 1e-5,
        "ten ticks into walk: {walk}"
    );
    let remaining = node("moves")["remaining"]
        .as_f64()
        .unwrap_or_else(|| panic!("a machine reports remaining: {seen}"));
    assert!(
        (remaining - (duration - time)).abs() < 1e-5,
        "{remaining} s left of walk's {duration} s at {time} s"
    );
    // Node order is by name (idle, moves, walk).
    let state = stage.play_get(&body, "AnimGraphState");
    assert_eq!(node("moves")["remaining"], state["nodes"][1]["remaining"]);
    assert_eq!(walk["remaining"], Value::Null, "clips have no remaining");
    assert_eq!(node("idle")["remaining"], Value::Null);

    // Only machines report it, even when another node's state holds one (a state edited in the
    // play world; evaluation never writes it there); a machine whose time left is unknown reports
    // none, not 0.
    let mut nodes = state["nodes"].clone();
    nodes[2]["remaining"] = json!(5.0);
    nodes[1]["remaining"] = Value::Null;
    stage.ok(
        "component.patch",
        json!({"entity": body, "component": "AnimGraphState", "patch": {"nodes": nodes}, "world": "play", "actor": ACTOR}),
    );
    assert_eq!(
        stage.play_get(&body, "AnimGraphState")["nodes"][2]["remaining"],
        json!(5.0),
        "the walk clip's state holds a stale remaining"
    );
    let seen = stage.ok("anim.inspect", json!({"entity": body}));
    let walk = seen["graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "walk")
        .cloned()
        .unwrap();
    assert_eq!(
        walk["remaining"],
        Value::Null,
        "a clip never reports it: {walk}"
    );
    let moves = seen["graph"]["nodes"][1].clone();
    assert_eq!(moves["name"], "moves");
    assert_eq!(moves["remaining"], Value::Null, "unknown, not 0: {moves}");
}

/// A test-only module: when a body receives an `AnimEvent` named "step", its `Name` gains
/// " stepped" (gameplay receiving an animation event, as a real game's processor would).
#[derive(Debug)]
struct StepListener;

impl concordia_api::EngineModule for StepListener {
    fn name(&self) -> &'static str {
        "test-steps"
    }

    fn start_play(
        &self,
        _: &mut concordia_terra::World,
    ) -> Result<concordia_api::PlaySetup, concordia_api::ApiError> {
        use concordia_anim::AnimEvent;
        use concordia_scene::builtin::Name;
        use concordia_terra::{Phase, SystemCtx, View, processor};
        let mut setup = concordia_api::PlaySetup::default();
        setup.schedule.add_processor(
            processor("test.steps", Phase::PostPhysics)
                .receives::<AnimEvent>()
                .writes::<Name>()
                .run(|view: &mut View<'_>, _: &SystemCtx<'_>| {
                    let targets: Vec<_> = view
                        .signals::<AnimEvent>()
                        .unwrap()
                        .iter()
                        .filter(|(_, e)| e.name == "step")
                        .map(|(id, _)| *id)
                        .collect();
                    let names = view.query::<&mut Name>().unwrap();
                    names.for_each_of(&targets, |_, name| name.0.push_str(" stepped"));
                }),
        );
        Ok(setup)
    }
}

/// `id`'s world matrix in the play world, from its `Transform` and its parents'.
fn play_world_matrix(stage: &mut Stage, id: &Value) -> concordia_core::math::Mat4 {
    use concordia_core::math::{Mat4, Quat, Vec3};
    let mut m = Mat4::IDENTITY;
    let mut at = id.clone();
    loop {
        let t = stage.play_get(&at, "Transform");
        let v = |k: &str| -> Vec<f32> {
            t[k].as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap() as f32)
                .collect()
        };
        let (tr, r, s) = (v("translation"), v("rotation"), v("scale"));
        let local = Mat4::from_scale_rotation_translation(
            Vec3::from_slice(&s),
            Quat::from_slice(&r),
            Vec3::from_slice(&tr),
        );
        m = local * m;
        let got = stage.ok("entity.get", json!({"id": at, "world": "play"}));
        match got["components"].get("Parent") {
            Some(parent) => at = parent.clone(),
            None => return m,
        }
    }
}

#[test]
fn imported_character_raises_an_event_and_moves_an_attached_item() {
    let mut stage = Stage::with(
        "[assets]\n\n[anim]\n",
        vec![std::sync::Arc::new(StepListener)],
    );
    // Author a "step" at 0.25 s of Walk in the moves file's import settings, then re-import.
    let sidecar = stage._dir.path().join("moves.fbx.import.ron");
    let text = std::fs::read_to_string(&sidecar).unwrap();
    let events =
        r#"settings: {"clip_events": {"Armature|Walk": [{"time": 0.25, "name": "step"}]}}"#;
    std::fs::write(&sidecar, text.replace(NEW_MODEL_SETTINGS, events)).unwrap();
    assert_eq!(stage.import("moves.fbx"), stage.moves, "same asset");
    let body = stage.body.clone();
    let walk = format!("asset:{}#clip/Armature|Walk", stage.moves);
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimPlayer", "value": {"clip": walk}, "actor": ACTOR}),
    );
    // A sword attachment on the body (its bone set once the bones are known) holding a blade.
    let identity = json!({"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]});
    let sword = stage.ok(
        "entity.spawn",
        json!({"components": {"Transform": identity, "Parent": body}, "actor": ACTOR}),
    )["id"]
        .clone();
    let blade_local = json!({"translation": [0.0, 0.3, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]});
    let blade = stage.ok(
        "entity.spawn",
        json!({"components": {"Transform": blade_local, "Parent": sword}, "actor": ACTOR}),
    )["id"]
        .clone();
    let original_name = stage.play_name_or_edit(&body);

    stage.ok("sim.step", json!({"ticks": 1}));
    let seen = stage.ok("anim.inspect", json!({"entity": body}));
    assert_eq!(
        seen["clip"]["events"],
        json!([{"name": "step", "time": 0.25, "frame": 6.0}]),
        "the event, in frames at 24 fps"
    );
    let bones = seen["bones"].as_array().unwrap().clone();
    let (index, bone) = bones
        .iter()
        .enumerate()
        .rfind(|(_, b)| !b["parent"].is_null())
        .map(|(i, b)| (i, b["name"].as_str().unwrap().to_owned()))
        .unwrap();
    stage.ok(
        "component.set",
        json!({"entity": sword, "component": "BoneAttachment", "value": {"bone": bone}, "world": "play", "actor": ACTOR}),
    );
    let blade_before = play_world_matrix(&mut stage, &blade);

    // Step until the event is raised (pending), then once more until it is delivered.
    let mut raised_at = None;
    for tick in 2..=30 {
        stage.ok("sim.step", json!({"ticks": 1}));
        let pending = stage.ok("anim.inspect", json!({"entity": body}))["pending_events"].clone();
        if pending.as_array().is_some_and(|p| !p.is_empty()) {
            assert_eq!(pending[0]["name"], "step", "{pending}");
            assert_eq!(pending[0]["clip"], json!(walk));
            raised_at = Some(tick);
            break;
        }
    }
    let raised_at = raised_at.expect("the step is raised");
    assert!(
        (15..=16).contains(&raised_at),
        "0.25 s at 60 Hz: tick {raised_at}"
    );
    assert_eq!(
        stage.play_get(&body, "Name"),
        json!(original_name),
        "not delivered yet"
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    assert_eq!(
        stage.play_get(&body, "Name"),
        json!(format!("{original_name} stepped")),
        "gameplay received it on the next tick"
    );

    // The sword sits on its bone: its world matrix is the bone's world transform.
    let seen = stage.ok("anim.inspect", json!({"entity": body}));
    let world = &seen["bones"][index]["world"];
    let at = |v: &Value| -> Vec<f32> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap() as f32)
            .collect()
    };
    let sword_world = play_world_matrix(&mut stage, &sword);
    let (_, _, sword_at) = sword_world.to_scale_rotation_translation();
    let bone_at = concordia_core::math::Vec3::from_slice(&at(&world["translation"]));
    assert!(
        (sword_at - bone_at).abs().max_element() < 1e-4,
        "{sword_at} vs {bone_at}"
    );
    let blade_after = play_world_matrix(&mut stage, &blade);
    assert_ne!(blade_before, blade_after, "the blade moved with the bone");
    let edit = stage.ok("entity.get", json!({"id": sword}));
    assert!(
        edit["components"].get("BoneAttachment").is_none(),
        "set in play only"
    );
}

impl Stage {
    /// `id`'s `Name` in the edit world (the play world copies it at the first tick).
    fn play_name_or_edit(&mut self, id: &Value) -> String {
        self.ok("component.get", json!({"entity": id, "component": "Name"}))["value"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

#[test]
fn skeleton_overlay_golden() {
    if let Err(concordia_rhi::RhiError::NoDevice { reason }) = concordia_rhi_metal::new_headless() {
        assert!(
            !concordia_testkit::gpu_required(),
            "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
        );
        return;
    }
    let mut stage = Stage::with("[assets]\n\n[anim]\n\n[render]\n", Vec::new());
    let body = stage.body.clone();
    let walk = format!("asset:{}#clip/Armature|Walk", stage.moves);
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimPlayer", "value": {"clip": walk}, "actor": ACTOR}),
    );
    let camera = json!({
        "Transform": {
            "translation": [2.6, 1.2, 0.8],
            "rotation": quat_looking([2.6, 1.2, 0.8], [0.0, 1.15, 0.0]),
            "scale": [1.0, 1.0, 1.0],
        },
        "Camera": concordia_tests::post_pin::post_off(json!({"exposure_ev100": 12.0})),
    });
    stage.ok(
        "entity.spawn",
        json!({"components": camera, "actor": ACTOR}),
    );
    let sun = json!({
        "Transform": {
            "translation": [0.0, 0.0, 0.0],
            "rotation": quat_looking([0.0, 0.0, 0.0], [-0.5, -1.0, -0.7]),
            "scale": [1.0, 1.0, 1.0],
        },
        "DirectionalLight": {"color": [1.0, 1.0, 1.0], "illuminance_lux": 8000.0},
    });
    stage.ok("entity.spawn", json!({"components": sun, "actor": ACTOR}));
    // Mid-stride (0.25 s), the skeleton drawn over the body and the body selected (posed box).
    stage.ok("sim.step", json!({"ticks": 15}));
    let shot = |stage: &mut Stage, overlays: bool| {
        decode(&stage.ok(
            "capture.screenshot",
            json!({"world": "play", "width": 320, "height": 240, "overlays": overlays}),
        ))
    };
    stage.ok(
        "viewport.overlays",
        json!({"skeleton": true, "selection": [body]}),
    );
    let plain = shot(&mut stage, false);
    let drawn = shot(&mut stage, true);
    let changed = plain
        .pixels()
        .chunks(4)
        .zip(drawn.pixels().chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        changed > 200,
        "the overlay draws bones and a box ({changed} pixels)"
    );
    concordia_testkit::golden::assert_golden("anim", "skeleton_overlay_walk", &drawn);
}

#[test]
fn inspected_bones_at_rest_sit_on_the_imported_bone_entities() {
    let mut stage = Stage::new();
    let body = stage.body.clone();
    // Move the whole instance so the entity's world matrix matters.
    let mut root = body.clone();
    loop {
        let got = stage.ok("entity.get", json!({"id": root}));
        match got["components"].get("Parent") {
            Some(parent) => root = parent.clone(),
            None => break,
        }
    }
    stage.ok(
        "component.patch",
        json!({"entity": root, "component": "Transform", "patch": {"translation": [3.0, 0.0, -2.0]}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let seen = stage.ok("anim.inspect", json!({"entity": body}));
    // Every entity of the scene with a bone's name: its world position is the bone's.
    let named = stage.ok(
        "query.run",
        json!({"with": ["Name", "Transform"], "world": "play"}),
    );
    let ids: Vec<Value> = named["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].clone())
        .collect();
    let mut matched = 0;
    for bone in seen["bones"].as_array().unwrap() {
        let name = bone["name"].clone();
        for id in &ids {
            let entity = stage.ok("entity.get", json!({"id": id, "world": "play"}));
            if entity["components"]["Name"] != name {
                continue;
            }
            let at = play_world_matrix(&mut stage, id)
                .transform_point3(concordia_core::math::Vec3::ZERO);
            let want: Vec<f32> = bone["world"]["translation"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_f64().unwrap() as f32)
                .collect();
            let want = concordia_core::math::Vec3::from_slice(&want);
            assert!(
                (at - want).abs().max_element() < 1e-3,
                "{name}: {at} vs {want}"
            );
            matched += 1;
        }
    }
    assert_eq!(matched, 7, "every bone has its entity");
}

/// Whether a Metal device exists; without one, `CONCORDIA_REQUIRE_GPU=1` fails the test.
fn has_gpu() -> bool {
    match concordia_rhi_metal::new_headless() {
        Err(concordia_rhi::RhiError::NoDevice { reason }) => {
            assert!(
                !concordia_testkit::gpu_required(),
                "CONCORDIA_REQUIRE_GPU=1 but no device: {reason}"
            );
            false
        }
        _ => true,
    }
}

#[test]
fn capture_skeleton_draws_posed_bones_without_the_editor_overlays() {
    if !has_gpu() {
        return;
    }
    let mut stage = Stage::with("[assets]\n\n[anim]\n\n[render]\n", Vec::new());
    let body = stage.body.clone();
    let walk = format!("asset:{}#clip/Armature|Walk", stage.moves);
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimPlayer", "value": {"clip": walk}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 15}));
    let view = json!({"eye": [2.6, 1.2, 0.8], "target": [0.0, 1.15, 0.0], "projection": {"Perspective": {"fov_y": 0.8, "near": 0.1, "far": 50.0}}});
    let shot = |stage: &mut Stage, extra: Value| {
        let mut params = json!({"world": "play", "width": 160, "height": 120, "view": view});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        decode(&stage.ok("capture.screenshot", params))
    };
    let plain = shot(&mut stage, json!({}));
    let bones = shot(&mut stage, json!({"skeleton": true}));
    let changed = plain
        .pixels()
        .chunks(4)
        .zip(bones.pixels().chunks(4))
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 100, "the bones are drawn ({changed} pixels)");
    assert_eq!(
        shot(&mut stage, json!({"overlays": true})),
        plain,
        "the editor draws no overlays yet"
    );
    stage.ok("viewport.overlays", json!({"skeleton": true}));
    assert_eq!(
        shot(&mut stage, json!({"overlays": true})),
        bones,
        "the same bones the editor's skeleton overlay draws"
    );
    assert_eq!(
        shot(&mut stage, json!({"overlays": true, "skeleton": true})),
        bones,
        "drawn once"
    );
    // The flag adds the bones to whatever the editor draws; it never replaces it.
    stage.ok("viewport.overlays", json!({"selection": [body]}));
    let boxed = shot(&mut stage, json!({"overlays": true}));
    assert_ne!(boxed, plain, "the selection box is drawn");
    let both = shot(&mut stage, json!({"overlays": true, "skeleton": true}));
    assert_ne!(both, boxed, "the bones are added");
    assert_ne!(both, bones, "the selection box is kept");
    let edit = stage.ok(
        "capture.screenshot",
        json!({"width": 160, "height": 120, "view": view, "skeleton": true}),
    );
    assert_eq!(
        decode(&edit).pixels().len(),
        160 * 120 * 4,
        "the edit world has no poses, so nothing is drawn, and nothing fails"
    );
}

/// A test-only module: every `AnimEvent` a body receives appends " <name>" to its `Name`
/// (gameplay receiving animation events, as a real game's processor would).
#[derive(Debug)]
struct EventLog;

impl concordia_api::EngineModule for EventLog {
    fn name(&self) -> &'static str {
        "test-event-log"
    }

    fn start_play(
        &self,
        _: &mut concordia_terra::World,
    ) -> Result<concordia_api::PlaySetup, concordia_api::ApiError> {
        use concordia_anim::AnimEvent;
        use concordia_scene::builtin::Name;
        use concordia_terra::{Phase, SystemCtx, View, processor};
        let mut setup = concordia_api::PlaySetup::default();
        setup.schedule.add_processor(
            processor("test.event_log", Phase::PostPhysics)
                .receives::<AnimEvent>()
                .writes::<Name>()
                .run(|view: &mut View<'_>, _: &SystemCtx<'_>| {
                    let mut heard = std::collections::BTreeMap::<_, String>::new();
                    for (id, e) in view.signals::<AnimEvent>().unwrap().iter() {
                        let log = heard.entry(*id).or_default();
                        log.push(' ');
                        log.push_str(&e.name);
                    }
                    let targets: Vec<_> = heard.keys().copied().collect();
                    let names = view.query::<&mut Name>().unwrap();
                    names.for_each_of(&targets, |id, name| name.0.push_str(&heard[&id]));
                }),
        );
        Ok(setup)
    }
}

/// The original fixture character (M2 2.4.5): its FBX (`tools/fixtures/make_fbx.py`), the
/// sidecar with its clip events, and its graph.
fn character_fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/character")
        .join(name)
}

/// What the test asks of the graph before a tick (one-tick requests through play-world patches).
fn character_request(tick: u32) -> Option<Value> {
    match tick {
        31 => Some(json!({"travel": {"moves": "walk"}})),
        81 => Some(json!({"travel": {"moves": "attack"}})),
        150 => Some(json!({"triggers": ["hurt"]})),
        180 => Some(json!({"travel": {"moves": "death"}})),
        _ => None,
    }
}

/// The state the machine is in after the tick (hand-computed; see the plan's 2.4.5 table). The
/// `AtEnd` returns to idle fire 0.1 s (their cross-fade, 6 ticks) before the clip ends (M13
/// 13.1b, ADR-0282 point 6): attack at 113, not 119; hit at 167, not 173.
const CHARACTER_STATES: [(u32, &str); 15] = [
    (1, "idle"),
    (30, "idle"),
    (31, "walk"),
    (80, "walk"),
    (81, "attack"),
    (112, "attack"),
    (113, "idle"),
    (149, "idle"),
    (150, "hit"),
    (166, "hit"),
    (167, "idle"),
    (179, "idle"),
    (180, "death"),
    (260, "death"),
    (300, "death"),
];

/// Every event the character raises through tick 300 (a looping death would fall again at 280).
const CHARACTER_EVENTS: [(u32, &str, &str); 8] = [
    (28, "breathe", "idle"),
    (43, "step_left", "walk"),
    (73, "step_right", "walk"),
    (98, "swing", "attack"),
    (140, "breathe", "idle"),
    (152, "flinch", "hit"),
    (212, "fall", "death"),
    (247, "land", "death"),
];

/// The clip each state plays.
fn character_clip(state: &str) -> &'static str {
    match state {
        "idle" => "Idle",
        "walk" => "Walk",
        "attack" => "Attack",
        "hit" => "Hit",
        "death" => "Death",
        other => panic!("no state {other}"),
    }
}

#[test]
fn fixture_character_plays_its_states_through_the_graph() {
    let gpu = has_gpu();
    let manifest = match gpu {
        true => "[assets]\n\n[anim]\n\n[render]\n",
        false => "[assets]\n\n[anim]\n",
    };
    let mut stage = Stage::empty(
        manifest,
        vec![std::sync::Arc::new(EventLog)],
        &[
            (
                character_fixture("character.fbx"),
                "assets/models/character.fbx",
            ),
            (
                character_fixture("character.fbx.import.ron"),
                "assets/models/character.fbx.import.ron",
            ),
            (
                character_fixture("character.animgraph.ron"),
                "assets/anim/character.animgraph.ron",
            ),
        ],
    );
    let sidecar =
        concordia_assets::Sidecar::read(&character_fixture("character.fbx.import.ron")).unwrap();
    let text = std::fs::read_to_string(character_fixture("character.animgraph.ron")).unwrap();
    let canonical =
        concordia_assets::write_animgraph(&concordia_assets::read_animgraph(&text).unwrap())
            .unwrap();
    // The fixture stays version 1 text (M13 13.1): the M13 gate migrates it. It is canonical v1,
    // so it is the canonical v2 text without the fields version 2 added, and without the clips'
    // `start_position` at its default (M21 21.25, always written).
    let v1: String = canonical
        .lines()
        .filter(|l| {
            let l = l.trim_start();
            let v2 = [
                "break_loop_at_end:",
                "expression:",
                "max_transitions_per_tick:",
            ];
            !v2.iter().any(|f| l.starts_with(f))
                && l != "trigger_time: None,"
                && l != "version: 2,"
                && l != "start_position: 0.0,"
        })
        .map(|l| format!("{l}\n"))
        .collect();
    assert_eq!(text, v1, "the fixture graph is canonical version 1 text");
    let model = stage.import("assets/models/character.fbx");
    assert_eq!(model, sidecar.id.to_string(), "the sidecar fixes the id");
    let graph = format!(
        "asset:{}",
        stage.import("assets/anim/character.animgraph.ron")
    );
    stage.ok(
        "scene.new",
        json!({"path": "assets/anim/previews/character.scene.ron", "name": "Character preview", "actor": ACTOR}),
    );
    let body = stage.instance(&model);
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer", "value": {"graph": graph}, "actor": ACTOR}),
    );
    if gpu {
        let sun = json!({
            "Transform": {
                "translation": [0.0, 0.0, 0.0],
                "rotation": quat_looking([0.0, 0.0, 0.0], [-0.4, -1.0, -0.6]),
                "scale": [1.0, 1.0, 1.0],
            },
            "DirectionalLight": {"color": [1.0, 1.0, 1.0], "illuminance_lux": 64000.0},
        });
        stage.ok("entity.spawn", json!({"components": sun, "actor": ACTOR}));
    }
    let original = stage.play_name_or_edit(&body);

    let mut raised = Vec::new();
    let mut panels = Vec::new();
    for tick in 1..=300u32 {
        if let Some(patch) = character_request(tick) {
            stage.ok(
                "component.patch",
                json!({"entity": body, "component": "AnimGraphPlayer", "patch": patch, "world": "play", "actor": ACTOR}),
            );
        }
        stage.ok("sim.step", json!({"ticks": 1}));
        let seen = stage.ok("anim.inspect", json!({"entity": body}));
        for event in seen["pending_events"].as_array().unwrap() {
            raised.push((tick, event.clone()));
        }
        if let Some((_, state)) = CHARACTER_STATES.iter().find(|(t, _)| *t == tick) {
            let machine = seen["graph"]["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["name"] == "moves")
                .unwrap_or_else(|| panic!("no machine: {seen}"));
            assert_eq!(machine["current"], *state, "tick {tick}: {machine}");
        }
        if gpu && CHARACTER_EVENTS.iter().any(|(t, ..)| *t == tick) {
            panels.push(decode(&stage.ok(
                "capture.screenshot",
                json!({"world": "play", "width": 160, "height": 240, "view": character_view(), "skeleton": true}),
            )));
        }
    }
    let expected: Vec<(u32, Value)> = CHARACTER_EVENTS
        .iter()
        .map(|(tick, name, state)| {
            let clip = format!("asset:{model}#clip/Character|{}", character_clip(state));
            (
                *tick,
                json!({"name": name, "clip": clip, "node": state, "weight": 1.0}),
            )
        })
        .collect();
    let got: Vec<(u32, Value)> = raised
        .iter()
        .map(|(tick, e)| {
            let mut e = e.clone();
            e.as_object_mut().unwrap().remove("time");
            (*tick, e)
        })
        .collect();
    assert_eq!(got, expected, "every event, once, on its tick");
    assert_eq!(
        stage.play_get(&body, "Name"),
        json!(format!(
            "{original} breathe step_left step_right swing breathe flinch fall land"
        )),
        "gameplay received each event on the tick after it was raised"
    );
    if gpu {
        // One panel per state, at its first event (idle, walk, attack, hit, death).
        let firsts = [0, 1, 3, 5, 7];
        let strip = side_by_side(&firsts.map(|i| &panels[i]));
        concordia_testkit::golden::assert_golden("anim", "fixture_character_states", &strip);
    }
}

/// The preview camera: a front three-quarter view (the character faces +Z), standing or fallen.
fn character_view() -> Value {
    json!({"eye": [2.4, 1.5, 3.4], "target": [0.0, 0.8, -0.3], "projection": {"Perspective": {"fov_y": 0.75, "near": 0.1, "far": 50.0}}})
}

/// `images` (equal heights) placed left to right.
fn side_by_side(
    images: &[&concordia_testkit::golden::RgbaImage],
) -> concordia_testkit::golden::RgbaImage {
    let height = images[0].height();
    let width: u32 = images.iter().map(|i| i.width()).sum();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for row in 0..height as usize {
        for image in images {
            let stride = image.width() as usize * 4;
            pixels.extend_from_slice(&image.pixels()[row * stride..(row + 1) * stride]);
        }
    }
    concordia_testkit::golden::RgbaImage::new(width, height, pixels).unwrap()
}

/// A new model sidecar's settings block (the model settings left to the project, ADR-0102).
const NEW_MODEL_SETTINGS: &str = "settings: {\n        \"emissive_reference_ev100\": None,\n        \"meshlets\": \"auto\",\n    }";

/// A device factory on the backend under test (`CONCORDIA_BACKEND`, else the platform's), or
/// `None` (skip) without a device unless one is required.
pub(crate) fn device_factory() -> Option<concordia_render::DeviceFactory> {
    let backend = concordia_rhi_select::choose_from_env(Default::default())
        .expect("a valid CONCORDIA_BACKEND");
    match concordia_rhi_select::new_headless(backend) {
        Err(concordia_rhi::RhiError::NoDevice { reason }) => {
            assert!(
                !concordia_testkit::device_required(backend),
                "a {backend:?} device is required but missing: {reason}"
            );
            None
        }
        _ => Some(std::sync::Arc::new(move || {
            concordia_rhi_select::new_headless(backend)
        })),
    }
}

/// A pose source (M12 12.6a, R3) holding one entity's pose, its generation bumped per change,
/// counting the questions it is asked.
#[derive(Debug, Default)]
struct HeldPose {
    held: std::sync::Mutex<Option<(concordia_core::id::EntityId, concordia_anim::SourcedPose)>>,
    generation: std::sync::atomic::AtomicU64,
    asked: std::sync::atomic::AtomicUsize,
}

impl HeldPose {
    fn hold(&self, entity: concordia_core::id::EntityId, pose: concordia_anim::SourcedPose) {
        *self.held.lock().unwrap() = Some((entity, pose));
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl concordia_anim::PoseSource for HeldPose {
    fn pose(
        &self,
        _: &concordia_terra::World,
        entity: concordia_core::id::EntityId,
    ) -> Option<concordia_anim::SourcedPose> {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let held = self.held.lock().unwrap();
        held.as_ref()
            .filter(|(id, _)| *id == entity)
            .map(|(_, pose)| pose.clone())
    }

    fn generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A stage whose renderer asks `source` (if any) for edit-world poses, lit by a sun.
fn source_stage(
    factory: concordia_render::DeviceFactory,
    source: Option<std::sync::Arc<HeldPose>>,
) -> Stage {
    let compiler = std::sync::Arc::new(concordia_testkit::shaders::shader_compiler());
    let render = concordia_render::RenderModule::new(factory, compiler);
    let render = match source {
        Some(source) => render.with_pose_source(source),
        None => render,
    };
    let mut stage = Stage::with("[assets]\n\n[anim]\n", vec![std::sync::Arc::new(render)]);
    let sun = json!({
        "Transform": {
            "translation": [0.0, 0.0, 0.0],
            "rotation": quat_looking([0.0, 0.0, 0.0], [-0.5, -1.0, -0.7]),
            "scale": [1.0, 1.0, 1.0],
        },
        "DirectionalLight": {"color": [1.0, 1.0, 1.0], "illuminance_lux": 8000.0},
    });
    stage.ok("entity.spawn", json!({"components": sun, "actor": ACTOR}));
    // A camera pinned post-off (ADR-0345): the side shots are free views that copy its post
    // settings, so the edit and play views compare without auto-exposure adapting apart.
    let camera = json!({
        "Transform": {"translation": [0.0, 1.0, 5.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
        "Camera": serde_json::to_value(concordia_render::Camera::reference()).unwrap(),
    });
    stage.ok(
        "entity.spawn",
        json!({"components": camera, "actor": ACTOR}),
    );
    stage
}

/// A 160 × 120 capture of `world` from the side of the character.
fn side_shot(stage: &mut Stage, world: &str) -> concordia_testkit::golden::RgbaImage {
    let view = json!({"eye": [2.6, 1.2, 0.8], "target": [0.0, 1.15, 0.0], "projection": {"Perspective": {"fov_y": 0.8, "near": 0.1, "far": 50.0}}});
    decode(&stage.ok(
        "capture.screenshot",
        json!({"world": world, "width": 160, "height": 120, "view": view}),
    ))
}

/// Pixels that differ between two captures of one size.
pub(crate) fn pixels_differing(
    a: &concordia_testkit::golden::RgbaImage,
    b: &concordia_testkit::golden::RgbaImage,
) -> usize {
    a.pixels()
        .chunks(4)
        .zip(b.pixels().chunks(4))
        .filter(|(a, b)| a != b)
        .count()
}

/// The body's skeleton, from the project's assets, and a pose bending every bone but the root.
fn bent_pose(stage: &mut Stage) -> concordia_anim::SourcedPose {
    let skin: concordia_assets::AssetRef = serde_json::from_value(
        stage.ok(
            "component.get",
            json!({"entity": stage.body, "component": "Skinned"}),
        )["value"]["skin"]
            .clone(),
    )
    .unwrap();
    let (registry, db) = stage
        .engine
        .registry_and_state_mut::<concordia_assets::AssetDb>();
    let skeleton = concordia_anim::load_skeleton(db.unwrap(), registry, &skin).unwrap();
    let mut pose = skeleton.rest_pose();
    for bone in pose.bones.iter_mut().skip(1) {
        bone.rotation *= concordia_core::math::Quat::from_rotation_x(0.6);
    }
    concordia_anim::SourcedPose {
        skeleton: std::sync::Arc::new(skeleton),
        pose,
    }
}

#[test]
fn edit_view_uses_the_pose_source() {
    let Some(factory) = device_factory() else {
        return;
    };
    let source = std::sync::Arc::new(HeldPose::default());
    let mut stage = source_stage(factory, Some(source.clone()));
    let bind = side_shot(&mut stage, "edit");
    let sourced = bent_pose(&mut stage);
    let body: concordia_core::id::EntityId = serde_json::from_value(stage.body.clone()).unwrap();
    source.hold(body, sourced.clone());
    let posed = side_shot(&mut stage, "edit");
    let moved = pixels_differing(&bind, &posed);
    assert!(
        moved > 500,
        "the edit view draws the source's pose, though the world didn't change ({moved} pixels)"
    );
    // Play views never use the source: the play world's body has no `Pose` yet (no player), so
    // it draws its bind mesh, not the source's pose.
    stage.ok("sim.step", json!({"ticks": 1}));
    let unposed = side_shot(&mut stage, "play");
    let shown = pixels_differing(&unposed, &posed);
    assert!(
        shown > 500,
        "the play view draws the bind pose, not the source's ({shown} pixels differ)"
    );
    // The same pose set on the play world draws the same character.
    let pose = serde_json::to_value(&sourced.pose).unwrap();
    stage.ok(
        "component.set",
        json!({"entity": stage.body, "component": "Pose", "value": pose, "world": "play", "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let play = side_shot(&mut stage, "play");
    let off = pixels_differing(&posed, &play);
    assert!(
        off <= 20,
        "the edit view's sourced pose matches the play world's Pose ({off} pixels differ)"
    );
    // Play views never ask the source: its pose stays out of them.
    let asked = source.asked.load(std::sync::atomic::Ordering::SeqCst);
    let _ = side_shot(&mut stage, "play");
    assert_eq!(
        source.asked.load(std::sync::atomic::Ordering::SeqCst),
        asked
    );
}

#[test]
fn no_pose_source_renders_byte_identical_to_before() {
    let Some(factory) = device_factory() else {
        return;
    };
    // Before 12.6a the edit world had no poses: a skinned body drew its bind mesh, exactly as
    // the same meshes without `Skinned` draw.
    let mut plain = source_stage(factory.clone(), None);
    let without = side_shot(&mut plain, "edit");
    let skinned: Vec<Value> = plain.ok("query.run", json!({"with": ["Skinned"]}))["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].clone())
        .collect();
    assert!(!skinned.is_empty());
    for id in &skinned {
        plain.ok(
            "component.remove",
            json!({"entity": id, "component": "Skinned", "actor": ACTOR}),
        );
    }
    assert_eq!(
        side_shot(&mut plain, "edit"),
        without,
        "edit views without a pose source draw bind meshes"
    );
    // A source that poses nothing changes no byte, though it is asked.
    let source = std::sync::Arc::new(HeldPose::default());
    let mut asked = source_stage(factory, Some(source.clone()));
    assert_eq!(side_shot(&mut asked, "edit"), without);
    assert!(source.asked.load(std::sync::atomic::Ordering::SeqCst) > 0);
}

/// A test-only module whose simulation processor reads `PresentedPose`.
#[derive(Debug)]
struct PeekPresented;

impl concordia_api::EngineModule for PeekPresented {
    fn name(&self) -> &'static str {
        "test-peek-presented"
    }

    fn start_play(
        &self,
        _: &mut concordia_terra::World,
    ) -> Result<concordia_api::PlaySetup, concordia_api::ApiError> {
        use concordia_terra::{Phase, processor};
        let mut setup = concordia_api::PlaySetup::default();
        setup.schedule.add_processor(
            processor("test.peek_presented", Phase::PostPhysics)
                .reads::<concordia_anim::PresentedPose>()
                .run(|_, _| {}),
        );
        Ok(setup)
    }
}

#[test]
fn anim_module_makes_presented_pose_presentation_only_at_play_start() {
    // No entity has a PresentedPose yet: the module's registration alone declares it.
    let mut stage = Stage::new();
    stage.ok("sim.step", json!({"ticks": 1}));
    let play = stage
        .engine
        .world(concordia_api::WorldSel::play)
        .expect("playing");
    assert!(play.is_presentation("PresentedPose"));

    let mut peeking = Stage::with(
        "[assets]\n\n[anim]\n",
        vec![std::sync::Arc::new(PeekPresented)],
    );
    let err = peeking
        .engine
        .call(peeking.session, "sim.step", json!({"ticks": 1}))
        .expect_err("a simulation processor reading PresentedPose is refused");
    assert!(
        err.message.contains("test.peek_presented") && err.message.contains("PresentedPose"),
        "{err:?}"
    );
}

/// One-shots replaying with a random extra delay (M13 13.2, Q9).
const SHOTS: &str = r#"(
    version: 2,
    parameters: {"fire": Trigger},
    nodes: {
        "idle": Clip(clip: "{idle}"),
        "walk": Clip(clip: "{walk}", looping: false),
        "shots": OneShot(
            base: "idle",
            shot: "walk",
            request: "fire",
            autorestart: true,
            autorestart_delay: 0.1,
            autorestart_random_delay: 0.6,
        ),
    },
    root: "shots",
)"#;

const SHOTS_REPLAY: &str = "tests/replays/shots.replay.ron";

/// Six characters playing `SHOTS`, each fired once by scene data (G11), saved; then 600 ticks
/// recorded at one thread. Returns the stage, the checkpoint hashes and each one-shot's state.
fn shots_crowd() -> (Stage, Vec<String>, Vec<Value>) {
    let mut stage = Stage::configured("[assets]\n\n[anim]\n\n[replay]\n", Vec::new(), |c| {
        c.threads = std::num::NonZeroUsize::MIN;
    });
    let graph = stage.graph("shots", SHOTS);
    let hero = stage.hero.clone();
    let mut bodies = vec![stage.body.clone()];
    bodies.extend((0..5).map(|_| stage.instance(&hero)));
    for body in &bodies {
        stage.ok(
            "component.set",
            json!({"entity": body, "component": "AnimGraphPlayer",
                   "value": {"graph": graph, "triggers": ["fire"]}, "actor": ACTOR}),
        );
    }
    stage.ok("scene.save", json!({"actor": ACTOR}));
    stage.ok(
        "replay.record",
        json!({"action": "start", "path": SHOTS_REPLAY, "checkpoint_every": 60}),
    );
    stage.ok("sim.step", json!({"ticks": 600}));
    stage.ok("replay.record", json!({"action": "stop"}));
    let text = std::fs::read_to_string(stage._dir.path().join(SHOTS_REPLAY)).unwrap();
    let hashes = concordia_replay::read_replay(&text)
        .unwrap()
        .checkpoints
        .into_iter()
        .map(|c| c.world)
        .collect();
    // Nodes in name order: idle, shots, walk.
    let shots = bodies
        .iter()
        .map(|b| stage.play_get(b, "AnimGraphState")["nodes"][1].clone())
        .collect();
    (stage, hashes, shots)
}

/// Replays the recording in a fresh engine over the same project at `threads` threads.
fn replay_at(stage: &Stage, threads: usize) -> Value {
    let root = stage._dir.path();
    let project = Project::load(root).unwrap();
    let mut config = EngineConfig::new(root);
    config.modules = project.modules().unwrap();
    config.threads = std::num::NonZeroUsize::new(threads).unwrap();
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    engine
        .call(session, "scene.open", json!({"path": "scenes/a.scene.ron"}))
        .unwrap();
    engine
        .call(session, "replay.run", json!({"path": SHOTS_REPLAY}))
        .unwrap_or_else(|e| panic!("replay.run at {threads} threads: {e:?}"))
}

#[test]
fn random_restart_delay_is_deterministic_across_thread_counts_and_replays() {
    let (mut stage, hashes, shots) = shots_crowd();
    assert_eq!(hashes.len(), 11, "ticks 0, 60, …, 600");
    for shot in &shots {
        assert!(shot["fires"].as_u64().unwrap() >= 3, "replayed: {shot}");
    }
    let distinct: std::collections::BTreeSet<String> = shots.iter().map(Value::to_string).collect();
    assert!(
        distinct.len() > 1,
        "each character draws its own delays: {shots:?}"
    );
    let report = stage.ok("anim.inspect", json!({"entity": stage.body.clone()}));
    let node = report["graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "shots")
        .cloned()
        .unwrap();
    assert_eq!(node["fires"], shots[0]["fires"], "{node}");
    assert_eq!(node["restart_in"], shots[0]["restart_in"], "{node}");
    // A pending replay waits at most delay + random delay (0.1 + 0.6).
    if let Some(left) = node["restart_in"].as_f64() {
        assert!((0.0..0.7).contains(&left), "{node}");
    }
    assert_eq!(node["fading_out"], false, "{node}");

    // Every checkpoint (graph states included) matches at 1, 3 and 8 threads.
    let run = stage.ok("replay.run", json!({"path": SHOTS_REPLAY}));
    assert_eq!(
        (run["ok"].clone(), run["matched"].clone()),
        (json!(true), json!(11)),
        "{run}"
    );
    for threads in [3, 8] {
        let run = replay_at(&stage, threads);
        assert_eq!(
            (run["ok"].clone(), run["matched"].clone()),
            (json!(true), json!(11)),
            "{threads} threads: {run}"
        );
    }
}

/// `body`'s `shots` state every 10 ticks over 300, in a fresh engine over `stage`'s saved project
/// with sim seed `seed`.
fn shots_with_seed(stage: &Stage, body: &Value, seed: u64) -> Vec<Value> {
    let root = stage._dir.path();
    let project = Project::load(root).unwrap();
    let mut config = EngineConfig::new(root);
    config.modules = project.modules().unwrap();
    config.sim_seed = seed;
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    engine
        .call(session, "scene.open", json!({"path": "scenes/a.scene.ron"}))
        .unwrap();
    (0..30)
        .map(|_| {
            engine
                .call(session, "sim.step", json!({"ticks": 10}))
                .unwrap();
            // Nodes in name order: idle, shots, walk.
            engine
                .call(
                    session,
                    "component.get",
                    json!({"entity": body, "component": "AnimGraphState", "world": "play"}),
                )
                .unwrap()["value"]["nodes"][1]
                .clone()
        })
        .collect()
}

#[test]
fn random_restart_delay_depends_on_the_sim_seed() {
    // Q9: the draw hashes the play world's `SimRng` seed with the entity, node and fire count, so
    // the same entity and node replay differently in a differently seeded world.
    let mut stage = Stage::new();
    let graph = stage.graph("shots", SHOTS);
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer",
               "value": {"graph": graph, "triggers": ["fire"]}, "actor": ACTOR}),
    );
    stage.ok("scene.save", json!({"actor": ACTOR}));
    let first = shots_with_seed(&stage, &body, 7);
    assert!(
        first.last().unwrap()["fires"].as_u64().unwrap() >= 3,
        "replayed: {first:?}"
    );
    assert_eq!(
        first,
        shots_with_seed(&stage, &body, 7),
        "same seed, same delays"
    );
    assert_ne!(
        first,
        shots_with_seed(&stage, &body, 8),
        "another seed, other delays"
    );
}

/// A one-shot with a fade-out request and a fixed 5 s replay delay (M13 13.2).
const EASED_SHOT: &str = r#"(
    version: 2,
    parameters: {"fire": Trigger, "ease": Trigger},
    nodes: {
        "idle": Clip(clip: "{idle}"),
        "walk": Clip(clip: "{walk}", looping: false),
        "shots": OneShot(
            base: "idle",
            shot: "walk",
            request: "fire",
            fade_out: 0.25,
            fade_out_request: Some("ease"),
            autorestart: true,
            autorestart_delay: 5.0,
        ),
    },
    root: "shots",
)"#;

/// The `shots` node of `anim.inspect`'s report on `body`.
fn inspected_shot(stage: &mut Stage, body: &Value) -> Value {
    let report = stage.ok("anim.inspect", json!({"entity": body}));
    report["graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "shots")
        .cloned()
        .unwrap_or_else(|| panic!("no shots node in {report}"))
}

#[test]
fn inspect_reports_a_fade_out_request_and_the_replay_countdown() {
    let mut stage = Stage::new();
    let graph = stage.graph("eased", EASED_SHOT);
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer",
               "value": {"graph": graph, "triggers": ["fire"]}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 3}));
    let shot = inspected_shot(&mut stage, &body);
    assert_eq!(
        (
            shot["active"].clone(),
            shot["fading_out"].clone(),
            shot["fires"].clone()
        ),
        (json!(true), json!(false), json!(1)),
        "{shot}"
    );
    stage.ok(
        "component.patch",
        json!({"entity": body, "component": "AnimGraphPlayer", "patch": {"triggers": ["ease"]},
               "world": "play", "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let shot = inspected_shot(&mut stage, &body);
    assert_eq!(shot["fading_out"], true, "fading on request: {shot}");
    assert_eq!(shot["restart_in"], Value::Null, "{shot}");
    let fade = shot["fade"].as_f64().unwrap();
    assert!(
        (fade - 1.0 / 60.0).abs() < 1e-6,
        "one tick into the fade: {shot}"
    );

    // The fade-out ends within 0.25 s (15 or 16 ticks, by f32 rounding), arming the 5 s replay.
    let mut ticks = 0;
    while inspected_shot(&mut stage, &body)["active"] == true {
        stage.ok("sim.step", json!({"ticks": 1}));
        ticks += 1;
        assert!(ticks <= 16, "the fade-out ends within 0.25 s");
    }
    let shot = inspected_shot(&mut stage, &body);
    assert_eq!(shot["fading_out"], false, "{shot}");
    assert_eq!(
        shot["restart_in"],
        json!(5.0),
        "armed at the fade's end: {shot}"
    );
    stage.ok("sim.step", json!({"ticks": 6}));
    let shot = inspected_shot(&mut stage, &body);
    let left = shot["restart_in"].as_f64().unwrap();
    assert!(
        (left - (5.0 - 6.0 / 60.0)).abs() < 1e-5,
        "counted down 6 ticks: {shot}"
    );
    assert_eq!(shot["fires"], 1, "{shot}");
}

/// Idle until `10 / stance > 1`; the default stance 0 divides by zero (M13 13.5b).
const DIVIDING: &str = r#"(
    version: 2,
    parameters: {"stance": Int(0)},
    nodes: {
        "idle": Clip(clip: "{idle}"),
        "walk": Clip(clip: "{walk}"),
        "moves": StateMachine(
            states: {"idle": "idle", "walk": "walk"},
            start: "idle",
            transitions: [
                (from: "idle", to: "walk", advance: Auto, expression: Some("10 / stance > 1")),
                (from: "walk", to: "idle"),
            ],
        ),
    },
    root: "moves",
)"#;

#[test]
fn division_by_zero_is_false_and_reported_by_inspect() {
    let mut stage = Stage::new();
    let graph = stage.graph("dividing", DIVIDING);
    let body = stage.body.clone();
    stage.ok(
        "component.set",
        json!({"entity": body, "component": "AnimGraphPlayer", "value": {"graph": graph}, "actor": ACTOR}),
    );
    // Node order is by name: idle, moves, walk.
    let machine = |stage: &mut Stage| {
        stage.ok("anim.inspect", json!({"entity": body}))["graph"]["nodes"][1].clone()
    };
    stage.ok("sim.step", json!({"ticks": 2}));
    let seen = machine(&mut stage);
    assert_eq!(seen["current"], "idle", "{seen}");
    assert_eq!(
        seen["max_transitions_per_tick"], 3,
        "Unreal's default: {seen}"
    );
    assert_eq!(
        seen["expressions"],
        json!([{
            "transition": 0,
            "from": "idle",
            "to": "walk",
            "expression": "10 / stance > 1",
            "result": false,
            "expression_error": "column 4: integer division by zero",
        }]),
        "{seen}"
    );
    stage.ok(
        "component.patch",
        json!({"entity": body, "component": "AnimGraphPlayer", "patch": {"ints": {"stance": 4}}, "world": "play", "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let seen = machine(&mut stage);
    assert_eq!(seen["current"], "walk", "{seen}");
    assert_eq!(seen["expressions"][0]["result"], true, "{seen}");
    assert_eq!(
        seen["expressions"][0]["expression_error"],
        Value::Null,
        "{seen}"
    );
}
