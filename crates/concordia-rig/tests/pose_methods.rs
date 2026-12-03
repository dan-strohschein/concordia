//! `rig.pose_save` and `rig.pose_apply` through the Engine API (12.12), headless, on 12.0a's
//! mannequin with a hand rig.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{ApiErrorKind, Engine, EngineConfig};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_core::math::{Quat, Vec3};
use concordia_rig::engine::{RigModule, control_keys};
use concordia_rig::format::{MirrorAxis, Value};
use concordia_rig::pose_library::{mirror_value, read_pose_library};
use concordia_scene::builtin::Transform;
use serde_json::{Value as Json, json};

const ANIMATOR: &str = "agent:animator";
const TWEAKER: &str = "agent:tweaker";
const RIG: &str = "assets/anim/rigs/hand.rig.ron";
const LIBRARY: &str = "assets/anim/poses/hand.poselib.ron";
const CLIP: &str = "assets/anim/clips/wave.clip.ron";

/// The mannequin's skin, as its committed sidecar names it.
const SKIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#skin/0";

/// Each finger driven by a Transform control in its hand's space, mirrored `_l`/`_r` across X.
fn hand_rig() -> String {
    let mut controls = Vec::new();
    let mut units = Vec::new();
    for side in ["l", "r"] {
        for (finger, at) in [
            ("index", "(0.0, -0.07, 0.015)"),
            ("thumb", "(0.0, -0.03, 0.04)"),
        ] {
            controls.push(format!(
                r#""{finger}_{side}": (value: Transform, space: Bone("hand_{side}"), initial: Some(Transform((translation: {at}, rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)))))"#
            ));
            units.push(format!(
                r#""{finger}_{side}_set": SetBone(bone: "{finger}_{side}", space: Component, value: Control("{finger}_{side}"), weight: Lit(F32(1.0)), propagate: true)"#
            ));
        }
    }
    let forward: Vec<String> = ["l", "r"]
        .iter()
        .flat_map(|s| [format!("\"index_{s}_set\""), format!("\"thumb_{s}_set\"")])
        .collect();
    format!(
        "Rig(version: 1, skeleton: \"{SKIN}\", controls: {{{}}}, units: {{{}}}, forward: [{}], symmetry: Some((left: \"_l\", right: \"_r\", axis: X)))\n",
        controls.join(", "),
        units.join(", "),
        forward.join(", ")
    )
}

/// A project with the mannequin and the hand rig, open on an empty scene with both imported and
/// one rigged mannequin.
struct Stage {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    rig: String,
    hero: Json,
}

impl Stage {
    fn new() -> Self {
        let dir = project();
        let rig = Arc::new(RigModule::new());
        let assets = AssetsModule::new(dir.path())
            .with_importer(Arc::new(concordia_import_gltf::GltfImporter))
            .with_importer(rig.importer());
        let mut config = EngineConfig::new(dir.path());
        config.modules = vec![
            Arc::new(assets),
            Arc::new(concordia_anim::AnimModule::new().with_clip_rig(rig.clip_rig())),
            rig,
        ];
        config.deterministic_ids = Some(12);
        config.threads = NonZeroUsize::MIN;
        config.journal.sync = false;
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            dir,
            engine,
            session,
            rig: String::new(),
            hero: Json::Null,
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/hand.scene.ron", "name": "Hand", "actor": ANIMATOR}),
        );
        stage.ok(
            "asset.import",
            json!({"path": "assets/characters/mannequin.glb", "actor": ANIMATOR}),
        );
        let id = stage.ok("asset.import", json!({"path": RIG, "actor": ANIMATOR}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        stage.rig = format!("asset:{id}");
        let rig = stage.rig.clone();
        stage.hero = stage.ok(
            "entity.spawn",
            json!({"actor": ANIMATOR, "components": {
                "Name": "Hero",
                "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Skinned": {"skin": SKIN},
                "RigInstance": {"rig": rig},
            }}),
        )["id"]
            .clone();
        stage
    }

    fn call(&mut self, method: &str, params: Json) -> Result<Json, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Json) -> Json {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn file(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join(rel)).ok()
    }

