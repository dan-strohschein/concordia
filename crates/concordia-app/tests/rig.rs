//! `[rig]` through the Engine API (M12 12.6b, ADR-0262): 12.0a's strider with a foot rig, driven
//! by scripts, recorded and replayed, and shown in the edit world while a control is dragged.

use std::path::Path;
use std::sync::Arc;

use concordia_api::{ApiErrorKind, Engine, EngineConfig, EngineModule, WorldSel};
use concordia_app::Project;
use concordia_assets::AssetsModule;
use concordia_core::id::{EntityId, SessionId};
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_rig::engine::{RigInstance, RigModule};
use concordia_rig::format::Value as RigValue;
use concordia_scene::builtin::Transform;
use concordia_script_guest::{ModuleDesc, Phase, RunCtx, describe_type, processor};
use concordia_scripting::{ScriptsConfig, ScriptsModule};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) const ACTOR: &str = "agent:test";
pub(crate) const HUMAN: &str = "human:animator";
pub(crate) const RIG: &str = "assets/anim/rigs/strider.rig.ron";
const REPLAY: &str = "tests/replays/strider.replay.ron";
const LEGS: [&str; 4] = ["fl", "fr", "bl", "br"];

/// The strider's skin, as its committed sidecar names it.
pub(crate) const SKIN: &str = "asset:01a238a6-4bd0-7681-a3cf-f66d8d0f1805#skin/0";

/// The foot rig: each foot planted at a world-space control by parameter `gain` (default
/// `gain`).
pub(crate) fn foot_rig(gain: f32) -> String {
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

/// A rig that does nothing.
fn idle_rig() -> String {
    format!("Rig(version: 1, skeleton: \"{SKIN}\")\n")
}

/// A project with the strider's character and its foot rig, open on an empty scene.
pub(crate) struct Stage {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) engine: Engine,
    pub(crate) session: SessionId,
    pub(crate) rig: String,
}

impl Stage {
    /// `manifest` plus the project's modules and then `extra`.
    pub(crate) fn new(manifest: &str, extra: Vec<Arc<dyn EngineModule>>) -> Self {
        let dir = project(manifest);
        let project = Project::load(dir.path()).unwrap();
        let mut config: EngineConfig = project.engine_config().unwrap();
        config.modules.extend(extra);
        config.deterministic_ids = Some(12);
        Self::open(dir, config)
    }

