//! M12 live gate (`just gate-live M12`, R14): outcome checks for a real Claude Code session in
//! which the animator keys "a two-second loopable wave on the mannequin's right arm; the hand
//! never passes through the head". Asserts outcomes, never transcripts: the clip validates, its
//! first and last frames give the same pose, `rig.evaluate` at every frame keeps the hand outside
//! the head's capsule, and the edits are journaled with the agent's actor.
//!
//! Reads the agent's project (`M12_LIVE_PROJECT`), the `claude -p --output-format json` result
//! (`M12_LIVE_RESULT`) and the names of the variables in the agent's environment
//! (`M12_LIVE_ENV`). The runner is `tools/gates/m12_live.sh`, its prompt
//! `tools/gates/m12_live_prompt.md` (12.14). Never run by an agent: it spends subscription usage.

use std::collections::BTreeMap;
use std::path::PathBuf;

use concordia_api::{Engine, EngineConfig};
use concordia_core::id::SessionId;
use concordia_core::math::{Quat, Vec3};
use concordia_rig::engine::RigClip;
use concordia_rig::format::Value as RigValue;
use concordia_tests::rig_fixtures::{Character, Shape, mannequin};
use serde_json::{Value, json};

/// Where the prompt asks for the clip.
const CLIP: &str = "assets/anim/clips/wave_r.clip.ron";
/// Where the prompt asks for the preview scene (the clip's edits are journaled in it).
const PREVIEW: &str = "assets/anim/previews/mannequin.scene.ron";
/// The mannequin's model and rig, as the example's committed sidecars name them.
const MODEL: &str = "assets/models/mannequin.glb";
const SKIN: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#skin/0";
const RIG: &str = "asset:01a238a6-4c20-7b11-8e2a-5d3f6c7a9b10";
/// The prompt's length (seconds), within one frame at its 30 fps.
const SECONDS: f32 = 2.0;
/// How far the first and last frames' bones may differ (metres; radians as quaternion distance).
const LOOP_TOLERANCE: f32 = 1e-3;
/// The bones that make the hand (with their capsules), and the head they must stay out of.
const HAND: [&str; 3] = ["hand_r", "index_r", "thumb_r"];
const HEAD: &str = "head";

fn env_path(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {var} (run via `just gate-live M12`)"))
}

fn read(var: &str) -> String {
    let path = env_path(var);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// An engine on a copy of the agent's project and its journal (checking changes nothing the
/// agent left behind).
struct Check {
    _dir: tempfile::TempDir,
    root: PathBuf,
    engine: Engine,
    session: SessionId,
}

impl Check {
    fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let from = env_path("M12_LIVE_PROJECT");
        concordia_tests::copy_project(&from, dir.path()).unwrap();
        concordia_tests::copy_project(
            &from.join(".concordia/journal"),
            &dir.path().join(".concordia/journal"),
        )
        .unwrap();
        let root = dir.path().to_path_buf();
        let mut config = EngineConfig::new(&root);
        config.modules = concordia_app::Project::load(&root)
            .and_then(|p| p.modules())
            .unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut check = Self {
            _dir: dir,
            root,
            engine,
            session,
        };
        check.ok(
            "session.open",
            json!({"client": "m12-live-check", "actor": "tool:m12-live-check"}),
        );
        check
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    /// Every bone's world transform with `controls` set, by name.
    fn evaluate(&mut self, entity: &Value, controls: &[(String, RigValue)]) -> Bones {
        let controls: serde_json::Map<String, Value> = controls
            .iter()
            .map(|(name, value)| (name.clone(), serde_json::to_value(value).unwrap()))
            .collect();
        let result = self.ok(
            "rig.evaluate",
            json!({"entity": entity, "controls": controls}),
        );
        bones(&result)
    }
}

/// A bone's world placement.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placed {
    translation: Vec3,
    rotation: Quat,
    scale: Vec3,
}

impl Placed {
    fn point(&self, local: Vec3) -> Vec3 {
        self.translation + self.rotation * (self.scale * local)
    }
}

type Bones = BTreeMap<String, Placed>;

/// The world transforms in a `rig.evaluate` result, by bone name.
fn bones(result: &Value) -> Bones {
    result["bones"]
        .as_array()
        .unwrap_or_else(|| panic!("no bones: {result}"))
        .iter()
        .map(|b| {
            let world = &b["world"];
            let placed = Placed {
                translation: serde_json::from_value(world["translation"].clone()).unwrap(),
                rotation: serde_json::from_value(world["rotation"].clone()).unwrap(),
                scale: serde_json::from_value(world["scale"].clone()).unwrap(),
            };
            (b["name"].as_str().unwrap().to_owned(), placed)
        })
        .collect()
}

