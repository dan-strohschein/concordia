//! Keyframing through the Engine API (M12 12.10b, ADR-0264): 12.0a's strider keyed with
//! `anim.key_set`, played live by a `RigClipPlayer` and previewed in the edit world with
//! `anim.preview`.

use std::sync::Arc;

use concordia_anim::AnimModule;
use concordia_api::{EngineConfig, WorldSel};
use concordia_assets::AssetsModule;
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_rig::engine::RigModule;
use serde_json::{Value, json};

use crate::rig::{ACTOR, PLAY, Stage, project, sourced_foot};

const CLIP: &str = "assets/anim/clips/step.clip.ron";

/// The front-left foot's step over 24 frames at 24 fps: forward along z, up and down along y.
fn step_keys() -> Value {
    json!([
        {"channel": "foot_fl.translation.x", "frame": 0, "value": 0.2, "interp": "Linear"},
        {"channel": "foot_fl.translation.x", "frame": 24, "value": 0.2},
        {"channel": "foot_fl.translation.y", "frame": 0, "value": 0.0},
        {"channel": "foot_fl.translation.y", "frame": 6, "value": 0.35},
        {"channel": "foot_fl.translation.y", "frame": 12, "value": 0.0, "interp": "Constant"},
        {"channel": "foot_fl.translation.z", "frame": 0, "value": 0.4},
        {"channel": "foot_fl.translation.z", "frame": 12, "value": 0.9, "tangent": {"User": [0.0, -0.02]}},
        {"channel": "foot_fl.translation.z", "frame": 24, "value": 0.4},
    ])
}

/// Keys the step on the stage's rig.
fn key_step(stage: &mut Stage) {
    let rig = stage.rig.clone();
    stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "rig": rig, "rate": 24, "frames": 24, "looping": true, "keys": step_keys(), "actor": ACTOR}),
    );
}

/// `channel`'s value at `frame`, as `anim.key_get` samples it.
fn key_get(stage: &mut Stage, channel: &str, frame: f32) -> f32 {
    let got = stage.ok(
        "anim.key_get",
        json!({"path": CLIP, "channel": channel, "frames": [frame]}),
    );
    got["channels"][0]["samples"][0]["value"].as_f64().unwrap() as f32
}

#[test]
fn key_set_refuses_controls_the_rig_lacks_and_writes_nothing() {
    let mut stage = Stage::new(PLAY, Vec::new());
    key_step(&mut stage);
    let path = stage.dir.path().join(CLIP);
    let before = std::fs::read_to_string(&path).unwrap();
    let err = stage.err(
        "anim.key_set",
        json!({"path": CLIP, "keys": [{"channel": "foot_fll.translation.y", "frame": 3, "value": 0.2}], "actor": ACTOR}),
    );
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{err:?}"
    );
    assert!(
        err.message.contains("foot_fl.translation.y"),
        "suggests the rig's control: {}",
        err.message
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "untouched");
}

#[test]
fn key_get_samples_match_runtime_sampling() {
    let mut stage = Stage::new(PLAY, Vec::new());
    key_step(&mut stage);
    let strider = stage.strider(0.0, "Simulation", false);
    stage.ok(
        "component.set",
        json!({"entity": strider, "component": "RigClipPlayer", "value": {"clip": CLIP}, "actor": ACTOR}),
    );
    // Across the loop point (one second is 60 ticks), at uneven tick counts.
    for ticks in [7, 16, 25, 41] {
        stage.ok("sim.step", json!({"ticks": ticks}));
        let player = stage.ok(
            "component.get",
            json!({"entity": strider, "component": "RigClipPlayer", "world": "play"}),
        );
        let time = player["value"]["time"].as_f64().unwrap() as f32;
        let instance = stage.ok(
            "component.get",
            json!({"entity": strider, "component": "RigInstance", "world": "play"}),
        );
        let at = &instance["value"]["controls"]["foot_fl"]["Transform"]["translation"];
        let frame = time * 24.0;
        for (axis, channel) in ["x", "y", "z"]
            .iter()
            .enumerate()
            .map(|(i, a)| (i, format!("foot_fl.translation.{a}")))
        {
            let live = at[axis].as_f64().unwrap() as f32;
            assert_eq!(
                key_get(&mut stage, &channel, frame),
                live,
                "{channel} at {time} s (frame {frame})"
            );
        }
    }
}