    pub(crate) fn open(dir: tempfile::TempDir, config: EngineConfig) -> Self {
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
            json!({"path": "scenes/rig.scene.ron", "name": "Rig", "actor": ACTOR}),
        );
        stage.ok(
            "asset.import",
            json!({"path": "assets/characters/strider.glb", "actor": ACTOR}),
        );
        let id = stage.ok("asset.import", json!({"path": RIG, "actor": ACTOR}))["id"]
            .as_str()
            .unwrap()
            .to_owned();
        stage.rig = format!("asset:{id}");
        stage
    }

    pub(crate) fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }

    pub(crate) fn err(&mut self, method: &str, params: Value) -> concordia_api::ApiError {
        self.engine
            .call(self.session, method, params.clone())
            .expect_err(method)
    }

    /// A strider at `x` with the foot rig in `mode`, its feet at targets near it, walking along
    /// +z if `walking`.
    pub(crate) fn strider(&mut self, x: f32, mode: &str, walking: bool) -> Value {
        let mut controls = serde_json::Map::new();
        for (k, leg) in LEGS.iter().enumerate() {
            controls.insert(
                format!("foot_{leg}"),
                json!({"Transform": {"translation": [x + 0.4 * k as f32, 0.1, 0.6], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}}),
            );
        }
        let mut components = json!({
            "Transform": {"translation": [x, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Skinned": {"skin": SKIN},
            "RigInstance": {"rig": self.rig, "mode": mode, "controls": controls},
        });
        if walking {
            components["Velocity"] = json!({"linear": [0.0, 0.0, 0.7], "angular": [0.0, 0.2, 0.0]});
        }
        self.ok(
            "entity.spawn",
            json!({"components": components, "actor": ACTOR}),
        )["id"]
            .clone()
    }

    /// Rewrites the rig file and re-imports it.
    pub(crate) fn rewrite_rig(&mut self, text: &str) {
        std::fs::write(self.dir.path().join(RIG), text).unwrap();
        self.ok("asset.import", json!({"path": RIG, "actor": ACTOR}));
    }

    /// Records `ticks` ticks with a checkpoint every 60.
    fn record(&mut self, ticks: u32) {
        self.ok(
            "replay.record",
            json!({"action": "start", "path": REPLAY, "checkpoint_every": 60}),
        );
        self.ok("sim.step", json!({"ticks": ticks}));
        self.ok("replay.record", json!({"action": "stop"}));
    }

    fn replay(&self) -> concordia_replay::Replay {
        concordia_replay::read_replay(
            &std::fs::read_to_string(self.dir.path().join(REPLAY)).unwrap(),
        )
        .unwrap()
    }

    /// Bone `bone`'s world translation in the play world.
    fn bone_world(&mut self, entity: &Value, bone: &str) -> Vec3 {
        let report = self.ok("anim.inspect", json!({"entity": entity}));
        let bone = report["bones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["name"] == bone)
            .unwrap_or_else(|| panic!("no {bone} in {report}"));
        serde_json::from_value(bone["world"]["translation"].clone()).unwrap()
    }
}

/// A temporary project: `manifest`, the strider's model and the foot rig.
pub(crate) fn project(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("concordia.toml"), manifest).unwrap();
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

pub(crate) const PLAY: &str = "[assets]\n\n[anim]\n\n[rig]\n\n[replay]\n";

/// `rigdrv.Goal`: where a script wants the front-left foot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "rigdrv.Goal", default)]
struct Goal {
    /// The foot's world position.
    at: Vec3,
}

/// A gameplay module (`rigdrv`) that sets the strider's `foot_fl` control by name, writing the
/// whole `RigInstance` (ADR-0062).
struct RigDriver;

impl concordia_script_guest::Module for RigDriver {
    fn describe() -> ModuleDesc {
        ModuleDesc {
            name: "rigdrv".into(),
            version: 1,
            types: Vec::new(),
            components: vec![describe_type::<Goal>()],
            signals: Vec::new(),
            traits: Vec::new(),
            processors: vec![
                processor("rigdrv.reach", Phase::PostPhysics)
                    .reads::<Goal>()
                    .writes::<RigInstance>()
                    .build(),
            ],
            ..Default::default()
        }
    }

    fn run(name: &str, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        if name != "rigdrv.reach" {
            return Err(format!("unknown processor {name}"));
        }
        let goals: Vec<Goal> = ctx.read()?;
        let mut rigs: Vec<RigInstance> = ctx.read()?;
        for (rig, goal) in rigs.iter_mut().zip(&goals) {
            rig.controls.insert(
                "foot_fl".into(),
                RigValue::Transform(Transform {
                    translation: goal.at,
                    ..Transform::default()
                }),
            );
        }
        ctx.write(&rigs)
    }
}

#[test]
fn script_sets_a_control_by_name_and_the_rig_follows() {
    let dir = project(PLAY);
    let scripts: Arc<dyn EngineModule> =
        Arc::new(ScriptsModule::new(ScriptsConfig::for_project(dir.path(), 5)).link::<RigDriver>());
    let mut config = Project::load(dir.path()).unwrap().engine_config().unwrap();
    config.modules.push(scripts);
    config.deterministic_ids = Some(12);
    let mut stage = Stage::open(dir, config);
    let strider = stage.strider(0.0, "Simulation", false);
    let goal = Vec3::new(0.9, 0.35, 1.2);
    stage.ok(
        "component.set",
        json!({"entity": strider, "component": "rigdrv.Goal", "value": {"at": goal}, "actor": ACTOR}),
    );
    stage.ok("sim.step", json!({"ticks": 1}));
    let rig = stage.ok(
        "component.get",
        json!({"entity": strider, "component": "RigInstance", "world": "play"}),
    );
    assert_eq!(
        rig["value"]["controls"]["foot_fl"]["Transform"]["translation"],
        json!([goal.x, goal.y, goal.z]),
        "the script wrote the control by name: {rig}"
    );
    // The script runs in PostPhysics and the rig in FrameEnd: the foot is there the same tick.
    let foot = stage.bone_world(&strider, "leg_fl_foot");
    assert!(
        (foot - goal).length() < 1e-4,
        "the foot follows the script's control: {foot} vs {goal}"
    );
    let other = stage.bone_world(&strider, "leg_fr_foot");
    assert!(
        (other - Vec3::new(0.4, 0.1, 0.6)).length() < 1e-4,
        "the other feet keep their own controls: {other}"
    );
}

#[test]
fn replay_of_a_simulation_rig_verifies() {
    let mut stage = Stage::new(PLAY, Vec::new());
    for i in 0..4 {
        stage.strider(i as f32 * 2.0, "Simulation", true);
    }
    stage.record(600);
    let replay = stage.replay();
    let rigs: Vec<_> = replay
        .header
        .modules
        .iter()
        .filter(|m| m.module == "rig")
        .collect();
    assert_eq!(rigs.len(), 1, "{:?}", replay.header.modules);
    assert_eq!((rigs[0].name.as_str(), rigs[0].kind.as_str()), (RIG, "rig"));
    let checkpoints: Vec<&String> = replay.checkpoints.iter().map(|c| &c.world).collect();
    assert_eq!(checkpoints.len(), 11, "ticks 0, 60, …, 600");
    let distinct: std::collections::BTreeSet<_> = checkpoints.iter().collect();
    assert_eq!(
        distinct.len(),
        11,
        "the walking striders change every checkpoint"
    );
    let run = stage.ok("replay.run", json!({"path": REPLAY}));
    assert_eq!(run["ok"], true, "{run}");
    assert_eq!(run["matched"], 11, "{run}");
}

#[test]
fn changing_a_simulation_rig_refuses_the_replay_with_its_fingerprint() {
    let mut stage = Stage::new(PLAY, Vec::new());
    stage.strider(0.0, "Simulation", true);
    stage.record(120);
    let recorded = stage.replay().header.modules;
    stage.rewrite_rig(&foot_rig(0.5));
    let err = stage.err("replay.run", json!({"path": REPLAY}));
    assert_eq!(err.kind, ApiErrorKind::ReplayMismatch, "{err:?}");
    assert_eq!(
        err.data.extra["mismatches"][0]["field"], "modules",
        "{err:?}"
    );
    assert!(err.message.contains(RIG), "names the rig: {err:?}");
    // The fingerprint is the rig's canonical text: putting the text back verifies again.
    stage.rewrite_rig(&foot_rig(1.0));
    let run = stage.ok("replay.run", json!({"path": REPLAY}));
    assert_eq!(run["ok"], true, "{run}");
    assert_eq!(
        stage
            .engine
            .fingerprints()
            .iter()
            .filter(|f| f.module == "rig")
            .count(),
        1
    );
    assert!(recorded.iter().any(|m| m.module == "rig" && m.name == RIG));
}

#[test]
fn presentation_rig_does_not_change_replay_checkpoints() {
    let mut stage = Stage::new(PLAY, Vec::new());
    for i in 0..4 {
        stage.strider(i as f32 * 2.0, "Presentation", true);
    }
    stage.record(240);
    let replay = stage.replay();
    assert!(
        replay.header.modules.iter().all(|m| m.module != "rig"),
        "Presentation rigs aren't fingerprinted: {:?}",
        replay.header.modules
    );
    let posed = stage.ok(
        "query.run",
        json!({"with": ["PresentedPose"], "world": "play"}),
    );
    assert_eq!(
        posed["rows"].as_array().map_or(0, Vec::len),
        4,
        "the rigs ran: {posed}"
    );
    // The same recording against a rig that does nothing: every checkpoint is unchanged.
    stage.rewrite_rig(&idle_rig());
    let run = stage.ok("replay.run", json!({"path": REPLAY}));
    assert_eq!(run["ok"], true, "{run}");
    assert_eq!(run["matched"], 5, "ticks 0, 60, …, 240: {run}");
}

/// The front-left foot's position in the character's space, as the pose source shows it.
pub(crate) fn sourced_foot(
    source: &dyn concordia_anim::PoseSource,
    world: &concordia_terra::World,
    entity: EntityId,
) -> Vec3 {
    let sourced = source
        .pose(world, entity)
        .expect("the rig poses the character");
    let foot = sourced.skeleton.index_of("leg_fl_foot").unwrap();
    sourced
        .skeleton
        .entity_matrix(&sourced.pose, foot)
        .unwrap()
        .w_axis
        .truncate()
}

#[test]
fn edit_world_drag_shows_the_solved_pose_without_a_play_world() {
    // The rig module's pose source, read directly (no GPU needed).
    let dir = project("[assets]\n\n[anim]\n\n[rig]\n");
    let rig = Arc::new(RigModule::new());
    let assets = AssetsModule::new(dir.path())
        .with_importer(Arc::new(concordia_import_gltf::GltfImporter))
        .with_importer(rig.importer());
    let mut config = EngineConfig::new(dir.path());
    config.modules = vec![
        Arc::new(assets),
        Arc::new(concordia_anim::AnimModule::new()),
        rig.clone(),
    ];
    config.deterministic_ids = Some(12);
    let mut stage = Stage::open(dir, config);
    let strider = stage.strider(0.0, "Presentation", false);
    stage.ok("scene.info", json!({}));
    let id: EntityId = serde_json::from_value(strider.clone()).unwrap();
    let source = rig.pose_source();
    let before = sourced_foot(
        source.as_ref(),
        stage.engine.world(WorldSel::edit).unwrap(),
        id,
    );
    assert!(
        (before - Vec3::new(0.0, 0.1, 0.6)).length() < 1e-4,
        "{before}"
    );
    let generation = source.generation();
    stage.ok(
        "component.patch",
        json!({"entity": strider, "component": "RigInstance", "actor": HUMAN,
               "patch": {"controls": {"foot_fl": {"Transform": {"translation": [0.7, 0.4, -0.3]}}}}}),
    );
    let after = sourced_foot(
        source.as_ref(),
        stage.engine.world(WorldSel::edit).unwrap(),
        id,
    );
    assert!(
        (after - Vec3::new(0.7, 0.4, -0.3)).length() < 1e-4,
        "the drag shows at once: {after}"
    );
    assert_eq!(
        source.generation(),
        generation,
        "no reload for a control drag"
    );
    assert!(
        stage.engine.world(WorldSel::play).is_err(),
        "no play world was made"
    );
    let history = stage.ok("txn.history", json!({}));
    assert!(
        history.to_string().contains(HUMAN),
        "the drag is the human's edit: {history}"
    );
    // A drag needs no new generation (the change log names the entity), but a rig file that
    // changes does: the renderer must re-extract characters whose components didn't change.
    stage.rewrite_rig(&foot_rig(0.5));
    stage.ok("scene.info", json!({}));
    assert_ne!(
        source.generation(),
        generation,
        "a reloaded rig is a new generation"
    );
    let reloaded = sourced_foot(
        source.as_ref(),
        stage.engine.world(WorldSel::edit).unwrap(),
        id,
    );
    assert!(
        (reloaded - after).length() > 0.1,
        "the edit view shows the changed rig: {reloaded}"
    );

    // Through the project's renderer: the edit view draws the solved pose. Photon (the default
    // `gi`) keeps warming its caches from capture to capture, so two captures of an unchanged
    // scene differ by about a hundred pixels; with `gi = "off"` the project's wiring is the
    // same and every capture of one pose is identical, so the comparisons below are exact.
    let Some(_) = crate::anim::device_factory() else {
        return;
    };
    let mut shown = Stage::new(
        "[assets]\n\n[anim]\n\n[rig]\n\n[render]\ngi = \"off\"\n",
        Vec::new(),
    );
    let strider = shown.strider(0.0, "Presentation", false);
    let id = shown.ok(
        "asset.import",
        json!({"path": "assets/characters/strider.glb", "actor": ACTOR}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    shown.ok(
        "component.set",
        json!({"entity": strider, "component": "MeshRenderer", "actor": ACTOR, "value": {
            "mesh": format!("asset:{id}#mesh/mesh/0"),
            "material": format!("asset:{id}#material/strider"),
            "cast_shadows": false, "mobility": "Auto"}}),
    );
    shown.ok(
        "entity.spawn",
        json!({"actor": ACTOR, "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [-0.35, 0.35, 0.15, 0.855], "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {"color": [1.0, 1.0, 1.0], "illuminance_lux": 8000.0}}}),
    );
    let shot = |stage: &mut Stage| {
        let view = json!({"eye": [2.5, 1.0, 2.5], "target": [0.0, 0.4, 0.0], "projection": {"Perspective": {"fov_y": 0.9, "near": 0.1, "far": 50.0}}});
        crate::anim::decode(&stage.ok(
            "capture.screenshot",
            json!({"world": "edit", "width": 160, "height": 120, "view": view}),
        ))
    };
    let planted = shot(&mut shown);
    assert!(
        shot(&mut shown) == planted,
        "captures of an unchanged scene are identical, so any difference below is the pose"
    );
    shown.ok(
        "component.patch",
        json!({"entity": strider, "component": "RigInstance", "actor": HUMAN,
               "patch": {"controls": {"foot_fl": {"Transform": {"translation": [0.9, 0.9, 1.2]}}}}}),
    );
    let lifted = shot(&mut shown);
    let moved = crate::anim::pixels_differing(&planted, &lifted);
    // Any difference is the pose (captures of one pose are identical); the foot is small at
    // this size, about 40 pixels.
    assert!(
        moved > 0,
        "the edit view draws the dragged foot ({moved} pixels)"
    );
    shown.ok("txn.undo", json!({"actor": HUMAN}));
    assert!(
        shot(&mut shown) == planted,
        "undoing the drag draws the planted foot again, exactly"
    );
    shown.ok("txn.redo", json!({"actor": HUMAN}));
    assert!(
        shot(&mut shown) == lifted,
        "redoing it draws the lifted foot again, exactly"
    );
    assert!(
        shown.engine.world(WorldSel::play).is_err(),
        "still no play world"
    );
}

/// A rig whose setup places control `goal` at foot `from`'s rest transform and whose forward
/// puts the front-right foot there (12.5).
fn setup_rig(from: &str) -> String {
    format!(
        r#"Rig(version: 1, skeleton: "{SKIN}", controls: {{"goal": (value: Transform, space: Root)}}, units: {{
            "place": SetControlFromBone(control: "goal", bone: "{from}"),
            "plant": SetBone(bone: "leg_fr_foot", space: Component, value: Control("goal"), weight: Lit(F32(1.0)), propagate: true),
        }}, setup: ["place"], forward: ["plant"])
"#
    )
}

