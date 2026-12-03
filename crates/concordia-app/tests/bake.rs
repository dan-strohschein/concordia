//! Baking through the Engine API (M12 12.11, ADR-0264): the mannequin's wave bakes at import and
//! plays on 1,000 characters with no `RigInstance` (gate item 6), and `rig.bake` writes bone and
//! control clips as undoable transactions.

use std::path::Path;

use concordia_anim::{AnimPlayer, BoundClip, Pose, Skeleton, load_skeleton, read_clip};
use concordia_api::{Engine, EngineConfig, WorldSel};
use concordia_app::Project;
use concordia_assets::{AssetDb, AssetKind, AssetRef, ClipData};
use concordia_core::id::{EntityId, SessionId};
use concordia_rig::engine::RigInstance;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";
const MANIFEST: &str = "[assets]\n\n[anim]\n\n[rig]\n";
/// The example's files, with their sidecars.
const FILES: [&str; 3] = [
    "assets/characters/mannequin.glb",
    "assets/anim/rigs/mannequin.rig.ron",
    "assets/anim/clips/wave.clip.ron",
];
const WAVE: &str = FILES[2];
const WAVE_CLIP: &str = "asset:01a238a6-4c21-7c42-9f1b-2e4d6a8c0f31#clip/wave";
const RIG: &str = "asset:01a238a6-4c20-7b11-8e2a-5d3f6c7a9b10";
const SKIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#skin/0";
const WALK: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
/// Characters the done criterion plays.
const CROWD: usize = 1000;

struct Stage {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Stage {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("concordia.toml"), MANIFEST).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig");
        for file in FILES {
            for name in [file.to_owned(), format!("{file}.import.ron")] {
                let to = dir.path().join(&name);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::copy(from.join(&name), to).unwrap();
            }
        }
        let project = Project::load(dir.path()).unwrap();
        let mut config: EngineConfig = project.engine_config().unwrap();
        config.deterministic_ids = Some(12);
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            dir,
            engine,
            session,
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/bake.scene.ron", "name": "Bake", "actor": ACTOR}),
        );
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn err(&mut self, method: &str, params: Value) -> concordia_api::ApiError {
        self.engine
            .call(self.session, method, params.clone())
            .expect_err(method)
    }

    /// The mannequin's skeleton and an imported clip, bound to it.
    fn clip(&mut self, clip: &str) -> (Skeleton, BoundClip, ClipData) {
        let (registry, db) = self.engine.registry_and_state_mut::<AssetDb>();
        let db = db.unwrap();
        let skeleton = load_skeleton(db, registry, &reference(SKIN)).unwrap();
        let data: ClipData = db.load(&reference(clip), AssetKind::Clip).unwrap();
        let bound = BoundClip::bind(&data, &skeleton).unwrap();
        (skeleton, bound, data)
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join(path)).ok()
    }
}

fn reference(text: &str) -> AssetRef {
    text.parse().unwrap()
}

