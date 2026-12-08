//! Keyframe methods (M12 12.10b, ADR-0264): `anim.key_set`, `anim.key_delete` and `anim.key_get`
//! edit and read `.clip.ron` files through the Engine API as attributed document transactions.

use std::sync::Arc;

use concordia_anim::{AnimModule, Clip, ClipRig, SourcedPose, read_clip};
use concordia_api::{ApiErrorKind, Engine, EngineConfig, MethodInfo, params_schema, result_schema};
use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::id::SessionId;
use concordia_terra::World;
use serde_json::{Value, json};

const ACTOR: &str = "agent:animator";
const CLIP: &str = "assets/anim/clips/wave.clip.ron";
const RIG: &str = "asset:0193d1a0-0000-7000-8000-0000000000a1";

/// An engine with `[anim]` only, on an empty scene in a temporary project.
struct Stage {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Stage {
    fn new() -> Self {
        Self::with(AnimModule::new())
    }

    fn with(module: AnimModule) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = vec![Arc::new(module)];
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            dir,
            engine,
            session,
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/k.scene.ron", "name": "K", "actor": ACTOR}),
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

    fn text(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join(CLIP)).ok()
    }

    fn clip(&self) -> Clip {
        read_clip(&self.text().expect("the clip exists")).unwrap()
    }

    /// The commits in the history, as (label, actor).
    fn commits(&mut self) -> Vec<(String, String)> {
        let history = self.ok("txn.history", json!({}));
        history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "commit")
            .map(|e| {
                (
                    e["label"].as_str().unwrap().to_owned(),
                    e["actor"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }
}

/// The wave: the hand's height and a wrist roll, keyed over 24 frames.
fn wave_keys() -> Value {
    json!([
        {"channel": "hand_ik.translation.y", "frame": 0, "value": 1.0},
        {"channel": "hand_ik.translation.y", "frame": 12, "value": 1.6, "interp": "Linear"},
        {"channel": "hand_ik.translation.y", "frame": 24, "value": 1.0, "tangent": "Flat"},
        {"channel": "hand_ik.rotation.z", "frame": 6, "value": 20.0, "tangent": {"User": [0.5, -0.5]}},
        {"channel": "hand_ik.rotation.z", "frame": 18, "value": -20.0, "interp": "Constant"},
    ])
}

fn keys_of(clip: &Clip, channel: &str) -> Vec<(u32, f32)> {
    clip.curves[channel]
        .iter()
        .map(|k| (k.frame, k.value))
        .collect()
}

#[test]
fn key_set_is_attributed_and_undoable_as_one_transaction() {
    let mut stage = Stage::new();
    let before = stage.commits().len();
    let set = stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "rig": RIG, "rate": 24, "frames": 24, "keys": wave_keys(), "actor": ACTOR}),
    );
    assert_eq!(set["created"], true, "{set}");
    assert_eq!(set["keys"], 5, "{set}");

    // One commit, by the caller, labelled with the method.
    let commits = stage.commits();
    assert_eq!(commits.len(), before + 1, "{commits:?}");
    assert_eq!(
        commits.last().unwrap(),
        &("anim.key_set".to_owned(), ACTOR.to_owned())
    );

    // The file holds every key, as canonical text.
    let created = stage.text().unwrap();
    let clip = stage.clip();
    assert_eq!(
        concordia_anim::write_clip(&clip).unwrap(),
        created,
        "canonical"
    );
    assert_eq!((clip.rate, clip.frames), (24, 24));
    assert_eq!(clip.rig.as_ref().unwrap().to_string(), RIG);
    assert_eq!(
        keys_of(&clip, "hand_ik.translation.y"),
        vec![(0, 1.0), (12, 1.6), (24, 1.0)]
    );
    let roll = &clip.curves["hand_ik.rotation.z"];
    assert_eq!(
        roll[0].tangent,
        concordia_anim::curve::Tangent::User(0.5, -0.5)
    );
    assert_eq!(roll[1].interp, concordia_anim::curve::Interp::Constant);

