//! The animation editor's reads (M20 20.2): `anim.clip_get` on text and imported clips,
//! `anim.skeleton` and `anim.clips`.

use std::path::Path;
use std::time::Instant;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig};
use concordia_app::Project;
use concordia_core::id::SessionId;
use serde_json::{Value, json};

const MANIFEST: &str = "[assets]\n\n[anim]\n\n[rig]\n";
const FILES: [&str; 3] = [
    "assets/characters/mannequin.glb",
    "assets/anim/rigs/mannequin.rig.ron",
    "assets/anim/clips/wave.clip.ron",
];
const WAVE: &str = FILES[2];
const WAVE_ASSET: &str = "asset:01a238a6-4c21-7c42-9f1b-2e4d6a8c0f31#clip/wave";
const MODEL: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb";
const SKIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#skin/0";
const WALK: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";
/// A two-frame bone clip written by the tests.
const RAISE: &str = "assets/anim/clips/raise.clip.ron";
const RAISE_TEXT: &str = r#"Clip(
    version: 1,
    rate: 24,
    frames: 2,
    looping: false,
    bones: {
        "upper_arm_r": (
            rotation: [(0.0, 0.0, 0.0, 1.0), (0.0, 0.0, 0.38268343, 0.9238795), (0.0, 0.0, 0.70710677, 0.70710677)],
            translation: [(0.1, 0.0, 0.0), (0.2, 0.0, 0.0), (0.3, 0.0, 0.0)],
        ),
    },
    events: {"step": [1], "clap": [0, 2]},
)
"#;

struct Stage {
    engine: Engine,
    session: SessionId,
    _dir: tempfile::TempDir,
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
        std::fs::write(dir.path().join(RAISE), RAISE_TEXT).unwrap();
        let project = Project::load(dir.path()).unwrap();
        let config: EngineConfig = project.engine_config().unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        Self {
            engine,
            session,
            _dir: dir,
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }
}

fn names(rows: &Value, key: &str) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| r[key].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_text_control_clip_reads_its_header_curves_and_no_bones() {
    let mut s = Stage::new();
    let clip = s.ok("anim.clip_get", json!({"clip": WAVE}));
    assert_eq!(clip["kind"], "text");
    assert_eq!(clip["read_only"], false);
    assert_eq!(clip["path"], WAVE);
    assert_eq!(clip["frames"], json!(48.0));
    assert_eq!(clip["rate"], json!(30.0));
    assert_eq!(clip["looping"], true);
    assert!(clip["rig"].is_string());
    assert!(
        clip["curves"]["forearm_r_fk.rotation.z"]
            .as_array()
            .unwrap()
            .len()
            >= 2
    );
    assert_eq!(clip["bones"], json!([]));
    assert_eq!(clip["samples"], json!([]), "no samples unless asked");
    let by_asset = s.ok("anim.clip_get", json!({"clip": WAVE_ASSET}));
    assert_eq!(
        by_asset, clip,
        "its asset reference reads the same text clip"
    );
}

#[test]
fn a_text_bone_clip_reads_parts_events_and_samples() {
    let mut s = Stage::new();
    let clip = s.ok(
        "anim.clip_get",
        json!({"clip": RAISE, "samples": true, "from": 1}),
    );
    assert_eq!(
        clip["events"],
        json!([
            {"name": "clap", "frame": 0.0},
            {"name": "step", "frame": 1.0},
            {"name": "clap", "frame": 2.0},
        ])
    );
    assert_eq!(names(&clip["bones"], "bone"), ["upper_arm_r"]);
    let parts = &clip["bones"][0]["parts"];
    assert_eq!(names(parts, "part"), ["translation", "rotation"]);
    assert_eq!(parts[0]["keys"], json!([0.0, 1.0, 2.0]));
    let sample = &clip["samples"][0];
    assert_eq!(sample["from"], 1);
    let x: Vec<f64> = sample["translation"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t[0].as_f64().unwrap())
        .collect();
    assert!(
        (x[0] - 0.2).abs() < 1e-6 && (x[1] - 0.3).abs() < 1e-6,
        "{x:?}"
    );
    let z: Vec<f64> = sample["rotation"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[2].as_f64().unwrap())
        .collect();
    assert!(
        (z[0] - 45.0).abs() < 1e-3 && (z[1] - 90.0).abs() < 1e-3,
        "{z:?}"
    );
    assert!(sample["scale"].is_null(), "an unanimated part is absent");
}