    /// The hero's `RigInstance.controls`.
    fn controls(&mut self) -> Json {
        let hero = self.hero.clone();
        self.ok(
            "component.get",
            json!({"entity": hero, "component": "RigInstance"}),
        )["value"]["controls"]
            .clone()
    }

    fn set_controls(&mut self, controls: Json, actor: &str) {
        let hero = self.hero.clone();
        self.ok(
            "component.patch",
            json!({"entity": hero, "component": "RigInstance", "patch": {"controls": controls}, "actor": actor}),
        );
    }
}

/// A temporary project: the mannequin's model and the hand rig.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("concordia.toml"), "[assets]\n\n[anim]\n\n[rig]\n").unwrap();
    let from =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig/assets/characters");
    std::fs::create_dir_all(root.join("assets/characters")).unwrap();
    for file in ["mannequin.glb", "mannequin.glb.import.ron"] {
        std::fs::copy(from.join(file), root.join("assets/characters").join(file)).unwrap();
    }
    std::fs::create_dir_all(root.join("assets/anim/rigs")).unwrap();
    std::fs::write(root.join(RIG), hand_rig()).unwrap();
    dir
}

fn transform_json(at: [f32; 3], rotation: Quat) -> Json {
    json!({"Transform": {"translation": at, "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]}})
}

fn value(json: &Json) -> Value {
    serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{json}: {e}"))
}

fn transform(value: Value) -> Transform {
    match value {
        Value::Transform(t) => t,
        other => panic!("{other:?}"),
    }
}

/// A curled index and thumb on the left hand.
fn fist() -> Json {
    json!({
        "index_l": transform_json([0.0, -0.07, 0.015], Quat::from_rotation_z(-1.5)),
        "thumb_l": transform_json([0.0, -0.03, 0.04], Quat::from_rotation_z(-1.0)),
    })
}

#[test]
fn pose_save_then_apply_restores_the_controls() {
    let mut stage = Stage::new();
    stage.set_controls(fist(), ANIMATOR);
    let posed = stage.controls();
    let hero = stage.hero.clone();
    let saved = stage.ok(
        "rig.pose_save",
        json!({"entity": hero, "library": LIBRARY, "pose": "fist", "actor": ANIMATOR}),
    );
    assert_eq!(
        saved,
        json!({"controls": ["index_l", "index_r", "thumb_l", "thumb_r"], "created": true, "written": true})
    );
    let text = stage.file(LIBRARY).expect("the library was written");
    let library = read_pose_library(&text).unwrap();
    assert_eq!(
        library.rig.to_string(),
        stage.rig,
        "made for the hero's rig"
    );
    let pose = &library.poses["fist"];
    assert_eq!(pose["index_l"], value(&posed["index_l"]));
    assert_eq!(
        transform(pose["index_r"]).translation,
        Vec3::new(0.0, -0.07, 0.015),
        "an unset control saves its initial value"
    );
    // Only the listed controls, into the same library; the history names each actor.
    let open = stage.ok(
        "rig.pose_save",
        json!({"entity": hero, "library": LIBRARY, "pose": "thumb_only", "controls": ["thumb_l"], "actor": TWEAKER}),
    );
    assert_eq!(open["controls"], json!(["thumb_l"]));
    assert_eq!(open["created"], false);
    let actors: Vec<String> = stage
        .engine
        .document_history(LIBRARY)
        .iter()
        .map(|e| e.actor.to_string())
        .collect();
    assert_eq!(actors, [ANIMATOR, TWEAKER]);

    // Move the fingers, then apply the saved pose: every control is back, in one undo step.
    stage.set_controls(
        json!({"index_l": transform_json([0.0, -0.07, 0.015], Quat::IDENTITY),
               "index_r": transform_json([0.0, -0.05, 0.0], Quat::from_rotation_x(0.3))}),
        TWEAKER,
    );
    let moved = stage.controls();
    let applied = stage.ok(
        "rig.pose_apply",
        json!({"entity": hero, "library": LIBRARY, "pose": "fist", "actor": ANIMATOR}),
    );
    assert_eq!(applied["changed"], true);
    let restored = stage.controls();
    for (name, saved) in pose {
        assert_eq!(value(&restored[name]), *saved, "{name}");
    }
    stage.ok("txn.undo", json!({"actor": ANIMATOR}));
    assert_eq!(stage.controls(), moved, "applying is one undo step");
    stage.ok("txn.redo", json!({"actor": ANIMATOR}));
    let again = stage.ok(
        "rig.pose_apply",
        json!({"entity": hero, "library": LIBRARY, "pose": "fist", "actor": ANIMATOR}),
    );
    assert_eq!(again["changed"], false, "an applied pose changes nothing");

    // A narrower pose leaves the instance's other controls as they are.
    let before = stage.controls();
    stage.ok(
        "rig.pose_apply",
        json!({"entity": hero, "library": LIBRARY, "pose": "thumb_only", "actor": ANIMATOR}),
    );
    let after = stage.controls();
    let keys = |c: &Json| c.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    assert_eq!(keys(&after), keys(&before), "no control dropped");
    for name in ["index_l", "index_r", "thumb_r"] {
        assert_eq!(after[name], before[name], "{name} untouched");
    }

    // A pose name outside the rule is refused before anything is written.
    let library_before = stage.file(LIBRARY);
    let err = stage
        .call(
            "rig.pose_save",
            json!({"entity": hero, "library": LIBRARY, "pose": "bad name", "actor": ANIMATOR}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
    assert_eq!(err.to_jsonrpc()["data"]["pointer"], "/pose", "{err:?}");
    assert!(
        err.to_jsonrpc().to_string().contains("bad_name"),
        "the fix: {err:?}"
    );
    assert_eq!(stage.file(LIBRARY), library_before);
}

#[test]
fn control_keys_name_every_field_of_each_kind() {
    let t = Transform {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::from_rotation_z(30f32.to_radians()),
        scale: Vec3::new(4.0, 5.0, 6.0),
    };
    let keys = control_keys("hand", Value::Transform(t));
    let names: Vec<&str> = keys.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "hand.translation.x",
            "hand.translation.y",
            "hand.translation.z",
            "hand.rotation.x",
            "hand.rotation.y",
            "hand.rotation.z",
            "hand.scale.x",
            "hand.scale.y",
            "hand.scale.z",
        ]
    );
    let values: Vec<f32> = keys.iter().map(|(_, v)| *v).collect();
    assert_eq!(values[..3], [1.0, 2.0, 3.0]);
    assert!(
        values[3].abs() < 1e-4 && values[4].abs() < 1e-4,
        "{values:?}"
    );
    assert!((values[5] - 30.0).abs() < 1e-4, "{values:?}");
    assert_eq!(values[6..], [4.0, 5.0, 6.0]);
    assert_eq!(
        control_keys("aim", Value::Vec3(Vec3::new(7.0, 8.0, 9.0))),
        [
            ("aim.value.x".to_owned(), 7.0),
            ("aim.value.y".to_owned(), 8.0),
            ("aim.value.z".to_owned(), 9.0)
        ]
    );
    assert_eq!(
        control_keys("grip", Value::F32(0.25)),
        [("grip.value".to_owned(), 0.25)]
    );
    assert_eq!(
        control_keys("lock", Value::Bool(true)),
        [("lock.value".to_owned(), 1.0)]
    );
    assert_eq!(
        control_keys("lock", Value::Bool(false)),
        [("lock.value".to_owned(), 0.0)]
    );
    let spin = control_keys(
        "spin",
        Value::Rotation(Quat::from_rotation_x(45f32.to_radians())),
    );
    assert_eq!(spin.len(), 3);
    assert_eq!(spin[0].0, "spin.rotation.x");
    assert!((spin[0].1 - 45.0).abs() < 1e-4, "{spin:?}");
}

#[test]
fn pose_apply_blends_mirrors_and_narrows_through_the_api() {
    let mut stage = Stage::new();
    stage.set_controls(fist(), ANIMATOR);
    let hero = stage.hero.clone();
    stage.ok(
        "rig.pose_save",
        json!({"entity": hero, "library": LIBRARY, "pose": "fist", "controls": ["index_l", "thumb_l"], "actor": ANIMATOR}),
    );
    let saved = read_pose_library(&stage.file(LIBRARY).unwrap())
        .unwrap()
        .poses["fist"]
        .clone();

    // Mirrored at full weight: the right hand takes the reflected left-hand values.
    let mirrored = stage.ok(
        "rig.pose_apply",
        json!({"entity": hero, "library": LIBRARY, "pose": "fist", "mirror": true, "actor": ANIMATOR}),
    );
    let values = &mirrored["values"];
    assert_eq!(
        value(&values["index_r"]),
        mirror_value(saved["index_l"], MirrorAxis::X)
    );
    assert!(values.get("index_l").is_none(), "{values}");

    // Half weight from the right hand's initial value, on one control: lerp and slerp.
    stage.set_controls(json!({"index_r": null}), TWEAKER);
    let half = stage.ok(
        "rig.pose_apply",
        json!({"entity": hero, "library": LIBRARY, "pose": "fist", "mirror": true, "weight": 0.5,
               "controls": ["index_r"], "actor": ANIMATOR}),
    );
    let index = transform(value(&half["values"]["index_r"]));
    assert_eq!(half["values"].as_object().unwrap().len(), 1);
    let target = transform(mirror_value(saved["index_l"], MirrorAxis::X));
    let expected = Quat::IDENTITY.slerp(target.rotation, 0.5);
    assert!(
        index.rotation.abs_diff_eq(expected, 1e-6),
        "{}",
        index.rotation
    );
    assert!(
        index
            .translation
            .abs_diff_eq(Vec3::new(0.0, -0.07, 0.015), 1e-6)
    );

    // Refusals change nothing and say how to fix them.
    let before = stage.controls();
    let refusals = [
        (json!({"pose": "fsit"}), "/pose", "fist"),
        (json!({"pose": "fist", "weight": 2.0}), "/weight", ""),
        (
            json!({"pose": "fist", "controls": ["index_r"]}),
            "/controls",
            "index_l",
        ),
        (
            json!({"pose": "fist", "library": "assets/anim/poses/none.poselib.ron"}),
            "/library",
            "rig.pose_save",
        ),
    ];
    for (extra, at, hint) in refusals {
        let mut params = json!({"entity": hero, "library": LIBRARY, "actor": ANIMATOR});
        for (k, v) in extra.as_object().unwrap() {
            params[k] = v.clone();
        }
        let err = stage.call("rig.pose_apply", params.clone()).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{params}: {err:?}");
        let json = err.to_jsonrpc();
        assert_eq!(json["data"]["pointer"], at, "{params}: {json}");
        assert!(json.to_string().contains(hint), "{params}: {json}");
    }
    assert_eq!(stage.controls(), before);

    // A library made for another rig is refused.
    let other = stage
        .file(LIBRARY)
        .unwrap()
        .replace(&stage.rig, "asset:0193d1a0-0000-7000-8000-000000000001");
    std::fs::write(stage.dir.path().join(LIBRARY), other).unwrap();
    let err = stage
        .call(
            "rig.pose_apply",
            json!({"entity": hero, "library": LIBRARY, "pose": "fist", "actor": ANIMATOR}),
        )
        .unwrap_err();
    assert!(err.message.contains("for rig"), "{err:?}");
}

#[test]
fn pose_apply_to_a_clip_keys_one_frame_in_one_transaction() {
    let mut stage = Stage::new();
    stage.set_controls(fist(), ANIMATOR);
    let hero = stage.hero.clone();
    stage.ok(
        "rig.pose_save",
        json!({"entity": hero, "library": LIBRARY, "pose": "fist", "controls": ["index_l", "thumb_l"], "actor": ANIMATOR}),
    );
    let fist = read_pose_library(&stage.file(LIBRARY).unwrap())
        .unwrap()
        .poses["fist"]
        .clone();
    let rig = stage.rig.clone();
    stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "rig": rig, "frames": 48, "actor": ANIMATOR, "keys": [
            {"channel": "index_l.translation.y", "frame": 0, "value": -0.05},
            {"channel": "index_l.translation.y", "frame": 48, "value": -0.05},
        ]}),
    );
    let before = stage.file(CLIP).unwrap();
    let undo_steps = stage
        .ok("txn.history", json!({}))
        .to_string()
        .matches("rig.pose_apply")
        .count();
    assert_eq!(undo_steps, 0);

    let applied = stage.ok(
        "rig.pose_apply",
        json!({"clip": {"path": CLIP, "frame": 12}, "library": LIBRARY, "pose": "fist", "actor": TWEAKER}),
    );
    assert_eq!(applied["changed"], true, "{applied}");
    // Every field of both controls is keyed at frame 12, at the pose's values.
    let expected: Vec<(String, f32)> = fist
        .iter()
        .flat_map(|(name, value)| control_keys(name, *value))
        .collect();
    assert_eq!(expected.len(), 18, "nine fields per transform control");
    let got = stage.ok("anim.key_get", json!({"path": CLIP, "from": 12, "to": 12}));
    let channels = got["channels"].as_array().unwrap();
    let keyed: Vec<(String, f32)> = channels
        .iter()
        .filter_map(|c| {
            let key = c["keys"].as_array()?.first()?;
            Some((
                c["channel"].as_str()?.to_owned(),
                key["value"].as_f64()? as f32,
            ))
        })
        .collect();
    let mut expected_sorted = expected.clone();
    expected_sorted.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(keyed, expected_sorted);
    let other = stage.ok(
        "anim.key_get",
        json!({"path": CLIP, "channel": "index_l.translation.y"}),
    );
    let frames: Vec<u64> = other["channels"][0]["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["frame"].as_u64().unwrap())
        .collect();
    assert_eq!(frames, [0, 12, 48], "other frames keep their keys");

    // One transaction by the posing actor; undo restores the clip byte for byte.
    let history = stage.engine.document_history(CLIP);
    assert_eq!(history.last().unwrap().actor.to_string(), TWEAKER);
    assert_eq!(history.len(), 2, "key_set, then one pose_apply");
    stage.ok("txn.undo", json!({"actor": TWEAKER}));
    assert_eq!(stage.file(CLIP).as_deref(), Some(before.as_str()));
    stage.ok("txn.redo", json!({"actor": TWEAKER}));

    // Half weight blends from the clip's value sampled at the frame.
    let sampled = stage.ok(
        "anim.key_get",
        json!({"path": CLIP, "channel": "index_l.translation.y", "frames": [36.0]}),
    )["channels"][0]["samples"][0]["value"]
        .as_f64()
        .unwrap() as f32;
    let half = stage.ok(
        "rig.pose_apply",
        json!({"clip": {"path": CLIP, "frame": 36}, "library": LIBRARY, "pose": "fist", "weight": 0.5,
               "controls": ["index_l"], "actor": TWEAKER}),
    );
    let index = transform(value(&half["values"]["index_l"]));
    let target = transform(fist["index_l"]).translation.y;
    assert!(
        (index.translation.y - (sampled + (target - sampled) * 0.5)).abs() < 1e-6,
        "{} from {sampled}",
        index.translation
    );

    // A new clip is created for the library's rig; entity and clip together are refused.
    let made = stage.ok(
        "rig.pose_apply",
        json!({"clip": {"path": "assets/anim/clips/fist.clip.ron", "frame": 0}, "library": LIBRARY,
               "pose": "fist", "mirror": true, "actor": TWEAKER}),
    );
    assert!(made["values"].get("index_r").is_some(), "{made}");
    let new_clip = stage.file("assets/anim/clips/fist.clip.ron").unwrap();
    assert!(new_clip.contains(&rig), "{new_clip}");
    let err = stage
        .call(
            "rig.pose_apply",
            json!({"entity": hero, "clip": {"path": CLIP, "frame": 0}, "library": LIBRARY,
                   "pose": "fist", "actor": TWEAKER}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
}

/// The gate's committed files: the mannequin rig (with its sidecar) and the hand poses.
fn gate_project() -> tempfile::TempDir {
    let dir = project();
    let root = dir.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig");
    std::fs::create_dir_all(root.join("assets/anim/poses")).unwrap();
    for file in [
        "assets/anim/rigs/mannequin.rig.ron",
        "assets/anim/rigs/mannequin.rig.ron.import.ron",
        "assets/anim/poses/hand.poselib.ron",
    ] {
        std::fs::copy(example.join(file), root.join(file)).unwrap();
    }
    dir
}

#[test]
fn the_gate_hand_poses_apply_and_mirror_on_the_mannequin() {
    let dir = gate_project();
    let rig = Arc::new(RigModule::new());
    let assets = AssetsModule::new(dir.path())
        .with_importer(Arc::new(concordia_import_gltf::GltfImporter))
        .with_importer(rig.importer());
    let mut config = EngineConfig::new(dir.path());
    config.modules = vec![
        Arc::new(assets),
        Arc::new(concordia_anim::AnimModule::new().with_clip_rig(rig.clip_rig())),
        rig,
    ];
    config.threads = NonZeroUsize::MIN;
    config.journal.sync = false;
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let mut ok = |method: &str, params: Json| {
        engine
            .call(session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    };
    ok(
        "scene.new",
        json!({"path": "scenes/gate.scene.ron", "name": "Gate", "actor": ANIMATOR}),
    );
    ok(
        "asset.import",
        json!({"path": "assets/characters/mannequin.glb", "actor": ANIMATOR}),
    );
    let imported = ok(
        "asset.import",
        json!({"path": "assets/anim/rigs/mannequin.rig.ron", "actor": ANIMATOR}),
    );
    let library_text = std::fs::read_to_string(dir.path().join(LIBRARY)).unwrap();
    let library = read_pose_library(&library_text).unwrap();
    let rig_ref = format!("asset:{}", imported["id"].as_str().unwrap());
    assert_eq!(
        library.rig.to_string(),
        rig_ref,
        "the library names the committed rig's id"
    );
    let checked = ok(
        "rig.validate",
        json!({"path": "assets/anim/rigs/mannequin.rig.ron"}),
    );
    assert_eq!(checked["ok"], true, "{checked:#}");
    let hero = ok(
        "entity.spawn",
        json!({"actor": ANIMATOR, "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Skinned": {"skin": SKIN},
            "RigInstance": {"rig": rig_ref},
        }}),
    )["id"]
        .clone();
    for name in ["open", "fist", "point"] {
        for mirror in [false, true] {
            let applied = ok(
                "rig.pose_apply",
                json!({"entity": hero, "library": LIBRARY, "pose": name, "mirror": mirror, "actor": ANIMATOR}),
            );
            let pose = &library.poses[name];
            for (control, saved) in pose {
                let (target, expected) = if mirror {
                    (
                        control.replace("_l", "_r"),
                        mirror_value(*saved, MirrorAxis::X),
                    )
                } else {
                    (control.clone(), *saved)
                };
                assert_eq!(
                    value(&applied["values"][&target]),
                    expected,
                    "{name} {mirror} {target}"
                );
            }
        }
    }
    let evaluated = ok("rig.evaluate", json!({"entity": hero}));
    assert!(
        evaluated["stats"]["rejected_writes"] == 0,
        "the posed fingers solve: {evaluated:#}"
    );

    // Unset controls save what the bound rig runs with: 12.5's setup puts the foot control at
    // the foot bone (the file's initial is the identity).
    let saved = ok(
        "rig.pose_save",
        json!({"entity": hero, "library": LIBRARY, "pose": "stance", "controls": ["foot_l_ik"], "actor": ANIMATOR}),
    );
    assert_eq!(saved["controls"], json!(["foot_l_ik"]));
    let text = std::fs::read_to_string(dir.path().join(LIBRARY)).unwrap();
    let stance = read_pose_library(&text).unwrap().poses["stance"]["foot_l_ik"];
    assert_eq!(stance, value(&evaluated["controls"]["foot_l_ik"]));
    assert_ne!(
        transform(stance).translation,
        Vec3::ZERO,
        "the setup value, not the file's identity"
    );
}
