//! `rig.pose_save` and `rig.pose_apply` through the Engine API (12.12), headless, on 12.0a's
//! mannequin with a hand rig.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{ApiErrorKind, Engine, EngineConfig};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_core::math::{Quat, Vec3};
use concordia_rig::engine::RigModule;
use concordia_rig::format::{MirrorAxis, Value};
use concordia_rig::pose_library::{mirror_value, read_pose_library};
use concordia_scene::builtin::Transform;
use serde_json::{Value as Json, json};

const ANIMATOR: &str = "agent:animator";
const TWEAKER: &str = "agent:tweaker";
const RIG: &str = "assets/anim/rigs/hand.rig.ron";
const LIBRARY: &str = "assets/anim/poses/hand.poselib.ron";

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
            Arc::new(concordia_anim::AnimModule::new()),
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
