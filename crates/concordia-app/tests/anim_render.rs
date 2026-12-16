//! `anim.render` (M20 20.1, ADR-0420): the mannequin at one frame of a control clip, an imported
//! clip or its rest pose, drawn in the preview slot without touching the open scene.

use std::path::Path;
use std::time::Instant;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig};
use concordia_app::Project;
use concordia_core::id::SessionId;
use concordia_testkit::golden::RgbaImage;
use serde_json::{Value, json};

use crate::anim::{decode, device_factory};

const ACTOR: &str = "agent:test";
const MANIFEST: &str = "[assets]\n\n[anim]\n\n[rig]\n\n[render]\n";
const FILES: [&str; 3] = [
    "assets/characters/mannequin.glb",
    "assets/anim/rigs/mannequin.rig.ron",
    "assets/anim/clips/wave.clip.ron",
];
const WAVE: &str = FILES[2];
const MODEL: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb";
const WALK: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
const SIZE: u32 = 160;

struct Stage {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Stage {
    /// The mannequin project, open on an empty scene; `None` (skip) without a GPU.
    fn new() -> Option<Self> {
        device_factory()?;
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
        let config: EngineConfig = project.engine_config().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            dir,
            engine,
            session,
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/preview.scene.ron", "name": "Preview", "actor": ACTOR}),
        );
        Some(stage)
    }

    fn call(&mut self, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, "anim.render", params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    /// A small quick render with `params` over the defaults.
    fn render(&mut self, params: Value) -> (Value, RgbaImage) {
        let mut all = json!({"width": SIZE, "height": SIZE, "frames": 1});
        for (k, v) in params.as_object().unwrap() {
            all[k] = v.clone();
        }
        let result = self
            .call(all)
            .unwrap_or_else(|e| panic!("anim.render: {e:?}"));
        let image = decode(&result);
        shoot(&result);
        (result, image)
    }

    fn refused(&mut self, params: Value) -> ApiError {
        self.call(params).expect_err("refused")
    }
}

/// Pixels where some channel changed by more than a render's own noise (stochastic shadows and
/// GI make repeated renders differ by up to ~30 levels).
fn changed(a: &RgbaImage, b: &RgbaImage) -> usize {
    a.pixels()
        .chunks(4)
        .zip(b.pixels().chunks(4))
        .filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > 64))
        .count()
}

/// The largest distance, in pixels, any joint moved between two results.
fn joints_moved(a: &Value, b: &Value) -> f64 {
    let at = |r: &Value| -> Vec<(String, f64, f64)> {
        r["joints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| {
                (
                    j["name"].as_str().unwrap().to_owned(),
                    j["x"].as_f64().unwrap(),
                    j["y"].as_f64().unwrap(),
                )
            })
            .collect()
    };
    let (a, b) = (at(a), at(b));
    assert_eq!(a.len(), b.len(), "the same joints are listed");
    a.iter()
        .zip(&b)
        .map(|((n, x, y), (m, u, v))| {
            assert_eq!(n, m);
            (x - u).hypot(y - v)
        })
        .fold(0.0, f64::max)
}