#[test]
fn an_imported_clip_is_read_only_with_keyed_parts_and_samples() {
    let mut s = Stage::new();
    let clip = s.ok("anim.clip_get", json!({"clip": WALK}));
    assert_eq!(clip["kind"], "imported");
    assert_eq!(clip["read_only"], true);
    assert_eq!(clip["asset"], WALK);
    assert!(clip["looping"].is_null());
    let bones = clip["bones"].as_array().unwrap();
    assert!(bones.len() > 5, "the walk animates many bones");
    let frames = clip["frames"].as_f64().unwrap();
    for part in bones.iter().flat_map(|b| b["parts"].as_array().unwrap()) {
        let keys = part["keys"].as_array().unwrap();
        assert!(!keys.is_empty());
        assert!(
            keys.iter()
                .all(|k| (0.0..=frames + 1e-3).contains(&k.as_f64().unwrap()))
        );
    }
    let bone = bones[0]["bone"].as_str().unwrap();
    let sampled = s.ok(
        "anim.clip_get",
        json!({"clip": WALK, "samples": true, "bones": [bone], "from": 2, "to": 6}),
    );
    let sample = &sampled["samples"][0];
    assert_eq!(sample["bone"], bone);
    let count = [
        &sample["translation"],
        &sample["rotation"],
        &sample["scale"],
    ]
    .into_iter()
    .filter_map(|p| p.as_array())
    .map(Vec::len)
    .collect::<Vec<_>>();
    assert!(
        !count.is_empty() && count.iter().all(|n| *n == 5),
        "{count:?}"
    );
}

#[test]
fn imported_samples_match_the_skeleton_pose_anim_render_shows() {
    // A sample at frame 0 is the bound clip's pose: compare with BoundClip directly.
    let mut s = Stage::new();
    let clip = s.ok("anim.clip_get", json!({"clip": WALK}));
    let bone = clip["bones"][0]["bone"].as_str().unwrap().to_owned();
    let sampled = s.ok(
        "anim.clip_get",
        json!({"clip": WALK, "samples": true, "bones": [bone], "to": 0}),
    );
    let rate = clip["rate"].as_f64().unwrap() as f32;
    let reference: concordia_assets::AssetRef = WALK.parse().unwrap();
    let skin: concordia_assets::AssetRef = SKIN.parse().unwrap();
    let (registry, db) = s
        .engine
        .registry_and_state_mut::<concordia_assets::AssetDb>();
    let db = db.unwrap();
    let skeleton = concordia_anim::load_skeleton(db, registry, &skin).unwrap();
    let data: concordia_assets::ClipData = db
        .load(&reference, concordia_assets::AssetKind::Clip)
        .unwrap();
    let bound = concordia_anim::BoundClip::bind(&data, &skeleton).unwrap();
    let mut pose = skeleton.rest_pose();
    bound.sample(0.0 / rate, &mut pose).unwrap();
    let joint = skeleton.index_of(&bone).unwrap();
    if let Some(t) = sampled["samples"][0]["translation"][0].as_array() {
        let want = pose.bones[joint].translation.to_array();
        for (a, b) in t.iter().zip(want) {
            assert!((a.as_f64().unwrap() as f32 - b).abs() < 1e-5);
        }
    }
    if let Some(r) = sampled["samples"][0]["rotation"][0].as_array() {
        let degrees: [f32; 3] = std::array::from_fn(|i| r[i].as_f64().unwrap() as f32);
        let q = concordia_anim::from_euler_degrees(degrees);
        assert!(q.dot(pose.bones[joint].rotation).abs() > 1.0 - 1e-5);
    }
}

