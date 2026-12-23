//! Resampling a clip's channels at a fixed rate (M21 21.102; Unreal's import "Custom Sample Rate",
//! Godot's scene import `animation/fps`): keys every `1 / fps` seconds from 0, plus the clip's end
//! when it falls between frames, each sampled as the engine plays the source.

use concordia_assets::{Channel, ChannelPath, ClipData, Interpolation};

use crate::clip::{PartSample, sample_channel};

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

/// `channel` baked at `fps` through `end`: linear keys (step keys stay step) at [`bake_frames`].
/// Morph target weights and channels without keys come back unchanged.
pub fn bake_channel(channel: &Channel, fps: f64, end: f32) -> Channel {
    if channel.path == ChannelPath::Weights || channel.times.is_empty() {
        return channel.clone();
    }
    let frames = bake_frames(end, fps);
    Channel {
        interpolation: match channel.interpolation {
            Interpolation::Step => Interpolation::Step,
            _ => Interpolation::Linear,
        },
        values: flatten(&sample_channel(channel, &frames)),
        times: frames,
        ..channel.clone()
    }
}

/// Bakes every channel of `clip` at `fps` (positive, finite) through its duration and records the
/// rate as the clip's frame rate.
pub fn bake_clip(clip: &mut ClipData, fps: f64) {
    for c in &mut clip.channels {
        *c = bake_channel(c, fps, clip.duration);
    }
    clip.frame_rate = Some(fps as f32);
}

fn flatten(samples: &[PartSample]) -> Vec<f32> {
    samples
        .iter()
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