    // A second call replaces a key and adds one: again one step.
    stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "keys": [
            {"channel": "hand_ik.translation.y", "frame": 12, "value": 1.8},
            {"channel": "hand_ik.translation.y", "frame": 6, "value": 1.3},
        ], "actor": "human:dan"}),
    );
    assert_eq!(
        keys_of(&stage.clip(), "hand_ik.translation.y"),
        vec![(0, 1.0), (6, 1.3), (12, 1.8), (24, 1.0)]
    );
    assert_eq!(
        stage.commits().last().unwrap(),
        &("anim.key_set".to_owned(), "human:dan".to_owned())
    );

    // Undo takes both keys of the second call back at once, then the whole file.
    stage.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(stage.text().unwrap(), created, "byte-identical");
    stage.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(stage.text(), None, "the created clip is gone");
    stage.ok("txn.redo", json!({"actor": ACTOR}));
    assert_eq!(stage.text().unwrap(), created);

    // A refused call writes nothing: a key past the clip's end, an unknown field.
    let err = stage.err(
        "anim.key_set",
        json!({"path": CLIP, "keys": [{"channel": "hand_ik.translation.y", "frame": 30, "value": 0.0}], "actor": ACTOR}),
    );
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
    assert!(err.message.contains("30"), "{}", err.message);
    let err = stage.err(
        "anim.key_set",
        json!({"path": CLIP, "keys": [{"channel": "hand_ik.translaton.y", "frame": 3, "value": 0.0}], "actor": ACTOR}),
    );
    assert!(
        err.message.contains("hand_ik.translation.y"),
        "suggests the field: {}",
        err.message
    );
    assert_eq!(stage.text().unwrap(), created, "nothing written");
    // A new clip with curves needs its rig.
    let err = stage.err(
        "anim.key_set",
        json!({"path": "assets/anim/clips/other.clip.ron", "keys": wave_keys(), "actor": ACTOR}),
    );
    assert!(err.message.contains("rig"), "{}", err.message);
    // Mutating: an actor is required.
    let err = stage.err("anim.key_set", json!({"path": CLIP, "keys": wave_keys()}));
    assert_eq!(err.kind, ApiErrorKind::ActorRequired, "{err:?}");
}

#[test]
fn key_delete_range_removes_only_that_range() {
    let mut stage = Stage::new();
    stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "rig": RIG, "rate": 24, "frames": 24, "keys": wave_keys(), "actor": ACTOR}),
    );
    let before = stage.clip();

    // Frames 6..=12 of one channel: its key at 12 goes, the other channel's key at 6 stays.
    let deleted = stage.ok(
        "anim.key_delete",
        json!({"path": CLIP, "channel": "hand_ik.translation.y", "from": 6, "to": 12, "actor": ACTOR}),
    );
    assert_eq!(deleted["removed"], 1, "{deleted}");
    let clip = stage.clip();
    assert_eq!(
        keys_of(&clip, "hand_ik.translation.y"),
        vec![(0, 1.0), (24, 1.0)]
    );
    assert_eq!(
        clip.curves["hand_ik.rotation.z"],
        before.curves["hand_ik.rotation.z"]
    );
    assert_eq!(
        stage.commits().last().unwrap(),
        &("anim.key_delete".to_owned(), ACTOR.to_owned())
    );

    // Every channel over 13..=24: the end key of one, the -20° key of the other; ends inclusive.
    let deleted = stage.ok(
        "anim.key_delete",
        json!({"path": CLIP, "from": 13, "to": 24, "actor": ACTOR}),
    );
    assert_eq!(deleted["removed"], 2, "{deleted}");
    let clip = stage.clip();
    assert_eq!(keys_of(&clip, "hand_ik.translation.y"), vec![(0, 1.0)]);
    assert_eq!(keys_of(&clip, "hand_ik.rotation.z"), vec![(6, 20.0)]);

    // A channel whose last key goes is removed, so the file stays valid.
    let deleted = stage.ok(
        "anim.key_delete",
        json!({"path": CLIP, "channel": "hand_ik.rotation.z", "from": 0, "to": 24, "actor": ACTOR}),
    );
    assert_eq!(deleted["channels_removed"], json!(["hand_ik.rotation.z"]));
    assert!(!stage.clip().curves.contains_key("hand_ik.rotation.z"));

    // Nothing in range is no edit; a reversed range and an unknown channel are refused.
    let commits = stage.commits().len();
    let none = stage.ok(
        "anim.key_delete",
        json!({"path": CLIP, "from": 1, "to": 5, "actor": ACTOR}),
    );
    assert_eq!(none["removed"], 0);
    assert_eq!(stage.commits().len(), commits, "no empty transaction");
    let err = stage.err(
        "anim.key_delete",
        json!({"path": CLIP, "from": 9, "to": 2, "actor": ACTOR}),
    );
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
    let err = stage.err(
        "anim.key_delete",
        json!({"path": CLIP, "channel": "hand_ik.translation.x", "from": 0, "to": 2, "actor": ACTOR}),
    );
    assert!(
        err.data
            .suggestions
            .join(" ")
            .contains("hand_ik.translation.y"),
        "suggests the nearest channel: {err:?}"
    );

    // Each delete is one undo step.
    stage.ok("txn.undo", json!({"actor": ACTOR}));
    stage.ok("txn.undo", json!({"actor": ACTOR}));
    stage.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(stage.clip(), before);

    // A range starting and ending exactly on a key removes that key.
    let deleted = stage.ok(
        "anim.key_delete",
        json!({"path": CLIP, "channel": "hand_ik.translation.y", "from": 12, "to": 12, "actor": ACTOR}),
    );
    assert_eq!(deleted["removed"], 1, "{deleted}");
    assert_eq!(
        keys_of(&stage.clip(), "hand_ik.translation.y"),
        vec![(0, 1.0), (24, 1.0)]
    );
}