/// The step's foot position at `frame`, from `anim.key_get`.
fn keyed_foot(stage: &mut Stage, frame: f32) -> Vec3 {
    Vec3::new(
        key_get(stage, "foot_fl.translation.x", frame),
        key_get(stage, "foot_fl.translation.y", frame),
        key_get(stage, "foot_fl.translation.z", frame),
    )
}

/// What the preview must never touch: the scene's text, its history and the clip file.
fn untouched(stage: &mut Stage) -> (Value, Value, String) {
    let text = stage.ok("scene.text", json!({}));
    let history = stage.ok("txn.history", json!({}));
    let clip = std::fs::read_to_string(stage.dir.path().join(CLIP)).unwrap();
    (text, history, clip)
}

/// A stage with `[assets]`, `[anim]` (posing previews through the rig) and `[rig]`, plus a
/// renderer on `factory` asking the preview source and then the rig's, as the project wires them
/// (built by hand: a project's `[render]` defaults converge over frames, so captures of one
/// scene could differ). Returns the anim module, whose pose source the test reads.
fn preview_stage(factory: Option<concordia_render::DeviceFactory>) -> (Stage, Arc<AnimModule>) {
    let dir = project("[assets]\n\n[anim]\n\n[rig]\n");
    let rig = Arc::new(RigModule::new());
    let anim = Arc::new(AnimModule::new().with_clip_rig(rig.clip_rig()));
    let assets = AssetsModule::new(dir.path())
        .with_importer(Arc::new(concordia_import_gltf::GltfImporter))
        .with_importer(rig.importer());
    let mut config = EngineConfig::new(dir.path());
    config.modules = vec![Arc::new(assets), anim.clone(), rig.clone()];
    if let Some(factory) = factory {
        let compiler = Arc::new(concordia_testkit::shaders::shader_compiler());
        let render = concordia_render::RenderModule::new(factory, compiler)
            .with_pose_source(anim.pose_source())
            .with_pose_source(rig.pose_source());
        config.modules.push(Arc::new(render));
    }
    config.deterministic_ids = Some(12);
    let mut stage = Stage::open(dir, config);
    key_step(&mut stage);
    (stage, anim)
}

