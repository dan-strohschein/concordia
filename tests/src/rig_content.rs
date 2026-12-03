//! M12's gate content beyond the characters (12.15): the project's custom unit (the crane's joint
//! coupling), the control clips that walk the strider and drift the reed's target, and the
//! canonical rewrite of every hand-written rig, clip and pose library in `examples/m12-rig`.

use std::path::Path;

use concordia_anim::curve::{Interp, Tangent};
use concordia_anim::{Clip, Key, read_clip, write_clip};
use concordia_rig::pose_library::{read_pose_library, write_pose_library};
use concordia_rig::unit::CustomUnit;
use concordia_rig::{read_rig_shape, write_rig};

/// The crane's joint coupling (`crane/couple`), shared with `concordia-rig`'s 12.7 tests: the
/// project's own Rust unit, registered through `Project::with_rig_units`.
#[path = "../../crates/concordia-rig/tests/support/crane.rs"]
pub mod crane;

/// The rigs, one per character plus the crowd's.
pub const RIGS: [&str; 5] = [
    "assets/anim/rigs/mannequin.rig.ron",
    "assets/anim/rigs/strider.rig.ron",
    "assets/anim/rigs/reed.rig.ron",
    "assets/anim/rigs/crane.rig.ron",
    "assets/anim/rigs/crowd.rig.ron",
];

/// The control clips: the mannequin's wave (12.11), the strider's walk and the reed's drift.
pub const CLIPS: [&str; 3] = [
    "assets/anim/clips/wave.clip.ron",
    "assets/anim/clips/strider_walk.clip.ron",
    "assets/anim/clips/reed_drift.clip.ron",
];

/// The hand pose library (12.12).
pub const POSES: &str = "assets/anim/poses/hand.poselib.ron";

/// The strider's legs, in the order their swings start (a quarter cycle apart).
pub const STRIDER_LEGS: [&str; 4] = ["fl", "br", "fr", "bl"];

/// The strider's gait: frames per cycle (at 30 fps), stance frames, stride (m), lift (m).
pub const GAIT: (u32, u32, f32, f32) = (32, 24, 0.3, 0.08);

/// The strider's walking speed (m/s along +Z): a stance foot moves back by the stride while the
/// body moves forward by it, so planted feet don't slide.
pub fn strider_speed() -> f32 {
    let (_, stance, stride, _) = GAIT;
    stride / (stance as f32 / 30.0)
}

/// The project's own rig units (the crane's coupling, version 1).
pub fn units() -> Vec<CustomUnit> {
    vec![crane::couple(1)]
}

/// A linear key.
fn key(frame: u32, value: f32) -> Key {
    Key {
        frame,
        value,
        interp: Interp::Linear,
        tangent: Tangent::Auto,
    }
}

/// One strider foot over a cycle, `u` frames after its stance starts: (z offset, lift).
fn foot(u: f32) -> (f32, f32) {
    let (frames, stance, stride, lift) = GAIT;
    let (frames, stance) = (frames as f32, stance as f32);
    if u <= stance {
        return (stride / 2.0 - stride * u / stance, 0.0);
    }
    let swing = (u - stance) / (frames - stance);
    let height = lift * (1.0 - (2.0 * swing - 1.0).abs());
    (-stride / 2.0 + stride * swing, height)
}

/// The strider's walk: each `step_<leg>` control's z and lift keyed at the gait's corners.
pub fn strider_walk(rig: &str) -> Clip {
    let (frames, stance, _, _) = GAIT;
    let mut curves = std::collections::BTreeMap::new();
    for (k, leg) in STRIDER_LEGS.iter().enumerate() {
        let start = k as u32 * frames / 4;
        let rest_z = if leg.starts_with('f') { 0.5 } else { -0.5 };
        let mut corners = vec![0, frames, start, (start + stance) % frames];
        corners.push((start + (stance + frames) / 2) % frames);
        corners.sort_unstable();
        corners.dedup();
        let at = |f: u32| foot(((f + frames - start) % frames) as f32);
        let z = corners.iter().map(|&f| key(f, rest_z + at(f).0)).collect();
        let y = corners.iter().map(|&f| key(f, at(f).1)).collect();
        curves.insert(format!("step_{leg}.value.z"), z);
        curves.insert(format!("step_{leg}.value.y"), y);
    }
    control_clip(rig, frames, curves)
}

