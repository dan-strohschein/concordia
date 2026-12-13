//! M21 21.38 acceptance: gameplay overlap events, spawn ids known in the same run and sounds from
//! gameplay scripts, the Unreal way, end to end through a WASM module (the `play-guest`
//! fixture) in a headless project with `[physics]`, `[audio]` (offline) and `[scripts]`.
//! Expected values, by hand (60 Hz):
//! - The zone is a 1 m half-extent area at y = 2; a side area (half 0.5 at x = 1.2) overlaps it
//!   from the first step; a ball (radius 0.25) dropped from y = 4 falls through it onto a floor at
//!   y = 0. Overlap signals are raised after the step and delivered the next tick: the side area
//!   begins on tick 1 (an area: `other_sensor` true); the ball (a body) begins once its bottom is
//!   below y = 3 and ends once its top is below y = 1, some ticks later.
//! - The armory's weapon id is stored in the run that spawned it (tick 0), names an entity that
//!   exists with `play.Weapon`, under the armory, tagged through that id in the same run.
//! - The sound is 24,000 frames at 48 kHz: 0.5 s, 30 ticks. The kept sound starts on tick 0 (its
//!   spawn applies in `PostPhysics`, `audio.playback` sees it at `FrameEnd`), so the position
//!   the jukebox reads on run r (tick r, the playback as of tick r - 1) is (r - 1)/60 s; it
//!   finishes at tick 30 and `AudioFinished` reaches the jukebox on tick 31. The one-shots are
//!   despawned at its end. Run 40 plays it again (delivered tick 41, positions restart), run 45
//!   stops it (playing false from tick 45's end).
//! - Buses: SFX at -6 dB and Music muted from tick 1; the offline render sounds.

use std::io::Cursor;
use std::num::NonZeroUsize;
use std::path::Path;

use concordia_api::Engine;
use concordia_app::Project;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";

/// The sound's length in frames (0.5 s at 48 kHz).
const FRAMES: usize = 24_000;

struct Stage {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
}

fn wav(path: &Path) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut bytes = Cursor::new(Vec::new());
    let mut w = hound::WavWriter::new(&mut bytes, spec).unwrap();
    for _ in 0..FRAMES {
        w.write_sample(8192i16).unwrap();
    }
    w.finalize().unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes.into_inner()).unwrap();
}

impl Stage {
    fn new(threads: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let guest =
            concordia_tests::wasm_fixture_path("play_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/play_guest.wasm")).unwrap();
        wav(&root.join("assets/sfx/blip.wav"));
        let manifest = "[project]\nname = \"play\"\n\n[assets]\n\n[physics]\n\n[audio]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/play_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(38);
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
            json!({"path": "scenes/play.scene.ron", "name": "Play", "actor": ACTOR}),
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

