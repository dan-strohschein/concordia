//! The `rig.*` methods through the Engine API (12.9), headless: `rig.validate`, `rig.apply` (one
//! undoable document edit), `rig.evaluate` and hot reload into a running play world, on 12.0a's
//! strider.

use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{
    ApiErrorKind, Engine, EngineConfig, EngineModule, params_schema, result_schema,
};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_core::log::LogRing;
use concordia_core::math::Vec3;
use concordia_rig::engine::RigModule;
use serde_json::{Value, json};
use tracing_subscriber::layer::SubscriberExt;

const RIGGER: &str = "agent:rigger";
const TUNER: &str = "agent:tuner";
const RIG: &str = "assets/anim/rigs/strider.rig.ron";
const NEW: &str = "assets/anim/rigs/leg.rig.ron";
const LEGS: [&str; 4] = ["fl", "fr", "bl", "br"];

/// The strider's skin, as its committed sidecar names it.
const SKIN: &str = "asset:01a238a6-4bd0-7681-a3cf-f66d8d0f1805#skin/0";

/// Each foot planted at a world-space control, by parameter `gain`.
fn foot_rig(gain: f32) -> String {
    let controls: Vec<String> = LEGS
        .iter()
        .map(|leg| format!(r#""foot_{leg}": (value: Transform, space: World, initial: Some(Transform((translation: (0.0, 0.0, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0)))))"#))
        .collect();
    let units: Vec<String> = LEGS
        .iter()
        .map(|leg| format!(r#""plant_{leg}": SetBone(bone: "leg_{leg}_foot", space: Component, value: Control("foot_{leg}"), weight: Param("gain"), propagate: true)"#))
        .collect();
    let forward: Vec<String> = LEGS.iter().map(|l| format!("\"plant_{l}\"")).collect();
    format!(
        "Rig(version: 1, skeleton: \"{SKIN}\", params: {{\"gain\": F32({gain:?})}}, controls: {{{}}}, units: {{{}}}, forward: [{}])\n",
        controls.join(", "),
        units.join(", "),
        forward.join(", ")
    )
}

/// A project with the strider and its foot rig (`[assets]`, `[anim]`, `[rig]`; no renderer),
/// open on an empty scene with both imported.
struct Stage {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    rig: String,
}

impl Stage {
    fn new(ring: Option<Arc<LogRing>>) -> Self {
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
        config.log_ring = ring;
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            dir,
            engine,
            session,
            rig: String::new(),
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/rig.scene.ron", "name": "Rig", "actor": RIGGER}),
        );
        stage.ok(
            "asset.import",
            json!({"path": "assets/characters/strider.glb", "actor": RIGGER}),
        );
        let id = stage.ok("asset.import", json!({"path": RIG, "actor": RIGGER}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        stage.rig = format!("asset:{id}");
        stage
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    fn file(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.path().join(rel)).ok()
    }

    fn apply(&mut self, path: &str, edits: Value, actor: &str) -> Value {
        self.ok(
            "rig.apply",
            json!({"path": path, "edits": edits, "actor": actor}),
        )
    }

    /// A strider at the origin with the foot rig in `mode`, its feet at targets near it.
    fn strider(&mut self, mode: &str) -> Value {
        let mut controls = serde_json::Map::new();
        for (k, leg) in LEGS.iter().enumerate() {
            controls.insert(format!("foot_{leg}"), transform([0.4 * k as f32, 0.1, 0.6]));
        }
        let rig = self.rig.clone();
        self.ok(
            "entity.spawn",
            json!({"actor": RIGGER, "components": {
                "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Skinned": {"skin": SKIN},
                "RigInstance": {"rig": rig, "mode": mode, "controls": controls},
            }}),
        )["id"]
            .clone()
    }

    /// Bone `bone`'s world translation in the play world, as `anim.inspect` reports it.
    fn bone_world(&mut self, entity: &Value, bone: &str) -> Vec3 {
        let report = self.ok("anim.inspect", json!({"entity": entity}));
        world_of(&report, bone)
    }
}

fn transform(at: [f32; 3]) -> Value {
    json!({"Transform": {"translation": at, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}})
}

/// Bone `bone`'s world translation in a report with `bones`.
fn world_of(report: &Value, bone: &str) -> Vec3 {
    let bone = report["bones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == bone)
        .unwrap_or_else(|| panic!("no {bone} in {report}"));
    serde_json::from_value(bone["world"]["translation"].clone()).unwrap()
}

/// A temporary project: the strider's model and the foot rig.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("concordia.toml"), "[assets]\n\n[anim]\n\n[rig]\n").unwrap();
    let from =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/m12-rig/assets/characters");
    std::fs::create_dir_all(root.join("assets/characters")).unwrap();
    for file in ["strider.glb", "strider.glb.import.ron"] {
        std::fs::copy(from.join(file), root.join("assets/characters").join(file)).unwrap();
    }
    std::fs::create_dir_all(root.join("assets/anim/rigs")).unwrap();
    std::fs::write(root.join(RIG), foot_rig(1.0)).unwrap();
    dir
}

/// The edits that build the front-left leg's two-bone IK from an empty rig.
fn leg_ik_edits() -> Value {
    json!([
        {"AddControl": {"name": "foot_ik", "control": {"value": "Vec3", "space": "Root"}}},
        {"AddControl": {"name": "knee_pole", "control": {"value": "Vec3", "space": "Root",
            "initial": {"Vec3": [0.9, 0.9, 1.4]}}}},
        {"SetParam": {"name": "ik_weight", "value": {"F32": 1.0}}},
        {"AddUnit": {"name": "leg_fl", "unit": {"TwoBoneIk": {
            "root": "leg_fl_upper", "mid": "leg_fl_lower", "tip": "leg_fl_foot",
            "target": {"Control": "foot_ik"}, "pole": {"Control": "knee_pole"},
            "max_stretch": {"Lit": {"F32": 1.0}}, "weight": {"Param": "ik_weight"}}}}},
        {"SetEvent": {"event": "Forward", "units": ["leg_fl"]}},
    ])
}

fn diagnostics(result: &Value) -> &Vec<Value> {
    result["diagnostics"].as_array().unwrap()
}

#[test]
fn rig_apply_is_attributed_and_undoable() {
    let mut stage = Stage::new(None);
    // A new rig built over the API from nothing: the mannequin-style leg IK on the strider.
    let built = stage.ok(
        "rig.apply",
        json!({"path": NEW, "skeleton": SKIN, "edits": leg_ik_edits(), "actor": RIGGER}),
    );
    assert_eq!(built["ok"], true, "{built:#}");
    assert_eq!(
        (built["applied"].clone(), built["written"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(built["note"], Value::Null, "bones were checked: {built:#}");
    let first = stage.file(NEW).expect("the rig was written");
    assert_eq!(
        concordia_rig::write_rig(&concordia_rig::read_rig(&first).unwrap()).unwrap(),
        first,
        "written canonically"
    );

    let tuned = stage.apply(
        NEW,
        json!([{"SetInput": {"unit": "leg_fl", "input": "weight", "value": {"Lit": {"F32": 0.5}}}}]),
        TUNER,
    );
    assert_eq!(tuned["ok"], true, "{tuned:#}");
    let second = stage.file(NEW).unwrap();
    assert!(second.contains("weight: Lit(F32(0.5))"), "{second}");

    // Each edit is the document's history, with its actor; an identical edit writes nothing.
    let history = stage.engine.document_history(NEW);
    let actors: Vec<String> = history.iter().map(|e| e.actor.to_string()).collect();
    assert_eq!(actors, vec![RIGGER.to_owned(), TUNER.to_owned()]);
    assert_eq!(history[0].before, None);
    let again = stage.apply(
        NEW,
        json!([{"SetInput": {"unit": "leg_fl", "input": "weight", "value": {"Lit": {"F32": 0.5}}}}]),
        TUNER,
    );
    assert_eq!(again["written"], false, "{again:#}");
    let txns = stage.ok("txn.history", json!({}));
    assert!(txns.to_string().contains(TUNER), "{txns}");

    // Undo is byte-identical, back to no file; redo brings each text back.
    stage.ok("txn.undo", json!({"actor": RIGGER}));
    assert_eq!(stage.file(NEW).as_deref(), Some(first.as_str()));
    stage.ok("txn.undo", json!({"actor": RIGGER}));
    assert_eq!(
        stage.file(NEW),
        None,
        "undoing the first edit removes the new file"
    );
    stage.ok("txn.redo", json!({"actor": RIGGER}));
    stage.ok("txn.redo", json!({"actor": RIGGER}));
    assert_eq!(stage.file(NEW).as_deref(), Some(second.as_str()));

    // A new file without a skeleton is an error naming the parameter.
    let err = stage
        .call(
            "rig.apply",
            json!({"path": "assets/anim/rigs/none.rig.ron", "edits": [], "actor": RIGGER}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
    assert!(err.message.contains("skeleton"), "{err:?}");
}

#[test]
fn rig_apply_with_an_invalid_patch_changes_nothing() {
    let mut stage = Stage::new(None);
    let before = stage.file(RIG).unwrap();
    let history = stage.ok("txn.history", json!({}))["entries"].clone();
    let refuse = |stage: &mut Stage, edits: Value| {
        let result = stage.apply(RIG, edits, TUNER);
        assert_eq!(
            (
                result["applied"].clone(),
                result["written"].clone(),
                result["ok"].clone()
            ),
            (json!(false), json!(false), json!(false)),
            "{result:#}"
        );
        assert_eq!(
            stage.file(RIG).as_deref(),
            Some(before.as_str()),
            "file untouched"
        );
        result
    };

    // A good edit followed by one naming a missing unit: neither applies.
    let missing = refuse(
        &mut stage,
        json!([
            {"SetParam": {"name": "gain", "value": {"F32": 0.25}}},
            {"RemoveUnit": {"name": "plant_fx"}},
        ]),
    );
    let d = &diagnostics(&missing)[0];
    assert_eq!(d["kind"], "UnknownName", "{missing:#}");
    assert_eq!(d["path"], "/units/plant_fx");
    assert!(
        d["message"]
            .as_str()
            .unwrap()
            .starts_with("edit 1 (RemoveUnit)"),
        "{d}"
    );
    assert!(d["suggestion"].as_str().unwrap().contains("plant_f"), "{d}");

    // Every refused edit is reported: a taken name and a misspelt input.
    let both = refuse(
        &mut stage,
        json!([
            {"AddControl": {"name": "foot_fl", "control": {"value": "Vec3"}}},
            {"SetInput": {"unit": "plant_fl", "input": "wieght", "value": {"Lit": {"F32": 0.5}}}},
            {"SetInput": {"unit": "plant_fl", "input": "bone", "value": {"Lit": {"F32": 0.5}}}},
        ]),
    );
    let kinds: Vec<(&str, &str)> = diagnostics(&both)
        .iter()
        .map(|d| (d["kind"].as_str().unwrap(), d["path"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("Edit", "/controls/foot_fl"),
            ("UnknownName", "/units/plant_fl/SetBone/wieght"),
            ("Edit", "/units/plant_fl/SetBone/bone"),
        ],
        "{both:#}"
    );
    assert!(
        diagnostics(&both)[1]["suggestion"]
            .as_str()
            .unwrap()
            .contains("`weight`"),
        "{both:#}"
    );

    // A value outside its reflected range is refused by the API before any edit runs.
    let err = stage
        .call(
            "rig.apply",
            json!({"path": RIG, "actor": TUNER, "edits": [{"ReplaceControl": {"name": "foot_fl",
                "control": {"value": "Transform",
                    "shape": {"kind": "Box", "size": 0.0, "color": [1.0, 1.0, 1.0]}}}}]}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
    assert!(
        err.message
            .contains("/edits/0/ReplaceControl/control/shape/size"),
        "{err:?}"
    );
    assert_eq!(
        stage.file(RIG).as_deref(),
        Some(before.as_str()),
        "file untouched"
    );
    assert_eq!(
        stage.ok("txn.history", json!({}))["entries"],
        history,
        "no transaction"
    );

    // A well-formed edit that breaks a reference is written (rigs are built in steps), with
    // what to fix next.
    let broken = stage.apply(
        RIG,
        json!([{"SetInput": {"unit": "plant_fl", "input": "value", "value": {"Control": "foot_xl"}}}]),
        TUNER,
    );
    assert_eq!(
        (
            broken["applied"].clone(),
            broken["written"].clone(),
            broken["ok"].clone()
        ),
        (json!(true), json!(true), json!(false)),
        "{broken:#}"
    );
    assert_eq!(diagnostics(&broken)[0]["kind"], "UnknownName", "{broken:#}");
    assert_ne!(stage.file(RIG).as_deref(), Some(before.as_str()));

    // A file that doesn't parse can't be patched: its problems come back, and it stays as is.
    std::fs::write(stage.dir.path().join(RIG), "Rig(version: 1, skeleton: ").unwrap();
    let unreadable = stage.apply(RIG, json!([{"RemoveParam": {"name": "gain"}}]), TUNER);
    assert_eq!(unreadable["applied"], false, "{unreadable:#}");
    assert_eq!(diagnostics(&unreadable)[0]["kind"], "Schema");
    assert_eq!(
        stage.file(RIG).as_deref(),
        Some("Rig(version: 1, skeleton: ")
    );
}

#[test]
fn rig_validate_works_without_a_gpu() {
    // No [render] module: nothing here can open a device.
    let mut stage = Stage::new(None);
    let ok = stage.ok("rig.validate", json!({"path": RIG}));
    assert_eq!(ok["ok"], true, "{ok:#}");
    assert_eq!(
        ok["note"],
        Value::Null,
        "bones checked against the imported skin"
    );
    let units: Vec<(&str, &str)> = ok["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| (u["name"].as_str().unwrap(), u["unit"].as_str().unwrap()))
        .collect();
    assert_eq!(
        units,
        vec![
            ("plant_bl", "SetBone"),
            ("plant_br", "SetBone"),
            ("plant_fl", "SetBone"),
            ("plant_fr", "SetBone"),
        ]
    );
    assert_eq!(
        ok["controls"][0],
        json!({"name": "foot_bl", "value": "Transform", "space": "World"})
    );
    let rig = stage.rig.clone();
    assert_eq!(
        stage.ok("rig.validate", json!({"rig": rig})),
        ok,
        "by asset"
    );

    // Every problem at once, with bones against the skeleton.
    let bad = foot_rig(1.0)
        .replace("leg_fl_foot", "leg_fl_fot")
        .replace("Param(\"gain\")", "Param(\"gian\")");
    std::fs::write(stage.dir.path().join(RIG), bad).unwrap();
    let result = stage.ok("rig.validate", json!({"path": RIG}));
    assert_eq!(result["ok"], false);
    let kinds: Vec<&str> = diagnostics(&result)
        .iter()
        .map(|d| d["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"MissingBone"), "{result:#}");
    assert_eq!(
        kinds.iter().filter(|k| **k == "UnknownName").count(),
        4,
        "every gain: {result:#}"
    );
    let bone = diagnostics(&result)
        .iter()
        .find(|d| d["kind"] == "MissingBone")
        .unwrap();
    assert!(
        bone["suggestion"].as_str().unwrap().contains("leg_fl_foot"),
        "{bone}"
    );

    // Text that doesn't parse is a result too; a missing file or no target is an error.
    std::fs::write(stage.dir.path().join(RIG), "Rig(version: 1, skeleton: ").unwrap();
    let syntax = stage.ok("rig.validate", json!({"path": RIG}));
    assert_eq!(syntax["ok"], false);
    assert_eq!(diagnostics(&syntax)[0]["kind"], "Schema");
    assert_eq!(syntax["units"], json!([]));
    let missing = stage
        .call(
            "rig.validate",
            json!({"path": "assets/anim/rigs/none.rig.ron"}),
        )
        .unwrap_err();
    assert_eq!(missing.kind, ApiErrorKind::InvalidParams);
    assert!(missing.message.contains("none.rig.ron"), "{missing:?}");
    let neither = stage.call("rig.validate", json!({})).unwrap_err();
    assert_eq!(neither.kind, ApiErrorKind::InvalidParams);
}

#[test]
fn rig_evaluate_matches_the_runtime_pose() {
    let mut stage = Stage::new(None);
    let walker = stage.strider("Simulation");
    let reed = stage.strider("Presentation");

    // The edit world: the pose the viewport shows, with a control overridden for this call only.
    let edit = stage.ok(
        "rig.evaluate",
        json!({"entity": walker, "controls": {"foot_fl": transform([0.7, 0.4, -0.3])}}),
    );
    assert!(
        (world_of(&edit, "leg_fl_foot") - Vec3::new(0.7, 0.4, -0.3)).length() < 1e-4,
        "{edit:#}"
    );
    let control: Vec3 =
        serde_json::from_value(edit["controls"]["foot_fl"]["Transform"]["translation"].clone())
            .unwrap();
    assert_eq!(control, Vec3::new(0.7, 0.4, -0.3), "{edit:#}");
    assert_eq!(edit["stats"]["units_run"], 4, "{edit:#}");
    assert_eq!(edit["event"], "Forward");
    let stored = stage.ok(
        "component.get",
        json!({"entity": walker, "component": "RigInstance"}),
    );
    let stored: Vec3 = serde_json::from_value(
        stored["value"]["controls"]["foot_fl"]["Transform"]["translation"].clone(),
    )
    .unwrap();
    assert_eq!(stored, Vec3::new(0.0, 0.1, 0.6), "nothing was written");

    // The play world, same tick: equal to the Pose `rig.solve` wrote, bone for bone.
    stage.ok("sim.step", json!({"ticks": 2}));
    let runtime = stage.ok("anim.inspect", json!({"entity": walker}));
    let evaluated = stage.ok("rig.evaluate", json!({"entity": walker, "world": "play"}));
    assert_eq!(evaluated["note"], Value::Null);
    assert_eq!(
        evaluated["bones"], runtime["bones"],
        "Simulation rig: {evaluated:#}"
    );
    assert_eq!(
        world_of(&evaluated, "leg_fl_foot"),
        stage.bone_world(&walker, "leg_fl_foot")
    );

    // A Presentation rig: equal to the PresentedPose `rig.present` wrote.
    let presented = stage.ok(
        "component.get",
        json!({"entity": reed, "component": "PresentedPose", "world": "play"}),
    );
    let shown = stage.ok("rig.evaluate", json!({"entity": reed, "world": "play"}));
    let locals: Vec<Value> = shown["bones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["local"].clone())
        .collect();
    assert_eq!(json!(locals), presented["value"]["bones"], "{shown:#}");

    // Unknown controls and values of the wrong kind are errors.
    let err = stage
        .call(
            "rig.evaluate",
            json!({"entity": walker, "controls": {"foot_fx": transform([0.0, 0.0, 0.0])}}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
    assert!(err.to_string().contains("foot_f"), "{err:?}");
    let err = stage
        .call(
            "rig.evaluate",
            json!({"entity": walker, "controls": {"foot_fl": {"F32": 1.0}}}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
}

#[test]
fn broken_rig_keeps_the_last_good_program_running() {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(512).unwrap()));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        let mut stage = Stage::new(Some(Arc::clone(&ring)));
        let strider = stage.strider("Simulation");
        stage.ok("sim.step", json!({"ticks": 1}));
        let planted = stage.bone_world(&strider, "leg_fl_foot");
        assert!(
            (planted - Vec3::new(0.0, 0.1, 0.6)).length() < 1e-4,
            "{planted}"
        );

        // A rig edit that binds reaches the running world at the next tick.
        let half = stage.apply(
            RIG,
            json!([{"SetParam": {"name": "gain", "value": {"F32": 0.5}}}]),
            TUNER,
        );
        assert_eq!(half["ok"], true, "{half:#}");
        stage.ok("sim.step", json!({"ticks": 1}));
        let reloaded = stage.bone_world(&strider, "leg_fl_foot");
        assert!(
            (reloaded - planted).length() > 0.05,
            "the new gain runs: {reloaded} vs {planted}"
        );

        // A broken edit is written, but the world keeps the last good program, and says why.
        let broken = stage.apply(
            RIG,
            json!([{"SetInput": {"unit": "plant_fl", "input": "value", "value": {"Control": "foot_xl"}}}]),
            TUNER,
        );
        assert_eq!(
            (broken["written"].clone(), broken["ok"].clone()),
            (json!(true), json!(false))
        );
        stage.ok("sim.step", json!({"ticks": 3}));
        let kept = stage.bone_world(&strider, "leg_fl_foot");
        assert!(
            (kept - reloaded).length() < 1e-5,
            "last good program: {kept} vs {reloaded}"
        );
        let records = stage.ok("log.tail", json!({"level": "warn"}))["records"].clone();
        assert!(
            records
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["target"] == "concordia::rig"
                    && r["message"].as_str().unwrap().contains("last good")
                    && r.to_string().contains(RIG)),
            "{records:#}"
        );

        // Fixed again, back at full gain: the world follows.
        let fixed = stage.apply(
            RIG,
            json!([
                {"SetInput": {"unit": "plant_fl", "input": "value", "value": {"Control": "foot_fl"}}},
                {"SetParam": {"name": "gain", "value": {"F32": 1.0}}},
            ]),
            TUNER,
        );
        assert_eq!(fixed["ok"], true, "{fixed:#}");
        stage.ok("sim.step", json!({"ticks": 1}));
        let back = stage.bone_world(&strider, "leg_fl_foot");
        assert!((back - planted).length() < 1e-4, "{back} vs {planted}");
        let records = stage.ok("log.tail", json!({"level": "info"}))["records"].clone();
        let reloads = records
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["target"] == "concordia::rig" && r["message"] == "rig reloaded")
            .count();
        assert_eq!(reloads, 2, "{records:#}");

        // Undo reloads too: back to the broken text, so the fixed program keeps running.
        stage.ok("txn.undo", json!({"actor": TUNER}));
        stage.ok("sim.step", json!({"ticks": 1}));
        assert!((stage.bone_world(&strider, "leg_fl_foot") - back).length() < 1e-5);
    });
}

#[test]
fn method_schemas_snapshot() {
    let module = RigModule::new();
    let schemas: Vec<Value> = module
        .methods()
        .iter()
        .map(|m| {
            json!({"name": m.name, "mutates": m.mutates, "docs": m.docs,
                "params": params_schema(m), "result": result_schema(m)})
        })
        .collect();
    insta::assert_json_snapshot!(schemas);
}

#[test]
fn rig_methods_are_agent_tools_and_only_apply_mutates() {
    let module = RigModule::new();
    let names: Vec<_> = module
        .methods()
        .iter()
        .map(|m| (m.name, m.mutates, m.is_agent_tool()))
        .collect();
    assert_eq!(
        names,
        vec![
            ("rig.validate", false, true),
            ("rig.apply", true, true),
            ("rig.evaluate", false, true),
        ]
    );
}
