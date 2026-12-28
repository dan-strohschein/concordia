//! Resampling a clip's channels at a fixed rate (M21 21.102; Unreal's import "Custom Sample Rate",
//! Godot's scene import `animation/fps`): keys every `1 / fps` seconds from 0, plus the clip's end
//! when it falls between frames, each sampled as the engine plays the source. Then, as Godot
//! 4.6.3's import measured (M21 21.108): a step channel keeps only the first and last key of each
//! run of equal values, and a cubic channel (baked to linear keys) drops the keys that lie within
//! [`CUBIC_LINE_TOLERANCE`] of the line between the keys it keeps.

use concordia_assets::{Channel, ChannelPath, ClipData, Interpolation};
use concordia_core::math::{Quat, portable};

use crate::clip::{PartSample, sample_channel};

/// How far a cubic channel's baked key may lie from the line between its kept neighbours and be
/// dropped: metres or scale per axis, radians for rotations (fitted to Godot 4.6.3's import, which
/// drops one key of a 1 s curve where it is nearly straight; ADR-0543).
pub const CUBIC_LINE_TOLERANCE: f32 = 1.0e-3;

/// The baked key times: every `1 / fps` from 0 up to `end`, and `end` itself (`fps` positive and
/// finite, `end` at least 0).
pub fn bake_frames(end: f32, fps: f64) -> Vec<f32> {
    debug_assert!(fps.is_finite() && fps > 0.0);
    let end = f64::from(end.max(0.0));
    // A frame within a millionth of a frame of the end is the end (keys are f32).
    let count = (end * fps - 1.0e-6).ceil().max(0.0) as usize;
    let last = end as f32;
    // A frame that rounds to the end itself (or past it) as an f32 key is the end.
    let mut out: Vec<f32> = (0..count)
        .map(|k| (k as f64 / fps) as f32)
        .take_while(|&t| t < last)
        .collect();
    out.push(last);
    out
}

/// `channel` baked at `fps` through `end`: linear keys (step keys stay step) at [`bake_frames`],
/// thinned as Godot thins them (see the module docs). Morph target weights and channels without
/// keys come back unchanged.
pub fn bake_channel(channel: &Channel, fps: f64, end: f32) -> Channel {
    if channel.path == ChannelPath::Weights || channel.times.is_empty() {
        return channel.clone();
    }
    let frames = bake_frames(end, fps);
    let samples = sample_channel(channel, &frames);
    let keep = match channel.interpolation {
        Interpolation::Step => run_ends(&samples),
        Interpolation::CubicSpline => line_keys(&frames, &samples, CUBIC_LINE_TOLERANCE),
        Interpolation::Linear => (0..frames.len()).collect(),
    };
    Channel {
        interpolation: match channel.interpolation {
            Interpolation::Step => Interpolation::Step,
            _ => Interpolation::Linear,
        },
        values: flatten(keep.iter().map(|&k| &samples[k])),
        times: keep.iter().map(|&k| frames[k]).collect(),
        ..channel.clone()
    }
}

/// The keys of `samples` that start or end a run of equal values.
fn run_ends(samples: &[PartSample]) -> Vec<usize> {
    let last = samples.len().saturating_sub(1);
    (0..samples.len())
        .filter(|&k| {
            k == 0 || k == last || samples[k - 1] != samples[k] || samples[k + 1] != samples[k]
        })
        .collect()
}

/// The keys of `samples` (at `times`) to keep so that every dropped key lies within `tolerance`
/// of the linear playback between the kept keys around it (first and last always kept).
fn line_keys(times: &[f32], samples: &[PartSample], tolerance: f32) -> Vec<usize> {
    let n = samples.len();
    if n <= 2 {
        return (0..n).collect();
    }
    let mut keep = vec![0];
    let mut from = 0;
    for to in 2..n {
        let fits = (from + 1..to).all(|k| line_error(times, samples, from, to, k) <= tolerance);
        if !fits {
            from = to - 1;
            keep.push(from);
        }
    }
    keep.push(n - 1);
    keep
}

/// How far key `k` lies from the linear playback between keys `a` and `b`.
fn line_error(times: &[f32], samples: &[PartSample], a: usize, b: usize, k: usize) -> f32 {
    let s = (times[k] - times[a]) / (times[b] - times[a]);
    match (&samples[a], &samples[b], &samples[k]) {
        (PartSample::Vec3(a), PartSample::Vec3(b), PartSample::Vec3(v)) => (0..3)
            .map(|i| (a[i] + (b[i] - a[i]) * s - v[i]).abs())
            .fold(0.0, f32::max),
        (PartSample::Rotation(a), PartSample::Rotation(b), PartSample::Rotation(v)) => {
            rotation_angle(a.slerp(*b, s).normalize(), *v)
        }
        _ => f32::INFINITY,
    }
}