/// Bone `bone`'s rest position in the character's space.
fn rest_position(skeleton: &concordia_anim::Skeleton, bone: &str) -> Vec3 {
    let j = skeleton.index_of(bone).unwrap();
    skeleton
        .entity_matrix(&skeleton.rest_pose(), j)
        .unwrap()
        .w_axis
        .truncate()
}

#[test]
fn setup_reruns_when_the_rig_changes_on_hot_reload() {
    let dir = project("[assets]\n\n[anim]\n\n[rig]\n");
    std::fs::write(dir.path().join(RIG), setup_rig("leg_fl_foot")).unwrap();
    let rig = Arc::new(RigModule::new());
    let assets = AssetsModule::new(dir.path())
        .with_importer(Arc::new(concordia_import_gltf::GltfImporter))
        .with_importer(rig.importer());
    let mut config = EngineConfig::new(dir.path());
    config.modules = vec![
        Arc::new(assets),
        Arc::new(concordia_anim::AnimModule::new()),
        rig.clone(),
    ];
    config.deterministic_ids = Some(12);
    let mut stage = Stage::open(dir, config);
    // No controls on the instance: the rig runs with its setup values.
    let strider = stage.ok(
        "entity.spawn",
        json!({"actor": ACTOR, "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Skinned": {"skin": SKIN},
            "RigInstance": {"rig": stage.rig, "mode": "Presentation"}}}),
    )["id"]
        .clone();
    stage.ok("scene.info", json!({}));
    let id: EntityId = serde_json::from_value(strider).unwrap();
    let source = rig.pose_source();
    let planted = |stage: &Stage, source: &dyn concordia_anim::PoseSource| {
        let sourced = source
            .pose(stage.engine.world(WorldSel::edit).unwrap(), id)
            .expect("the rig poses the character");
        let foot = sourced.skeleton.index_of("leg_fr_foot").unwrap();
        let at = sourced
            .skeleton
            .entity_matrix(&sourced.pose, foot)
            .unwrap()
            .w_axis
            .truncate();
        (at, sourced.skeleton)
    };
    let (at, skeleton) = planted(&stage, source.as_ref());
    let front = rest_position(&skeleton, "leg_fl_foot");
    assert!(
        (at - front).length() < 1e-4,
        "setup put the goal on the front-left foot: {at} vs {front}"
    );
    stage.rewrite_rig(&setup_rig("leg_bl_foot"));
    stage.ok("scene.info", json!({}));
    let (at, _) = planted(&stage, source.as_ref());
    let back = rest_position(&skeleton, "leg_bl_foot");
    assert!(
        (at - back).length() < 1e-4,
        "the reloaded rig's setup ran again: {at} vs {back}"
    );
}