#[test]
fn the_skeleton_lists_bones_in_joint_order_with_parents() {
    let mut s = Stage::new();
    let by_model = s.ok("anim.skeleton", json!({"asset": MODEL}));
    let by_skin = s.ok("anim.skeleton", json!({"asset": SKIN}));
    assert_eq!(by_model, by_skin);
    assert_eq!(by_model["skin"], SKIN);
    let bones = by_model["bones"].as_array().unwrap();
    assert!(bones.iter().any(|b| b["name"] == "upper_arm_r"));
    let roots = bones.iter().filter(|b| b["parent"].is_null()).count();
    assert!(roots >= 1);
    for (i, bone) in bones.iter().enumerate() {
        if let Some(parent) = bone["parent"].as_u64() {
            assert!((parent as usize) < bones.len() && parent as usize != i);
        }
    }
}

#[test]
fn clips_lists_text_and_imported_clips_with_bone_matches() {
    let mut s = Stage::new();
    let all = s.ok("anim.clips", json!({}));
    let rows = all["clips"].as_array().unwrap();
    let opens = names(&all["clips"], "clip");
    for want in [WAVE, RAISE, WALK] {
        assert!(
            opens.iter().any(|c| c == want),
            "{want} is listed: {opens:?}"
        );
    }
    assert!(
        rows.iter().all(|r| r["matched"].is_null()),
        "no matching without a mesh"
    );
    let matched = s.ok("anim.clips", json!({"mesh": MODEL}));
    let walk = matched["clips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["clip"] == WALK)
        .unwrap();
    assert_eq!(walk["kind"], "imported");
    assert!(walk["matched"].as_u64().unwrap() > 5);
    assert_eq!(
        walk["unmatched"],
        json!([]),
        "the walk is the mannequin's own"
    );
    let raise = matched["clips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["clip"] == RAISE)
        .unwrap();
    assert_eq!(raise["kind"], "text");
    assert_eq!(raise["frames"], json!(2.0));
    assert_eq!(raise["matched"], 1);
}

#[test]
fn bad_input_is_refused_with_a_pointer() {
    let mut s = Stage::new();
    let cases = [
        (
            "anim.clip_get",
            json!({"clip": "assets/nope.clip.ron"}),
            "/clip",
        ),
        ("anim.clip_get", json!({"clip": "asset:bad"}), "/clip"),
        (
            "anim.clip_get",
            json!({"clip": RAISE, "samples": true, "to": 9}),
            "/to",
        ),
        (
            "anim.clip_get",
            json!({"clip": RAISE, "samples": true, "from": 2, "to": 1}),
            "/from",
        ),
        (
            "anim.clip_get",
            json!({"clip": RAISE, "samples": true, "bones": ["tail"]}),
            "/bones/0",
        ),
        (
            "anim.skeleton",
            json!({"asset": "asset:01a238a6-0000-7000-8000-000000000000"}),
            "/asset",
        ),
        ("anim.clips", json!({"mesh": "nope"}), "/mesh"),
    ];
    for (method, params, at) in cases {
        let e = s.call(method, params.clone()).expect_err("refused");
        assert_eq!(
            e.kind,
            ApiErrorKind::InvalidParams,
            "{method} {params}: {e:?}"
        );
        assert_eq!(
            e.data.pointer.as_deref(),
            Some(at),
            "{method} {params}: {e:?}"
        );
    }
}

#[test]
fn clip_get_without_samples_is_quick() {
    let mut s = Stage::new();
    s.ok("anim.clip_get", json!({"clip": WALK}));
    let start = Instant::now();
    for _ in 0..10 {
        s.ok("anim.clip_get", json!({"clip": WALK}));
    }
    let each = start.elapsed() / 10;
    let budget = if cfg!(debug_assertions) { 500 } else { 50 };
    assert!(
        each.as_millis() < budget,
        "anim.clip_get took {each:?} (budget {budget} ms)"
    );
}