/// The rotation between `a` and `b` in radians (the half-angle form, exact near zero where `acos`
/// of an `f32` dot product is not).
pub fn rotation_angle(a: Quat, b: Quat) -> f32 {
    let (a, b) = (a.normalize(), b.normalize());
    let b = if a.dot(b) < 0.0 { -b } else { b };
    2.0 * portable::atan2f((a - b).length(), (a + b).length())
}

/// Bakes every channel of `clip` at `fps` (positive, finite) through its duration and records the
/// rate as the clip's frame rate.
pub fn bake_clip(clip: &mut ClipData, fps: f64) {
    for c in &mut clip.channels {
        *c = bake_channel(c, fps, clip.duration);
    }
    clip.frame_rate = Some(fps as f32);
}

fn flatten<'a>(samples: impl Iterator<Item = &'a PartSample>) -> Vec<f32> {
    samples
        .flat_map(|s| match s {
            PartSample::Vec3(v) => v.to_vec(),
            PartSample::Rotation(q) => q.to_array().to_vec(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An end that is a frame as an f32 but just past it as an f64 keeps one key there.
    #[test]
    fn an_end_on_a_frame_is_one_key() {
        for k in 1..=600u32 {
            for fps in [24.0, 25.0, 30.0, 60.0] {
                let end = (f64::from(k) / fps) as f32;
                let frames = bake_frames(end, fps);
                assert!(
                    frames.windows(2).all(|w| w[0] < w[1]),
                    "{k}/{fps}: {:?}",
                    &frames[frames.len().saturating_sub(3)..]
                );
                assert_eq!(*frames.last().unwrap(), end);
            }
        }
    }
    use concordia_core::id::{EntityId, Uuid, name_based};

    /// A 60 fps linear channel whose keys run from 1/60 to `end` (the measured source shape).
    fn sixty(end: f32) -> Channel {
        let n = (end * 60.0).round() as usize;
        let times: Vec<f32> = (1..=n).map(|k| k as f32 / 60.0).collect();
        Channel {
            target: name_based::<EntityId>(Uuid::nil(), b"bone").unwrap(),
            target_name: "bone".into(),
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            values: times.iter().flat_map(|t| [*t, 2.0 * t, 0.0]).collect(),
            times,
        }
    }

    /// Godot 4.6.3's measured bake at 30 fps: 1.51667 s → 47 keys, 2.01667 → 62, 0.76667 → 24,
    /// the grid from 0 and the end last.
    #[test]
    fn sixty_fps_keys_bake_to_the_thirty_fps_grid_and_the_end() {
        for (end, keys) in [(1.516_667_f32, 47), (2.016_667, 62), (0.766_667, 24)] {
            let source = sixty(end);
            // The clip ends at its last key (46/60 s is 23/30, on the grid).
            let end = *source.times.last().unwrap();
            let baked = bake_channel(&source, 30.0, end);
            assert_eq!(baked.times.len(), keys, "{end}");
            assert_eq!(baked.times[0], 0.0);
            assert!((baked.times[1] - 1.0 / 30.0).abs() < 1.0e-6);
            assert_eq!(*baked.times.last().unwrap(), end);
            assert_eq!(baked.values.len(), keys * 3);
        }
        let source = sixty(1.516_667);
        let baked = bake_channel(&source, 30.0, *source.times.last().unwrap());
        assert!(
            (baked.times[45] - 1.5).abs() < 1.0e-6,
            "{:?}",
            &baked.times[44..]
        );
        // Before the first source key the bake holds it; on the line it reproduces it.
        assert!((baked.values[0] - 1.0 / 60.0).abs() < 1.0e-6);
        assert!((baked.values[3 * 10] - 10.0 / 30.0).abs() < 1.0e-5);
    }

    /// A 1 s channel keyed every 1/60 s from 0 (61 keys, the measured source), with `value` and,
    /// for cubic keys, `slope` as both tangents.
    fn keyed(
        path: ChannelPath,
        interpolation: Interpolation,
        value: impl Fn(f32) -> Vec<f32>,
        slope: impl Fn(f32) -> Vec<f32>,
    ) -> Channel {
        let times: Vec<f32> = (0..=60).map(|k| k as f32 / 60.0).collect();
        let values = times
            .iter()
            .flat_map(|&t| match interpolation {
                Interpolation::CubicSpline => [slope(t), value(t), slope(t)].concat(),
                _ => value(t),
            })
            .collect();
        Channel {
            target: name_based::<EntityId>(Uuid::nil(), b"bone").unwrap(),
            target_name: "bone".into(),
            path,
            interpolation,
            values,
            times,
        }
    }

    /// M21 21.108, Godot 4.6.3 at 30 fps: a step that changes at 0.55 s first shows at 0.56667 s,
    /// stays a step, and of each run of equal values only the first and last keys remain (before:
    /// all 31 frames).
    #[test]
    fn a_step_bakes_to_the_ends_of_its_runs() {
        let source = keyed(
            ChannelPath::Translation,
            Interpolation::Step,
            |t| vec![if t >= 0.55 - 1.0e-4 { 1.0 } else { 0.0 }, 0.0, 0.0],
            |_| Vec::new(),
        );
        let baked = bake_channel(&source, 30.0, 1.0);
        assert_eq!(baked.interpolation, Interpolation::Step);
        let expect = [0.0, 16.0 / 30.0, 17.0 / 30.0, 1.0];
        assert_eq!(baked.times.len(), expect.len(), "{:?}", baked.times);
        for (t, e) in baked.times.iter().zip(expect) {
            assert!((t - e).abs() < 1.0e-6, "{:?}", baked.times);
        }
        let xs: Vec<f32> = baked.values.chunks(3).map(|v| v[0]).collect();
        assert_eq!(xs, [0.0, 0.0, 1.0, 1.0]);
        let at = |t: f32| match sample_channel(&baked, &[t])[0] {
            PartSample::Vec3(v) => v[0],
            PartSample::Rotation(_) => unreachable!(),
        };
        assert_eq!((at(0.55), at(17.0 / 30.0)), (0.0, 1.0));
    }

    /// M21 21.108, Godot 4.6.3 at 30 fps: a cubic curve bakes to linear keys on the grid, sampled
    /// from the curve, and the one key where it is nearly straight (0.5 s, the inflection of a
    /// sine) is dropped: 30 keys (before: 31). [`CUBIC_LINE_TOLERANCE`] of 1e-3 sits inside the
    /// window that drops exactly that key (the next-straightest keys lie ~9e-3 off their line).
    #[test]
    fn a_cubic_curve_bakes_to_linear_keys_less_its_straight_one() {
        use std::f32::consts::TAU;
        let source = keyed(
            ChannelPath::Translation,
            Interpolation::CubicSpline,
            |t| vec![(TAU * t).sin(), 0.0, 0.0],
            |t| vec![TAU * (TAU * t).cos(), 0.0, 0.0],
        );
        let baked = bake_channel(&source, 30.0, 1.0);
        assert_eq!(baked.interpolation, Interpolation::Linear);
        assert_eq!(baked.times.len(), 30, "{:?}", baked.times);
        assert_eq!(baked.values.len(), 30 * 3, "tangents dropped");
        assert!(!baked.times.iter().any(|t| (t - 0.5).abs() < 1.0e-4));
        let frames = bake_frames(1.0, 30.0);
        let curve = sample_channel(&source, &frames);
        for (t, v) in baked.times.iter().zip(baked.values.chunks(3)) {
            let k = frames.iter().position(|f| f == t).unwrap();
            assert_eq!(curve[k], PartSample::Vec3([v[0], v[1], v[2]]));
        }
        let samples = sample_channel(&source, &frames);
        let mut errors: Vec<f32> = (1..frames.len() - 1)
            .map(|k| line_error(&frames, &samples, k - 1, k + 1, k))
            .collect();
        errors.sort_by(f32::total_cmp);
        assert!(errors[0] < CUBIC_LINE_TOLERANCE, "{errors:?}");
        assert!(errors[1] > 4.0 * CUBIC_LINE_TOLERANCE, "{errors:?}");
    }

    /// A cubic rotation turning at a steady rate is a straight line in rotation: only its ends
    /// remain; a linear channel keeps every frame.
    #[test]
    fn a_steady_cubic_turn_keeps_its_ends_and_linear_keeps_all() {
        let turn = |t: f32| {
            let (s, c) = (0.5 * t).sin_cos();
            vec![0.0, s, 0.0, c]
        };
        let rate = |t: f32| {
            let (s, c) = (0.5 * t).sin_cos();
            vec![0.0, 0.5 * c, 0.0, -0.5 * s]
        };
        let cubic = keyed(
            ChannelPath::Rotation,
            Interpolation::CubicSpline,
            turn,
            rate,
        );
        let baked = bake_channel(&cubic, 30.0, 1.0);
        assert_eq!(baked.times, [0.0, 1.0]);
        let linear = keyed(ChannelPath::Rotation, Interpolation::Linear, turn, |_| {
            Vec::new()
        });
        assert_eq!(bake_channel(&linear, 30.0, 1.0).times.len(), 31);
    }

    #[test]
    fn a_clip_records_its_bake_rate() {
        let mut clip = ClipData {
            name: "c".into(),
            duration: 1.0,
            frame_rate: None,
            channels: vec![sixty(1.0)],
            events: Vec::new(),
            properties: Vec::new(),
        };
        bake_clip(&mut clip, 30.0);
        assert_eq!(clip.frame_rate, Some(30.0));
        assert_eq!(clip.channels[0].times.len(), 31);
    }
}
