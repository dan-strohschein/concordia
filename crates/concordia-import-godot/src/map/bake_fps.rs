//! `animation/fps` (M21 21.90): Godot bakes a model's animation curves at this rate into keys
//! with linear interpolation (`ResourceImporterScene` docs); the engine plays the source keys.
//! The difference is measured on the model's own keys: each channel is baked at the rate (every
//! frame from 0 to its last key, sampled as the engine plays it), and the bake's linear playback
//! is compared with the source's at every source key, just before each and at each frame's middle,
//! where a piecewise-linear difference peaks (Unreal's import "Custom Sample Rate" does the same
//! resampling).

use concordia_anim::{PartSample, sample_channel};
use concordia_assets::{Channel, ChannelPath, Interpolation};
use concordia_core::math::Quat;
use concordia_import_model::ModelOutline;
use concordia_interchange::Severity;

/// Largest joint translation difference (metres) no render shows (a tenth of a millimetre).
const TRANSLATION_UNSEEN: f32 = 1.0e-4;
/// Largest joint rotation difference (degrees) no render shows.
const ROTATION_UNSEEN: f32 = 0.01;
/// Largest joint scale difference no render shows.
const SCALE_UNSEEN: f32 = 1.0e-4;
/// How long before a key the source is compared (a step key's jump is just after it).
const BEFORE_KEY: f32 = 1.0e-4;

/// The most a bake at some rate changes a clip's motion.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct BakeError {
    /// Joint translation, metres.
    pub translation: f32,
    /// Joint rotation, degrees.
    pub rotation: f32,
    /// Joint scale (per axis).
    pub scale: f32,
    /// How far a source key lies from the nearest baked frame, seconds.
    pub key_shift: f32,
}

impl BakeError {
    /// The larger of each part.
    fn max(self, other: Self) -> Self {
        Self {
            translation: self.translation.max(other.translation),
            rotation: self.rotation.max(other.rotation),
            scale: self.scale.max(other.scale),
            key_shift: self.key_shift.max(other.key_shift),
        }
    }

    /// Whether no render shows the difference.
    pub fn unseen(&self) -> bool {
        self.translation <= TRANSLATION_UNSEEN
            && self.rotation <= ROTATION_UNSEEN
            && self.scale <= SCALE_UNSEEN
    }
}

/// How much baking `channels` at `fps` (positive, finite) changes them; morph target weights
/// aren't measured.
pub(crate) fn bake_error(channels: &[Channel], fps: f64) -> BakeError {
    debug_assert!(fps.is_finite() && fps > 0.0);
    channels
        .iter()
        .filter(|c| c.path != ChannelPath::Weights && !c.times.is_empty())
        .map(|c| channel_error(c, fps))
        .fold(BakeError::default(), BakeError::max)
}

/// One channel's [`bake_error`].
fn channel_error(channel: &Channel, fps: f64) -> BakeError {
    let frames = frames(channel, fps);
    let baked = Channel {
        interpolation: Interpolation::Linear,
        times: frames.clone(),
        values: flatten(&sample_channel(channel, &frames)),
        ..channel.clone()
    };
    let probes = probes(&channel.times, &frames);
    let source = sample_channel(channel, &probes);
    let bake = sample_channel(&baked, &probes);
    let mut out = BakeError {
        key_shift: key_shift(&channel.times, fps),
        ..BakeError::default()
    };
    for (a, b) in source.iter().zip(&bake) {
        match (a, b, channel.path) {
            (PartSample::Rotation(a), PartSample::Rotation(b), _) => {
                out.rotation = out.rotation.max(angle_between(*a, *b));
            }
            (PartSample::Vec3(a), PartSample::Vec3(b), path) => {
                let d = a
                    .iter()
                    .zip(b)
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0, f32::max);
                match path {
                    ChannelPath::Scale => out.scale = out.scale.max(d),
                    _ => out.translation = out.translation.max(d),
                }
            }
            _ => {}
        }
    }
    out
}

/// The baked frames: every `1 / fps` from 0 through the last key (the last frame is the key).
fn frames(channel: &Channel, fps: f64) -> Vec<f32> {
    let end = f64::from(channel.times.last().copied().unwrap_or(0.0).max(0.0));
    // A key within a millionth of a frame of a frame is on it (keys are f32).
    let count = (end * fps - 1.0e-6).ceil().max(0.0) as usize;
    let mut out: Vec<f32> = (0..count).map(|k| (k as f64 / fps) as f32).collect();
    out.push(end as f32);
    out
}

/// Where the two playbacks are compared: each source key, just before it, and each frame's middle.
fn probes(keys: &[f32], frames: &[f32]) -> Vec<f32> {
    let mut out: Vec<f32> = keys.iter().flat_map(|&t| [t - BEFORE_KEY, t]).collect();
    out.extend(frames.windows(2).map(|w| 0.5 * (w[0] + w[1])));
    out
}

/// The farthest any key lies from the `1 / fps` frame grid, in seconds.
fn key_shift(keys: &[f32], fps: f64) -> f32 {
    keys.iter()
        .map(|&t| {
            let frame = f64::from(t) * fps;
            ((frame - frame.round()).abs() / fps) as f32
        })
        .fold(0.0, f32::max)
}