/// Keeps each render for review when `CONCORDIA_SHOTS` names a folder (screenshots per step).
fn shoot(result: &Value) {
    use base64::Engine as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SHOT: AtomicUsize = AtomicUsize::new(0);
    let Some(dir) = std::env::var_os("CONCORDIA_SHOTS") else {
        return;
    };
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let n = SHOT.fetch_add(1, Ordering::Relaxed);
    let png = base64::engine::general_purpose::STANDARD
        .decode(result["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    let test = std::thread::current()
        .name()
        .unwrap_or("anim_render")
        .replace("::", "_");
    std::fs::write(dir.join(format!("{test}_{n:02}.png")), png).unwrap();
}

fn pointer(e: &ApiError) -> Option<&str> {
    e.data.pointer.as_deref()
}

#[test]
fn a_control_clip_moves_the_character_between_frames() {
    let Some(mut s) = Stage::new() else { return };
    let (first, a) = s.render(json!({"clip": WAVE, "frame": 0}));
    let (second, b) = s.render(json!({"clip": WAVE, "frame": 12}));
    assert_eq!(first["frames"], json!(48.0));
    assert_eq!(first["rate"], json!(30.0));
    assert!(
        joints_moved(&first, &second) > 2.0,
        "the wave moves the arm"
    );
    assert!(changed(&a, &b) > 20, "and the image shows it");
}

#[test]
fn an_imported_clip_plays_and_wraps_when_looping() {
    let Some(mut s) = Stage::new() else { return };
    let (at5, five) = s.render(json!({"clip": WALK, "frame": 5}));
    let (at10, ten) = s.render(json!({"clip": WALK, "frame": 10}));
    assert!(joints_moved(&at5, &at10) > 2.0, "the walk moves");
    assert!(changed(&five, &ten) > 20, "and the image shows it");
    let frames = at5["frames"].as_f64().unwrap() as f32;
    assert!(frames > 5.0, "the walk is longer than 5 frames: {frames}");
    let model = WALK.split('#').next().unwrap();
    assert_eq!(at5["mesh"], model, "it names the model the clip led to");
    let (wrapped, _) = s.render(json!({"clip": WALK, "frame": frames + 5.0}));
    let shown = wrapped["frame"].as_f64().unwrap() as f32;
    assert!((shown - 5.0).abs() < 1e-3, "frame {shown} wraps to 5");
    let moved = joints_moved(&at5, &wrapped);
    assert!(
        moved < 0.05,
        "the wrapped frame is the same pose ({moved} px)"
    );
}

#[test]
fn joints_land_inside_the_image_and_the_selected_bone_is_highlighted() {
    let Some(mut s) = Stage::new() else { return };
    let (result, bones) = s.render(json!({"clip": WALK, "overlays": {"bones": true}}));
    let joints = result["joints"].as_array().unwrap();
    assert!(joints.len() > 10, "every bone is listed: {}", joints.len());
    assert_eq!(
        result["stats"]["bones"].as_u64().unwrap() as usize,
        joints.len()
    );
    assert!(result["stats"]["triangles"].as_u64().unwrap() > 0);
    assert!(result["stats"]["vertices"].as_u64().unwrap() > 0);
    for joint in joints {
        let (x, y) = (joint["x"].as_f64().unwrap(), joint["y"].as_f64().unwrap());
        assert!(
            (0.0..=f64::from(SIZE)).contains(&x) && (0.0..=f64::from(SIZE)).contains(&y),
            "the framed character's joints are in view: {joint}"
        );
    }
    let name = joints[joints.len() / 2]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let (_, plain) = s.render(json!({"clip": WALK}));
    let (_, selected) =
        s.render(json!({"clip": WALK, "overlays": {"bones": true, "selected": name}}));
    assert!(changed(&plain, &bones) > 20, "the bones are drawn");
    assert!(
        changed(&bones, &selected) > 4,
        "the selected bone is drawn differently"
    );
}

#[test]
fn no_clip_shows_the_rest_pose_and_bone_overrides_show() {
    let Some(mut s) = Stage::new() else { return };
    let (rest, _) = s.render(json!({"mesh": MODEL}));
    assert_eq!(rest["frames"], json!(0.0));
    let bone = "upper_arm_r".to_owned();
    assert!(
        rest["joints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["name"] == bone.as_str()),
        "the mannequin has {bone}"
    );
    let mut bones = serde_json::Map::new();
    bones.insert(bone.clone(), json!({"rotation": [0.0, 0.0, 80.0]}));
    let (bent_at, bent) = s.render(json!({"mesh": MODEL, "bones": bones, "distance": 4.0}));
    let (far, framed) = s.render(json!({"mesh": MODEL, "distance": 4.0}));
    assert!(
        joints_moved(&far, &bent_at) > 2.0,
        "the override bends {bone}"
    );
    assert!(changed(&framed, &bent) > 20, "and the image shows it");
    let (distant, _) = s.render(json!({"mesh": MODEL, "distance": 10.0}));
    assert!(
        joints_moved(&far, &distant) > 2.0,
        "distance moves the camera"
    );
}

#[test]
fn rendering_leaves_the_scene_and_the_clip_untouched() {
    let Some(mut s) = Stage::new() else { return };
    let text = std::fs::read_to_string(s.dir.path().join(WAVE)).unwrap();
    let before = s.ok("scene.info", json!({}));
    let history = s.ok("txn.history", json!({}));
    s.render(json!({"clip": WAVE, "frame": 7, "controls": {"forearm_r_fk.rotation.z": 40.0}}));
    s.render(json!({"clip": WALK, "frame": 3}));
    assert_eq!(
        s.ok("scene.info", json!({})),
        before,
        "the edit world is unchanged"
    );
    assert_eq!(
        std::fs::read_to_string(s.dir.path().join(WAVE)).unwrap(),
        text,
        "the clip is unchanged"
    );
    assert_eq!(s.ok("txn.history", json!({})), history, "nothing to undo");
}

#[test]
fn bad_input_is_refused_with_a_pointer() {
    let Some(mut s) = Stage::new() else { return };
    let cases = [
        (json!({"clip": "assets/anim/clips/nope.clip.ron"}), "/clip"),
        (json!({"clip": "asset:not-a-uuid#clip/x"}), "/clip"),
        (
            json!({"mesh": "asset:01a238a6-0000-7000-8000-000000000000"}),
            "/mesh",
        ),
        (
            json!({"clip": WALK, "bones": {"no_such_bone": {}}}),
            "/bones/no_such_bone",
        ),
        (json!({"clip": WALK, "width": 0}), "/width"),
        (json!({"clip": WALK, "pitch": 95.0}), "/pitch"),
        (json!({"clip": WALK, "distance": 0.0}), "/distance"),
        (json!({}), "/mesh"),
    ];
    for (params, at) in cases {
        let e = s.refused(params.clone());
        assert_eq!(e.kind, ApiErrorKind::InvalidParams, "{params}: {e:?}");
        assert_eq!(pointer(&e), Some(at), "{params}: {e:?}");
    }
    let e = s.refused(json!({"clip": WALK, "frame": "x"}));
    assert_eq!(e.kind, ApiErrorKind::InvalidParams, "{e:?}");
}

/// Playback throughput: quick 512² frames of the walk, one after another. The target (≥ 20 fps)
/// holds for release builds on a real GPU; run with
/// `cargo nextest run --release -p concordia-app --run-ignored only anim_render`.
#[test]
#[ignore = "benchmark: run locally in release"]
fn playback_reaches_twenty_frames_a_second_at_512() {
    let Some(mut s) = Stage::new() else { return };
    let params = |frame: f32| json!({"clip": WALK, "frame": frame, "width": 512, "height": 512, "frames": 1});
    s.call(params(0.0)).unwrap();
    let count = 60;
    let start = Instant::now();
    for i in 0..count {
        s.call(params(i as f32 * 0.5)).unwrap();
    }
    let fps = count as f64 / start.elapsed().as_secs_f64();
    println!("anim.render 512²: {fps:.1} fps");
    if !cfg!(debug_assertions) {
        assert!(fps >= 20.0, "{fps:.1} fps is under the 20 fps target");
    }
}

/// Create Editable Copy (20.3) plays the same: the copy and the imported clip pose the mannequin
/// alike at every sampled frame.
#[test]
fn an_editable_copy_renders_like_its_imported_clip() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let copy = "assets/anim/clips/walk_copy.clip.ron";
    stage.ok(
        "anim.clip_copy",
        json!({"clip": WALK, "path": copy, "actor": ACTOR}),
    );
    for frame in [0.0, 12.0, 30.0] {
        let (original, _) = stage.render(json!({"clip": WALK, "frame": frame}));
        let (copied, _) = stage.render(json!({"clip": copy, "frame": frame}));
        let moved = joints_moved(&original, &copied);
        assert!(moved < 0.5, "frame {frame}: joints differ by {moved} px");
    }
}

/// A layer edit (M20 20.8) previews through `layers` exactly as Key then writes it: the preview
/// moves the bone, and the keyed clip renders the same pose. Imported clips refuse `layers`.
#[test]
fn a_layer_preview_renders_what_keying_it_writes() {
    let Some(mut stage) = Stage::new() else {
        return;
    };
    let copy = "assets/anim/clips/walk_layer.clip.ron";
    stage.ok(
        "anim.clip_copy",
        json!({"clip": WALK, "path": copy, "actor": ACTOR}),
    );
    let clip = stage.ok("anim.clip_get", json!({"clip": copy}));
    let bone = clip["bones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| {
            b["parts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["part"] == "rotation")
        })
        .unwrap()["bone"]
        .as_str()
        .unwrap()
        .to_owned();
    let channel = format!("{bone}.rotation.z");
    let (plain, _) = stage.render(json!({"clip": copy, "frame": 10.0}));
    let (preview, _) =
        stage.render(json!({"clip": copy, "frame": 10.0, "layers": {&channel: 40.0}}));
    let (zero, _) = stage.render(json!({"clip": copy, "frame": 10.0, "layers": {&channel: 0.0}}));
    assert!(
        joints_moved(&plain, &zero) < 0.5,
        "a zero layer changes nothing"
    );
    assert!(
        joints_moved(&plain, &preview) > 2.0,
        "the layer turns {bone}"
    );
    stage.ok(
        "anim.key_set",
        json!({"path": copy, "target": "layers", "actor": ACTOR,
            "keys": [{"channel": channel, "frame": 10, "value": 40.0}]}),
    );
    let (keyed, _) = stage.render(json!({"clip": copy, "frame": 10.0}));
    let d = joints_moved(&preview, &keyed);
    assert!(d < 0.5, "the keyed clip renders the preview ({d} px)");
    let e = stage
        .call(json!({"clip": WALK, "frame": 10.0, "layers": {&channel: 40.0}}))
        .unwrap_err();
    assert_eq!(pointer(&e), Some("/layers"), "{}", e.message);
}