/// A rig whose front-left foot drops onto whatever a ray straight down from above it hits.
fn probe_rig() -> String {
    format!(
        r#"Rig(version: 1, skeleton: "{SKIN}", units: {{
            "probe": GroundProbe(from: Lit(Vec3((0.84, 2.0, 0.52))), direction: Lit(Vec3((0.0, -1.0, 0.0))), max_distance: Lit(F32(10.0))),
            "plant": PositionConstraint(bone: "leg_fl_foot", target: Out("probe", "position"), weight: Lit(F32(1.0)), maintain_offset: false),
        }}, forward: ["plant"])
"#
    )
}

#[test]
fn ground_probe_hits_the_floor_in_a_play_world() {
    let mut stage = Stage::new(&format!("{PLAY}\n[physics]\n"), Vec::new());
    stage.rewrite_rig(&probe_rig());
    // A static floor whose top is at y = 0.3.
    stage.ok(
        "entity.spawn",
        json!({"actor": ACTOR, "components": {
            "Transform": {"translation": [0.0, -0.2, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "RigidBody": {"kind": "Static"},
            "Collider": {"shape": {"Box": {"half_extents": [20.0, 0.5, 20.0]}}},
        }}),
    );
    let strider = stage.strider(0.0, "Simulation", false);
    stage.ok("sim.step", json!({"ticks": 2}));
    let foot = stage.bone_world(&strider, "leg_fl_foot");
    assert!(
        (foot - Vec3::new(0.84, 0.3, 0.52)).length() < 1e-3,
        "the probe hit the floor through the play world's physics: {foot}"
    );
}

/// Every method name of an engine for a project with `manifest`.
fn method_names(manifest: &str) -> std::collections::BTreeSet<&'static str> {
    let dir = project(manifest);
    let config = Project::load(dir.path()).unwrap().engine_config().unwrap();
    let engine = Engine::new(config).unwrap();
    engine.methods().names().collect()
}

#[test]
fn rig_methods_exist_only_with_the_rig_module() {
    let without = method_names("[assets]\n\n[anim]\n");
    let with = method_names("[assets]\n\n[anim]\n\n[rig]\n");
    assert!(
        without.iter().all(|n| !n.starts_with("rig.")),
        "{without:?}"
    );
    let added: Vec<&str> = with.difference(&without).copied().collect();
    assert_eq!(
        added,
        [
            "rig.apply",
            "rig.bake",
            "rig.evaluate",
            "rig.pose_apply",
            "rig.pose_save",
            "rig.read",
            "rig.validate"
        ]
    );
    assert!(
        without.is_subset(&with),
        "[rig] adds tools and takes none away"
    );
}

/// The crane's joint coupling (`crane/couple`), shared with `concordia-rig`'s 12.7 tests.
#[path = "../../concordia-rig/tests/support/crane.rs"]
#[allow(dead_code)]
mod crane;

/// A rig on the strider whose only unit is the crane's coupling.
fn coupled_rig() -> String {
    format!(
        r#"Rig(version: 1, skeleton: "{SKIN}", units: {{
            "turn": Custom(unit: "crane/couple", args: {{"angle": Lit(F32(30.0)), "ratio": Lit(F32(0.5)), "axis": Lit(Vec3((0.0, 1.0, 0.0)))}}),
            "set": RotationConstraint(bone: "leg_fl_upper", target: Out("turn", "rotation"), weight: Lit(F32(1.0)), maintain_offset: false),
        }}, forward: ["set"])