    fn import(&mut self, path: &str) -> String {
        let id = self.ok("asset.import", json!({"path": path, "actor": ACTOR}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        format!("asset:{id}")
    }

    /// `entity`'s `component` in the play world (null when it has none or is gone).
    fn play(&mut self, entity: &str, component: &str) -> Value {
        self.engine
            .call(
                self.session,
                "component.get",
                json!({"entity": entity, "component": component, "world": "play"}),
            )
            .map(|v| v["value"].clone())
            .unwrap_or(Value::Null)
    }
}

fn at(x: f32, y: f32, z: f32) -> Value {
    json!({"translation": [x, y, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]})
}

fn area(x: f32, y: f32, half: f32) -> Value {
    json!({
        "Transform": at(x, y, 0.0),
        "RigidBody": {"kind": "Kinematic"},
        "Collider": {"shape": {"Box": {"half_extents": [half, half, half]}}, "is_sensor": true},
        "OverlapEvents": {},
    })
}

/// What a run produced, with entity ids replaced by the scene's names for them.
#[derive(Debug, PartialEq)]
struct Outcome {
    zone: Vec<String>,
    overlapping: Value,
    armory: Value,
    weapon: (Value, Value, Value),
    jukebox: Value,
    oneshots_after: Vec<Value>,
    handle_after: Value,
    buses: Vec<(Value, Value, Value)>,
    heard: bool,
}

fn run(threads: usize) -> Outcome {
    let mut s = Stage::new(threads);
    let sound = s.import("assets/sfx/blip.wav");
    s.spawn(json!({
        "Transform": at(0.0, -0.5, 0.0),
        "RigidBody": {"kind": "Static"},
        "Collider": {"shape": {"Box": {"half_extents": [10.0, 0.5, 10.0]}}},
    }));
    let mut zone = area(0.0, 2.0, 1.0);
    zone["play.Zone"] = json!({});
    let zone = s.spawn(zone);
    let side = s.spawn(area(1.2, 2.0, 0.5));
    let ball = s.spawn(json!({
        "Transform": at(-0.5, 4.0, 0.0),
        "RigidBody": {"kind": "Dynamic", "mass": 1.0},
        "Collider": {"shape": {"Sphere": {"radius": 0.25}}},
    }));
    s.spawn(json!({"Transform": at(0.0, 1.0, 3.0), "AudioListener": {}}));
    let armory = s.spawn(json!({"Transform": at(0.0, 0.0, 0.0), "play.Armory": {}}));
    let jukebox =
        s.spawn(json!({"Transform": at(0.0, 0.0, 0.0), "play.Jukebox": {"sound": sound}}));

    s.ok("sim.step", json!({"ticks": 31}));
    let first = s.play(&jukebox, "play.Jukebox");
    let oneshots_after: Vec<Value> = first["oneshots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| s.play(id.as_str().unwrap(), "AudioEmitter"))
        .collect();
    s.ok("sim.step", json!({"ticks": 29}));
    let names = [(&zone, "zone"), (&side, "side"), (&ball, "ball")];
    let rename = |line: &str| {
        names.iter().fold(line.to_owned(), |l, (id, name)| {
            l.replace(id.as_str(), name)
        })
    };
    let zone_log: Vec<String> = s.play(&zone, "play.Zone")["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| rename(e.as_str().unwrap()))
        .collect();
    let overlapping = s.play(&zone, "OverlapEvents")["overlapping"].clone();
    let armory_value = s.play(&armory, "play.Armory");
    let weapon_id = armory_value["weapon"].as_str().unwrap().to_owned();
    let weapon = (
        s.play(&weapon_id, "play.Weapon"),
        s.play(&weapon_id, "Parent"),
        s.play(&weapon_id, "play.Tagged"),
    );
    let mut jukebox_value = s.play(&jukebox, "play.Jukebox");
    let handle = jukebox_value["handle"].as_str().unwrap().to_owned();
    let handle_after = s.play(&handle, "AudioPlayback");
    let buses = s.ok("audio.buses", json!({}))["buses"].clone();
    // Master's peak since play began: the offline backend mixed the sounds.
    let heard = buses[0]["peak_dbfs"].as_f64().is_some_and(|p| p > -80.0);
    // Ids (reserved or imported) are compared by shape, not value, across runs.
    jukebox_value["handle"] = json!(handle != weapon_id);
    jukebox_value["sound"] = json!(jukebox_value["sound"] == json!(sound));
    jukebox_value["oneshots"] = json!(jukebox_value["oneshots"].as_array().unwrap().len());
    let mut armory_value = armory_value;
    armory_value["weapon"] = json!(armory_value["weapon"].is_string());
    let overlapping = json!(
        overlapping
            .as_array()
            .unwrap()
            .iter()
            .map(|e| rename(e.as_str().unwrap()))
            .collect::<Vec<_>>()
    );
    let parent_is_armory = weapon.1.as_str() == Some(armory.as_str());
    Outcome {
        zone: zone_log,
        overlapping,
        armory: armory_value,
        weapon: (weapon.0, json!(parent_is_armory), weapon.2),
        jukebox: jukebox_value,
        oneshots_after,
        handle_after,
        buses: buses
            .as_array()
            .unwrap()
            .iter()
            .map(|b| (b["name"].clone(), b["gain_db"].clone(), b["mute"].clone()))
            .collect(),
        heard,
    }
}

/// The tick and kind of each zone line about `who`.
fn lines_about(log: &[String], who: &str) -> Vec<(u64, String, String)> {
    log.iter()
        .filter_map(|l| {
            let parts: Vec<&str> = l.split(' ').collect();
            (parts[2] == who).then(|| (parts[0].parse().unwrap(), parts[1].into(), parts[3].into()))
        })
        .collect()
}

#[test]
fn a_wasm_module_hears_overlaps_keeps_spawned_ids_and_plays_sounds() {
    let out = run(1);

    // Overlaps: the side area from the first step, the ball in and out as it falls.
    let side = lines_about(&out.zone, "side");
    assert_eq!(side, vec![(1, "B".into(), "true".into())], "{:?}", out.zone);
    let ball = lines_about(&out.zone, "ball");
    assert_eq!(ball.len(), 2, "{:?}", out.zone);
    assert_eq!((ball[0].1.as_str(), ball[0].2.as_str()), ("B", "false"));
    assert_eq!((ball[1].1.as_str(), ball[1].2.as_str()), ("E", "false"));
    assert!(1 < ball[0].0 && ball[0].0 < ball[1].0, "{:?}", out.zone);
    assert_eq!(
        out.overlapping,
        json!(["side"]),
        "the ball rests below the zone"
    );

    // The spawned weapon's id, kept in the same run.
    assert_eq!(out.armory["weapon"], true, "{:?}", out.armory);
    assert_eq!(out.armory["tick"], 0);
    assert!(
        out.weapon.0.is_object(),
        "the weapon exists: {:?}",
        out.weapon
    );
    assert_eq!(
        out.weapon.1, true,
        "parented under the armory in the same run"
    );
    assert_eq!(
        out.weapon.2,
        json!({"tick": 0}),
        "tagged through its id in the same run"
    );

    // Sounds.
    let j = &out.jukebox;
    assert_eq!(j["errors"], json!([]), "{j}");
    assert_eq!(j["oneshots"], 2);
    assert_eq!(j["handle"], true, "the kept sound has its own id");
    let positions: Vec<f64> = j["positions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_f64().unwrap())
        .collect();
    let playing: Vec<bool> = j["playing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_bool().unwrap())
        .collect();
    // positions[k] is read on run k + 1 (tick k + 1): the playback as of tick k.
    for (k, p) in positions.iter().enumerate().take(30) {
        assert!(
            (p - k as f64 / 60.0).abs() < 1e-4,
            "tick {k}: {positions:?}"
        );
        assert!(playing[k], "tick {k}: {playing:?}");
    }
    assert!(
        (positions[30] - 0.5).abs() < 1e-6 && !playing[30],
        "{positions:?}"
    );
    assert_eq!(j["finished"], json!([31]), "{j}");
    assert_eq!(
        out.oneshots_after,
        vec![Value::Null, Value::Null],
        "one-shots despawned"
    );
    // Run 40 plays it again: delivered on tick 41, so the read on tick 42 (index 41) is 0 and
    // on 43 one step in; run 45 stops it at tick 45's end (index 45 reads not playing).
    assert!(
        playing[41] && positions[41].abs() < 1e-6,
        "{positions:?} {playing:?}"
    );
    assert!((positions[42] - 1.0 / 60.0).abs() < 1e-4, "{positions:?}");
    assert!(playing[44] && !playing[45], "{playing:?}");
    assert_eq!(
        out.handle_after["cue"],
        Value::Null,
        "stopped: {}",
        out.handle_after
    );
    let bus = |name: &str| out.buses.iter().find(|b| b.0 == name).cloned().unwrap();
    assert_eq!(bus("SFX").1, -6.0, "{:?}", out.buses);
    assert_eq!(bus("Music").2, true, "{:?}", out.buses);
    assert!(out.heard, "the offline render sounds");
}

#[test]
fn overlaps_spawned_ids_and_sounds_are_the_same_at_1_and_8_threads() {
    assert_eq!(run(1), run(8));
}