/// The reed's target drifting round a 0.7 m circle at 2.3 m, bobbing twice a loop (4 s).
pub fn reed_drift(rig: &str) -> Clip {
    const FRAMES: u32 = 120;
    const STEP: u32 = 15;
    let mut curves = std::collections::BTreeMap::new();
    let keys = |f: fn(f32) -> f32| -> Vec<Key> {
        (0..=FRAMES / STEP)
            .map(|i| {
                let turn = std::f32::consts::TAU * (i * STEP % FRAMES) as f32 / FRAMES as f32;
                Key {
                    frame: i * STEP,
                    value: f(turn),
                    interp: Interp::Cubic,
                    tangent: Tangent::Auto,
                }
            })
            .collect()
    };
    curves.insert("target.value.x".into(), keys(|t| 0.7 * libm::cosf(t)));
    curves.insert(
        "target.value.y".into(),
        keys(|t| 2.3 + 0.15 * libm::sinf(2.0 * t)),
    );
    curves.insert("target.value.z".into(), keys(|t| 0.7 * libm::sinf(t)));
    control_clip(rig, FRAMES, curves)
}

/// A looping 30 fps control clip on `rig` with `curves`.
fn control_clip(
    rig: &str,
    frames: u32,
    curves: std::collections::BTreeMap<String, Vec<Key>>,
) -> Clip {
    Clip {
        version: concordia_anim::CLIP_VERSION,
        rate: 30,
        frames,
        looping: true,
        rig: Some(rig.parse().expect("a rig reference")),
        curves,
        bones: Default::default(),
        events: Default::default(),
    }
}

/// Writes `clip` to `project/path` as canonical text.
pub fn write_clip_file(project: &Path, path: &str, clip: &Clip) -> Result<(), String> {
    let text = write_clip(clip).map_err(|e| format!("{path}: {e:?}"))?;
    std::fs::write(project.join(path), text).map_err(|e| format!("{path}: {e}"))
}

/// Rewrites `project/path` (a rig, clip or pose library) in canonical form.
pub fn canonicalize(project: &Path, path: &str) -> Result<(), String> {
    let file = project.join(path);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    let fail = |e: String| format!("{path}: {e}");
    let canonical = if path.ends_with(".rig.ron") {
        let rig = read_rig_shape(&text).map_err(|e| fail(format!("{e:?}")))?;
        write_rig(&rig).map_err(|e| fail(e.to_string()))?
    } else if path.ends_with(".clip.ron") {
        let clip = read_clip(&text).map_err(|e| fail(format!("{e:?}")))?;
        write_clip(&clip).map_err(|e| fail(format!("{e:?}")))?
    } else {
        let library = read_pose_library(&text).map_err(|e| fail(format!("{e:?}")))?;
        write_pose_library(&library).map_err(|e| fail(e.to_string()))?
    };
    std::fs::write(&file, canonical).map_err(|e| fail(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Planted feet move back exactly as fast as the body moves forward, and every foot is down
    /// for three quarters of the cycle, never two swinging at once.
    #[test]
    fn the_strider_gait_plants_its_feet_and_swings_one_at_a_time() {
        let (frames, stance, stride, lift) = GAIT;
        let per_frame = stride / stance as f32;
        assert!((strider_speed() / 30.0 - per_frame).abs() < 1e-6);
        assert_eq!(foot(0.0), (stride / 2.0, 0.0));
        assert_eq!(foot(stance as f32), (-stride / 2.0, 0.0));
        let peak = foot((stance + frames) as f32 / 2.0);
        assert!(
            (peak.1 - lift).abs() < 1e-6 && peak.0.abs() < 1e-6,
            "{peak:?}"
        );
        assert!((foot(frames as f32).0 - stride / 2.0).abs() < 1e-6);
        let clip = strider_walk("asset:01a238a6-4c22-7d01-8a3b-1c2d3e4f5a60");
        assert!(clip.validate().is_empty(), "{:?}", clip.validate());
        for f in 0..frames {
            let swinging = STRIDER_LEGS
                .iter()
                .filter(|leg| {
                    let keys = &clip.curves[&format!("step_{leg}.value.y")];
                    let next = keys.iter().find(|k| k.frame > f).unwrap();
                    let this = keys.iter().rev().find(|k| k.frame <= f).unwrap();
                    this.value > 0.0 || next.value > 0.0
                })
                .count();
            assert!(swinging <= 1, "frame {f}: {swinging} feet in the air");
        }
    }
}