/// The rotation between `a` and `b` in degrees (the half-angle form, exact near zero where
/// `acos` of an `f32` dot product is not).
fn angle_between(a: Quat, b: Quat) -> f32 {
    let (a, b) = (a.normalize(), b.normalize());
    let b = if a.dot(b) < 0.0 { -b } else { b };
    (2.0 * (a - b).length().atan2((a + b).length())).to_degrees()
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

/// How a model's `animation/fps` of `fps` is reported: Info with the measured bound when no
/// render shows the bake, Approximated otherwise (or when the keys can't be read).
pub(crate) fn report(outline: &ModelOutline, fps: f64) -> (Severity, String) {
    if outline.clips.is_empty() {
        return (
            Severity::Info,
            format!("animation/fps {fps} changes nothing: the model has no animations"),
        );
    }
    let unread: Vec<&str> = outline
        .clips
        .iter()
        .filter(|c| !outline.clip_channels.contains_key(*c))
        .map(String::as_str)
        .collect();
    if !unread.is_empty() {
        return (
            Severity::Approximated,
            format!(
                "Godot bakes the clips at animation/fps {fps}; the keys of {} can't be read to \
                 measure the difference, and the engine plays the source keys",
                unread.join(", ")
            ),
        );
    }
    let error = outline
        .clip_channels
        .values()
        .map(|c| bake_error(c, fps))
        .fold(BakeError::default(), BakeError::max);
    let bound = format!(
        "measured over every clip, the bake moves a joint by at most {:.1e} m, {:.1e}° and scale \
         {:.1e}, and a key lies at most {:.1e} s off its frame",
        error.translation, error.rotation, error.scale, error.key_shift
    );
    match error.unseen() {
        true => (
            Severity::Info,
            format!(
                "Godot bakes the clips at animation/fps {fps}; {bound}, below anything a render \
                 shows, so the engine plays the source keys"
            ),
        ),
        false => (
            Severity::Approximated,
            format!(
                "Godot bakes the clips at animation/fps {fps}; {bound}; the engine plays the \
                 source keys"
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::id::{EntityId, Uuid, name_based};

    fn channel(path: ChannelPath, interpolation: Interpolation, keys: &[(f32, &[f32])]) -> Channel {
        Channel {
            target: name_based::<EntityId>(Uuid::nil(), b"bone").unwrap(),
            target_name: "bone".into(),
            path,
            interpolation,
            times: keys.iter().map(|k| k.0).collect(),
            values: keys.iter().flat_map(|k| k.1.to_vec()).collect(),
        }
    }

    /// Keys on the 24 fps grid (the reference port's models): the bake reproduces them.
    #[test]
    fn keys_on_the_frame_grid_bake_unchanged() {
        let keys: Vec<(f32, Vec<f32>)> = (2..=26)
            .map(|k| {
                let t = k as f32 / 24.0;
                (t, vec![t.sin(), (3.0 * t).cos(), 0.5 * t])
            })
            .collect();
        let keys: Vec<(f32, &[f32])> = keys.iter().map(|(t, v)| (*t, v.as_slice())).collect();
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let turn = channel(
            ChannelPath::Rotation,
            Interpolation::Linear,
            &[(0.0, &[0.0, 0.0, 0.0, 1.0]), (1.0, &[0.0, half, 0.0, half])],
        );
        let move_ = channel(ChannelPath::Translation, Interpolation::Linear, &keys);
        let e = bake_error(&[move_, turn], 24.0);
        assert!(e.translation < 1.0e-6, "{e:?}");
        assert!(e.rotation < 1.0e-3, "{e:?}");
        assert!(e.key_shift < 1.0e-6, "{e:?}");
        assert!(e.unseen());
    }

    /// Keys at 60 fps baked at 30 lose every other key: a zigzag flattens.
    #[test]
    fn keys_between_frames_change_the_motion() {
        let keys: Vec<(f32, Vec<f32>)> = (0..=12)
            .map(|k| {
                (
                    k as f32 / 60.0,
                    vec![if k % 2 == 0 { 0.0 } else { 0.1 }, 0.0, 0.0],
                )
            })
            .collect();
        let keys: Vec<(f32, &[f32])> = keys.iter().map(|(t, v)| (*t, v.as_slice())).collect();
        let e = bake_error(
            &[channel(
                ChannelPath::Translation,
                Interpolation::Linear,
                &keys,
            )],
            30.0,
        );
        assert!((e.translation - 0.1).abs() < 1.0e-4, "{e:?}");
        assert!((e.key_shift - 1.0 / 60.0).abs() < 1.0e-5, "{e:?}");
        assert!(!e.unseen());
    }

    /// A step key's jump becomes a one-frame ramp in the bake.
    #[test]
    fn a_step_jump_ramps_over_a_frame() {
        let e = bake_error(
            &[channel(
                ChannelPath::Scale,
                Interpolation::Step,
                &[(0.0, &[1.0, 1.0, 1.0]), (1.0, &[2.0, 2.0, 2.0])],
            )],
            24.0,
        );
        assert!(e.scale > 0.99, "{e:?}");
    }
}