"#
    )
}

#[test]
fn project_rig_units_reach_the_rig_module_its_importer_and_fingerprints() {
    for registered in [false, true] {
        let dir = project(PLAY);
        std::fs::write(dir.path().join(RIG), coupled_rig()).unwrap();
        let units = match registered {
            true => vec![crane::couple(1)],
            false => Vec::new(),
        };
        let project = Project::load(dir.path()).unwrap().with_rig_units(units);
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(12);
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut call = |m: &str, p: Value| engine.call(session, m, p);
        let checked = call("rig.validate", json!({"path": RIG})).unwrap();
        assert_eq!(checked["ok"], registered, "{checked}");
        let imported = call("asset.import", json!({"path": RIG, "actor": ACTOR}));
        assert_eq!(imported.is_ok(), registered, "{imported:?}");
        let catalogue = call(
            "resource.read",
            json!({"uri": concordia_rig::engine::UNIT_CATALOGUE_URI}),
        )
        .unwrap();
        assert_eq!(
            catalogue.to_string().contains("crane/couple"),
            registered,
            "{catalogue}"
        );
        let fingerprinted = engine
            .fingerprints()
            .iter()
            .any(|f| f.module == "rig" && f.name == "crane/couple");
        assert_eq!(fingerprinted, registered);
    }
}

#[test]
fn project_refuses_a_rig_unit_registered_twice() {
    let dir = project(PLAY);
    let project = Project::load(dir.path())
        .unwrap()
        .with_rig_units(vec![crane::couple(1), crane::couple(2)]);
    let err = project.engine_config().unwrap_err();
    assert!(err.to_string().contains("crane/couple"), "{err}");
}