#[test]
fn key_get_reads_keys_in_a_range_and_samples_frames() {
    let mut stage = Stage::new();
    stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "rig": RIG, "rate": 24, "frames": 24, "keys": wave_keys(), "actor": ACTOR}),
    );
    let got = stage.ok(
        "anim.key_get",
        json!({"path": CLIP, "channel": "hand_ik.translation.y", "from": 1, "to": 24, "frames": [0.0, 6.0, 12.0, 30.0]}),
    );
    assert_eq!(
        (got["rate"].clone(), got["frames"].clone()),
        (json!(24), json!(24))
    );
    let channels = got["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1, "{got}");
    let keys: Vec<u64> = channels[0]["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["frame"].as_u64().unwrap())
        .collect();
    assert_eq!(keys, vec![12, 24], "keys in 1..=24 only");
    let samples: Vec<f64> = channels[0]["samples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["value"].as_f64().unwrap())
        .collect();
    // Frame 6: halfway along the cubic 1.0 → 1.6 (flat ends: auto at extrema) is 1.3; frame 30
    // wraps (looping) to 6.
    assert_eq!(samples[0], 1.0);
    assert!((samples[1] - 1.3).abs() < 1e-6, "{samples:?}");
    assert!((samples[2] - 1.6).abs() < 1e-6, "{samples:?}");
    assert_eq!(samples[3], samples[1], "{samples:?}");

    // Without a channel: every channel, sorted.
    let all = stage.ok("anim.key_get", json!({"path": CLIP}));
    let names: Vec<&str> = all["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["channel"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["hand_ik.rotation.z", "hand_ik.translation.y"]);
    let err = stage.err(
        "anim.key_get",
        json!({"path": "assets/anim/clips/none.clip.ron"}),
    );
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
}

#[test]
fn key_methods_schemas_snapshot() {
    for (name, method) in [
        (
            "anim_key_set",
            MethodInfo::of::<concordia_anim::AnimKeySet>(),
        ),
        (
            "anim_key_delete",
            MethodInfo::of::<concordia_anim::AnimKeyDelete>(),
        ),
        (
            "anim_key_get",
            MethodInfo::of::<concordia_anim::AnimKeyGet>(),
        ),
        (
            "anim_preview",
            MethodInfo::of::<concordia_anim::AnimPreview>(),
        ),
    ] {
        insta::assert_json_snapshot!(format!("{name}_params"), params_schema(&method));
        insta::assert_json_snapshot!(format!("{name}_result"), result_schema(&method));
    }
    let mutates = |m: MethodInfo| m.mutates;
    assert!(mutates(MethodInfo::of::<concordia_anim::AnimKeySet>()));
    assert!(mutates(MethodInfo::of::<concordia_anim::AnimKeyDelete>()));
    assert!(!mutates(MethodInfo::of::<concordia_anim::AnimKeyGet>()));
    assert!(
        !mutates(MethodInfo::of::<concordia_anim::AnimPreview>()),
        "a preview is view state"
    );
}

/// A rig whose only keyable control is `hand_ik`.
#[derive(Debug)]
struct HandRig;

impl ClipRig for HandRig {
    fn controls(&self, _: &mut Engine, _: &AssetRef) -> Option<Vec<String>> {
        Some(vec!["hand_ik".to_owned()])
    }

    fn pose(
        &self,
        _: &World,
        _: EntityId,
        _: &std::collections::BTreeMap<String, f32>,
    ) -> Option<SourcedPose> {
        None
    }
    fn pose_rig(
        &self,
        _: &mut Engine,
        _: &AssetRef,
        _: &AssetRef,
        _: &std::collections::BTreeMap<String, f32>,
    ) -> Result<SourcedPose, String> {
        Err("a hand rig poses nothing".to_owned())
    }

    fn rig_skin(&self, _: &mut Engine, _: &AssetRef) -> Option<AssetRef> {
        None
    }
}

#[test]
fn key_set_refuses_a_control_the_rig_lacks() {
    let mut stage = Stage::with(AnimModule::new().with_clip_rig(Arc::new(HandRig)));
    stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "rig": RIG, "keys": wave_keys(), "actor": ACTOR}),
    );
    let before = stage.text();
    let err = stage.err(
        "anim.key_set",
        json!({"path": CLIP, "keys": [{"channel": "hand_lk.translation.y", "frame": 3, "value": 0.0}], "actor": ACTOR}),
    );
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
    assert!(
        err.message.contains("hand_ik"),
        "suggests the control: {}",
        err.message
    );
    assert_eq!(stage.text(), before, "nothing written");
}