#[test]
fn preview_changes_the_capture_but_not_the_scene_or_journal() {
    // The anim module's pose source, read directly (no GPU needed).
    let (mut stage, anim) = preview_stage(None);
    let strider = stage.strider(0.0, "Presentation", false);
    let id: EntityId = serde_json::from_value(strider.clone()).unwrap();
    let source = anim.pose_source();
    assert!(
        source
            .pose(stage.engine.world(WorldSel::edit).unwrap(), id)
            .is_none(),
        "no preview, no answer: the rig's source shows the authored controls"
    );
    let before = untouched(&mut stage);
    let generation = source.generation();

    // Six frames: each shows the keyed foot, the rest of the rig as authored.
    for frame in [0.0, 3.0, 6.0, 9.5, 12.0, 20.0] {
        let shown = stage.ok(
            "anim.preview",
            json!({"entity": strider, "path": CLIP, "frame": frame}),
        );
        assert_eq!(shown["posed"], true, "{shown}");
        let foot = sourced_foot(
            source.as_ref(),
            stage.engine.world(WorldSel::edit).unwrap(),
            id,
        );
        let keyed = keyed_foot(&mut stage, frame);
        assert!(
            (foot - keyed).length() < 1e-4,
            "frame {frame}: {foot} vs {keyed}"
        );
    }
    assert_ne!(source.generation(), generation, "the renderer re-extracts");
    assert_eq!(untouched(&mut stage), before, "nothing saved or journaled");
    assert!(
        stage.engine.world(WorldSel::play).is_err(),
        "no play world was made"
    );

    // Editing the clip refreshes the preview.
    stage.ok(
        "anim.key_set",
        json!({"path": CLIP, "keys": [{"channel": "foot_fl.translation.y", "frame": 20, "value": 0.5}], "actor": ACTOR}),
    );
    let foot = sourced_foot(
        source.as_ref(),
        stage.engine.world(WorldSel::edit).unwrap(),
        id,
    );
    assert!(
        (foot.y - 0.5).abs() < 1e-4,
        "the re-keyed frame shows: {foot}"
    );

    // Clearing it hands the character back to the rig's source.
    stage.ok("anim.preview", json!({"entity": strider, "path": null}));
    assert!(
        source
            .pose(stage.engine.world(WorldSel::edit).unwrap(), id)
            .is_none()
    );
    let err = stage.err(
        "anim.preview",
        json!({"entity": strider, "path": "assets/anim/clips/none.clip.ron", "frame": 0.0}),
    );
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{err:?}"
    );

    // Through the renderer: the capture shows the preview, and only the preview.
    let Some(factory) = crate::anim::device_factory() else {
        return;
    };
    let (mut shown, _) = preview_stage(Some(factory));
    let strider = shown.strider(0.0, "Presentation", false);
    let model = shown.ok(
        "asset.import",
        json!({"path": "assets/characters/strider.glb", "actor": ACTOR}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    shown.ok(
        "component.set",
        json!({"entity": strider, "component": "MeshRenderer", "actor": ACTOR, "value": {
            "mesh": format!("asset:{model}#mesh/mesh/0"),
            "material": format!("asset:{model}#material/strider"),
            "cast_shadows": false, "mobility": "Auto"}}),
    );
    shown.ok(
        "entity.spawn",
        json!({"actor": ACTOR, "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [-0.35, 0.35, 0.15, 0.855], "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {"color": [1.0, 1.0, 1.0], "illuminance_lux": 8000.0}}}),
    );
    // Fixed exposure: the comparisons are of poses, not of auto exposure adapting between them.
    shown.ok(
        "entity.spawn",
        json!({"actor": ACTOR, "components": {
            "Transform": {"translation": [2.5, 1.0, 2.5], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Camera": {"exposure_ev100": 11.0, "exposure": {"mode": "Manual"}}}}),
    );
    let shot = |stage: &mut Stage| {
        let view = json!({"eye": [2.5, 1.0, 2.5], "target": [0.0, 0.4, 0.0], "projection": {"Perspective": {"fov_y": 0.9, "near": 0.1, "far": 50.0}}});
        crate::anim::decode(&stage.ok(
            "capture.screenshot",
            json!({"world": "edit", "width": 160, "height": 120, "view": view}),
        ))
    };
    let authored = shot(&mut shown);
    assert_eq!(shot(&mut shown), authored, "captures of one scene agree");
    let before = untouched(&mut shown);
    shown.ok(
        "anim.preview",
        json!({"entity": strider, "path": CLIP, "frame": 6.0}),
    );
    let previewed = shot(&mut shown);
    assert!(
        crate::anim::pixels_differing(&authored, &previewed) > 0,
        "the capture shows the previewed foot"
    );
    assert_eq!(untouched(&mut shown), before, "nothing saved or journaled");
    shown.ok("anim.preview", json!({"entity": strider, "path": null}));
    assert_eq!(
        shot(&mut shown),
        authored,
        "clearing the preview restores the authored pose"
    );
    // The preview drew exactly the pose of the keyed control set by hand.
    let keyed = keyed_foot(&mut shown, 6.0);
    shown.ok(
        "component.patch",
        json!({"entity": strider, "component": "RigInstance", "actor": ACTOR,
               "patch": {"controls": {"foot_fl": {"Transform": {"translation": [keyed.x, keyed.y, keyed.z]}}}}}),
    );
    assert_eq!(
        shot(&mut shown),
        previewed,
        "the previewed pose, pixel for pixel"
    );
}