/// A bone's capsule in its own space: from its head to its tail (the mannequin's rest rotations
/// are the identity, so the tail's model-space offset is its local one), and its radius.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Capsule {
    tail: Vec3,
    radius: f32,
}

/// `bone`'s capsule, from the fixture builder that drew the mannequin.
fn capsule(character: &Character, bone: &str) -> Capsule {
    let b = &character.bones[character
        .index(bone)
        .unwrap_or_else(|| panic!("no bone {bone}"))];
    match b.shape {
        Shape::Capsule { tail, radius } => Capsule {
            tail: Vec3::from(tail) - Vec3::from(b.head),
            radius,
        },
        _ => panic!("{bone} isn't a capsule"),
    }
}

/// The distance from `p` to the segment `a`–`b`.
fn to_segment(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let t = if ab.length_squared() > 0.0 {
        ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// How far the hand's capsules stay outside the head's (negative: they overlap), sampling each
/// hand capsule's axis at 17 points.
fn clearance(bones: &Bones, head: Capsule, hand: &[(&str, Capsule)]) -> f32 {
    let head_at = bones.get(HEAD).unwrap_or_else(|| panic!("no {HEAD} bone"));
    let (a, b) = (head_at.point(Vec3::ZERO), head_at.point(head.tail));
    hand.iter()
        .flat_map(|(name, c)| {
            let at = bones.get(*name).unwrap_or_else(|| panic!("no {name} bone"));
            (0..=16).map(move |k| {
                let p = at.point(c.tail * (k as f32 / 16.0));
                to_segment(p, a, b) - head.radius - c.radius
            })
        })
        .fold(f32::INFINITY, f32::min)
}

/// The largest difference between two poses' bones (translation in metres, rotation as the
/// quaternion distance), naming the bone.
fn pose_difference(a: &Bones, b: &Bones) -> (f32, String) {
    a.iter()
        .map(|(name, x)| {
            let y = &b[name];
            let moved = (x.translation - y.translation).length();
            let turned = 1.0 - x.rotation.dot(y.rotation).abs();
            (moved.max(turned), name.clone())
        })
        .fold((0.0, String::new()), |m, d| if d.0 > m.0 { d } else { m })
}

#[test]
#[ignore = "run via just gate-live M12"]
fn m12_live_animator_keys_a_wave() {
    let result: Value = serde_json::from_str(&read("M12_LIVE_RESULT")).unwrap();
    assert_eq!(result["is_error"], false, "the agent run failed: {result}");
    for name in read("M12_LIVE_ENV").lines() {
        assert!(
            !name.ends_with("_API_KEY") && !name.ends_with("_AUTH_TOKEN"),
            "the agent's environment had {name}"
        );
    }
    let mut check = Check::open();

    // The clip validates: it reads, names the mannequin's rig, and imports (the importer checks
    // its channels against the rig and bakes it).
    let text = std::fs::read_to_string(check.root.join(CLIP))
        .unwrap_or_else(|e| panic!("the animator left no {CLIP}: {e}"));
    let clip = concordia_anim::read_clip(&text).unwrap_or_else(|e| panic!("{CLIP}: {e:#?}"));
    assert_eq!(
        clip.rig.as_ref().map(ToString::to_string).as_deref(),
        Some(RIG),
        "{CLIP} keys the mannequin's rig"
    );
    let length = clip.frames as f32 / clip.rate as f32;
    assert!(
        clip.looping && (length - SECONDS).abs() <= 1.0 / clip.rate as f32,
        "a loopable {SECONDS} s clip: looping {}, {} frames at {} fps",
        clip.looping,
        clip.frames,
        clip.rate
    );
    check.ok("asset.import", json!({"path": MODEL}));
    check.ok(
        "asset.import",
        json!({"path": "assets/anim/rigs/mannequin.rig.ron"}),
    );
    check.ok("asset.import", json!({"path": CLIP}));

    // The edits are journaled with the agent's actor (in the preview scene, open while it keyed).
    check.ok("scene.open", json!({"path": PREVIEW}));
    let history = check.engine.document_history(CLIP);
    assert!(!history.is_empty(), "{CLIP} has no journaled edits");
    for edit in &history {
        let actor = edit.actor.to_string();
        assert!(
            actor.starts_with("agent:animator#"),
            "{CLIP} edited by {actor}"
        );
    }

    // A mannequin of the checker's own, running the rig.
    let character = check.ok(
        "entity.spawn",
        json!({"components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Skinned": {"skin": SKIN},
            "RigInstance": {"rig": RIG},
        }}),
    )["id"]
        .clone();
    let initial: BTreeMap<String, RigValue> = serde_json::from_value(
        check.ok("rig.evaluate", json!({"entity": character}))["controls"].clone(),
    )
    .unwrap();

    // Every frame keeps the hand outside the head.
    let fixture = mannequin();
    let head = capsule(&fixture, HEAD);
    let hand: Vec<(&str, Capsule)> = HAND.iter().map(|b| (*b, capsule(&fixture, b))).collect();
    let live = RigClip::new(&clip).unwrap_or_else(|e| panic!("{CLIP}: {e:#?}"));
    let mut closest = (f32::INFINITY, 0);
    for frame in 0..=clip.frames {
        let controls = live.controls_at(frame as f32 / clip.rate as f32, &initial, 1.0);
        let gap = clearance(&check.evaluate(&character, &controls), head, &hand);
        if gap < closest.0 {
            closest = (gap, frame);
        }
    }
    assert!(
        closest.0 >= 0.0,
        "the hand passes through the head at frame {} ({:.3} m inside)",
        closest.1,
        -closest.0
    );
    eprintln!(
        "m12 live gate: the hand's closest approach to the head is {:.3} m, at frame {}",
        closest.0, closest.1
    );

    // The first and last frames give the same pose (the last sampled without wrapping).
    let held = RigClip::new(&concordia_anim::Clip {
        looping: false,
        ..clip.clone()
    })
    .unwrap();
    let end = clip.frames as f32 / clip.rate as f32;
    let first = check.evaluate(&character, &held.controls_at(0.0, &initial, 1.0));
    let last = check.evaluate(&character, &held.controls_at(end, &initial, 1.0));
    let (difference, bone) = pose_difference(&first, &last);
    assert!(
        difference <= LOOP_TOLERANCE,
        "the loop pops: {bone} differs by {difference} between frame 0 and frame {}",
        clip.frames
    );
}

/// The checker's geometry, without a live session.
mod checker {
    use concordia_core::math::{Quat, Vec3};

    use super::{Bones, Capsule, HEAD, Placed, clearance, pose_difference, to_segment};

    fn at(translation: [f32; 3]) -> Placed {
        Placed {
            translation: Vec3::from(translation),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    /// A head capsule standing at the origin (0.2 m long, 0.1 m radius) and a hand at `hand`.
    fn pose(hand: [f32; 3]) -> Bones {
        [
            (HEAD.to_owned(), at([0.0, 0.0, 0.0])),
            ("hand_r".to_owned(), at(hand)),
        ]
        .into_iter()
        .collect()
    }

    const HEAD_CAPSULE: Capsule = Capsule {
        tail: Vec3::new(0.0, 0.2, 0.0),
        radius: 0.1,
    };
    const HAND_CAPSULE: Capsule = Capsule {
        tail: Vec3::new(0.0, -0.1, 0.0),
        radius: 0.03,
    };

    #[test]
    fn distance_to_a_segment_clamps_to_its_ends() {
        let (a, b) = (Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(to_segment(Vec3::new(0.5, 0.5, 0.0), a, b), 0.5);
        assert_eq!(to_segment(Vec3::new(0.0, 2.0, 0.0), a, b), 1.0);
        assert_eq!(to_segment(Vec3::new(0.0, -3.0, 0.0), a, a), 3.0);
    }

    #[test]
    fn a_hand_beside_the_head_clears_it_and_one_inside_does_not() {
        let hand = [("hand_r", HAND_CAPSULE)];
        let beside = clearance(&pose([0.5, 0.1, 0.0]), HEAD_CAPSULE, &hand);
        assert!((beside - 0.37).abs() < 1e-5, "{beside}");
        // The hand's tip (0.1 m below its head) reaches into the head's top.
        let inside = clearance(&pose([0.05, 0.3, 0.0]), HEAD_CAPSULE, &hand);
        assert!(inside < 0.0, "{inside}");
    }

    #[test]
    fn a_turned_hand_capsule_follows_its_bone() {
        let mut bones = pose([0.25, 0.1, 0.0]);
        // Turned a quarter about z, the hand's capsule points from (0.25, 0.1) toward the head.
        bones.get_mut("hand_r").unwrap().rotation =
            Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2);
        let gap = clearance(&bones, HEAD_CAPSULE, &[("hand_r", HAND_CAPSULE)]);
        assert!((gap - 0.02).abs() < 1e-5, "{gap}");
    }

    #[test]
    fn pose_difference_names_the_bone_that_moved_most() {
        let a = pose([0.5, 0.1, 0.0]);
        let b = pose([0.5, 0.4, 0.0]);
        let (d, bone) = pose_difference(&a, &b);
        assert!((d - 0.3).abs() < 1e-6, "{d}");
        assert_eq!(bone, "hand_r");
        assert_eq!(pose_difference(&a, &a).0, 0.0);
    }
}