#[test]
fn baked_clip_plays_without_a_rig_instance() {
    let mut stage = Stage::new();
    for i in 0..CROWD {
        let (x, z) = ((i % 40) as f32, (i / 40) as f32);
        stage.ok(
            "entity.spawn",
            json!({"components": {
                "Transform": {"translation": [x, 0.0, z], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Skinned": {"skin": SKIN},
                "AnimPlayer": {"clip": WAVE_CLIP, "time": (i % 48) as f32 / 30.0},
            }, "actor": ACTOR}),
        );
    }
    let (skeleton, wave, _) = stage.clip(WAVE_CLIP);
    stage.ok("sim.step", json!({"ticks": 37}));
    let world = stage.engine.world(WorldSel::play).unwrap();
    let ids: Vec<EntityId> = world.entity_ids_sorted();
    let rest = skeleton.rest_pose();
    let mut posed = 0;
    let mut raised = 0;
    for id in ids {
        assert!(
            world.get::<RigInstance>(id).is_none(),
            "no rig instance anywhere"
        );
        let Some(player) = world.get::<AnimPlayer>(id) else {
            continue;
        };
        let pose = world.get::<Pose>(id).expect("a posed character");
        let mut want = skeleton.rest_pose();
        wave.sample(player.time, &mut want).unwrap();
        assert_eq!(
            *pose, want,
            "{id} plays the baked wave at {} s",
            player.time
        );
        posed += 1;
        let arm = skeleton.index_of("upper_arm_r").unwrap();
        if pose.bones[arm].rotation != rest.bones[arm].rotation {
            raised += 1;
        }
    }
    assert_eq!(posed, CROWD, "every character plays");
    assert_eq!(raised, CROWD, "every character's right arm is up");
}

#[test]
fn rig_bake_to_bones_writes_the_imported_bake_as_one_undoable_edit() {
    let mut stage = Stage::new();
    let out = "assets/anim/clips/wave_bones.clip.ron";
    let result = stage.ok(
        "rig.bake",
        json!({"clip": WAVE, "to": "Bones", "path": out, "actor": ACTOR}),
    );
    assert_eq!(result["written"], true, "{result}");
    assert_eq!(result["frames"], 48);
    let clip = read_clip(&stage.read(out).unwrap()).unwrap();
    assert!(clip.rig.is_none() && clip.curves.is_empty(), "bones only");
    assert_eq!(result["bones"], clip.bones.len());
    let (_, _, baked) = stage.clip(WAVE_CLIP);
    for channel in &baked.channels {
        let track = &clip.bones[&channel.target_name];
        let samples: Vec<f32> = match channel.path {
            concordia_assets::ChannelPath::Translation => {
                track.translation.iter().flatten().copied().collect()
            }
            concordia_assets::ChannelPath::Rotation => {
                track.rotation.iter().flatten().copied().collect()
            }
            _ => track.scale.iter().flatten().copied().collect(),
        };
        assert_eq!(
            samples, channel.values,
            "{} {:?}: the method and the import bake alike",
            channel.target_name, channel.path
        );
    }
    stage.ok("txn.undo", json!({"actor": ACTOR}));
    assert!(stage.read(out).is_none(), "one undo removes the baked file");
}

#[test]
fn rig_bake_to_controls_keys_the_walk_on_the_rig() {
    let mut stage = Stage::new();
    let out = "assets/anim/clips/walk_controls.clip.ron";
    let result = stage.ok(
        "rig.bake",
        json!({"clip": WALK, "to": "Controls", "rig": RIG, "path": out, "actor": ACTOR}),
    );
    assert_eq!(result["written"], true, "{result}");
    let clip = read_clip(&stage.read(out).unwrap()).unwrap();
    assert_eq!(clip.rig, Some(reference(RIG)));
    assert!(clip.bones.is_empty());
    assert_eq!((clip.rate, clip.frames), (30, 48));
    let keys: usize = clip.curves.values().map(Vec::len).sum();
    assert_eq!(result["keys"], keys);
    assert_eq!(result["channels"], clip.curves.len());
    assert_eq!(
        (result["rate"].clone(), result["bones"].clone()),
        (json!(30), json!(0))
    );
    assert!(
        keys < clip.curves.len() * 49,
        "reduced: {keys} keys over {} channels",
        clip.curves.len()
    );
    assert!(
        clip.curves.contains_key("foot_l_ik.translation.z"),
        "{:?}",
        clip.curves.keys()
    );
    stage.ok("txn.undo", json!({"actor": ACTOR}));
    assert!(stage.read(out).is_none(), "one undo removes it");
    let err = stage.err(
        "rig.bake",
        json!({"clip": WAVE, "to": "Controls", "path": out, "actor": ACTOR}),
    );
    assert!(err.message.contains("bake it to bones first"), "{err:?}");
    let err = stage.err(
        "rig.bake",
        json!({"clip": WALK, "to": "Controls", "path": out, "actor": ACTOR}),
    );
    assert!(err.message.contains("names no rig"), "{err:?}");
    assert!(stage.read(out).is_none(), "refusals write nothing");
}

#[test]
fn rig_bake_keeps_a_sources_looping_and_events_and_points_at_a_bad_tolerance() {
    let mut stage = Stage::new();
    let bones = "assets/anim/clips/wave_bones.clip.ron";
    stage.ok(
        "rig.bake",
        json!({"clip": WAVE, "to": "Bones", "path": bones, "actor": ACTOR}),
    );
    // A one-shot source with events: both bakes keep them.
    let mut source = read_clip(&stage.read(bones).unwrap()).unwrap();
    source.looping = false;
    source.events = [("hello".to_owned(), vec![6, 30])].into();
    let once = "assets/anim/clips/wave_once.clip.ron";
    std::fs::write(
        stage.dir.path().join(once),
        concordia_anim::write_clip(&source).unwrap(),
    )
    .unwrap();
    let out = "assets/anim/clips/wave_controls.clip.ron";
    stage.ok(
        "rig.bake",
        json!({"clip": once, "to": "Controls", "rig": RIG, "path": out, "actor": ACTOR}),
    );
    let controls = read_clip(&stage.read(out).unwrap()).unwrap();
    assert!(
        !controls.looping,
        "a one-shot source bakes to a one-shot clip"
    );
    assert_eq!(controls.events, source.events);
    let frozen = "assets/anim/clips/wave_frozen.clip.ron";
    stage.ok(
        "rig.bake",
        json!({"clip": once, "to": "Bones", "rig": RIG, "path": frozen, "actor": ACTOR}),
    );
    let frozen = read_clip(&stage.read(frozen).unwrap()).unwrap();
    assert!(!frozen.looping);
    assert_eq!(frozen.events, source.events);
    let err = stage.err(
        "rig.bake",
        json!({"clip": once, "to": "Controls", "rig": RIG, "path": out, "tolerance": 0.0, "actor": ACTOR}),
    );
    assert_eq!(err.data.pointer.as_deref(), Some("/tolerance"), "{err:?}");
}
