//! `animation/fps` (M21 21.90, 21.102): Godot bakes a model's animation curves at this rate into
//! keys with linear interpolation (`ResourceImporterScene` docs; measured on Godot 4.6.3: keys
//! every frame from 0 and one at the clip's end), and so does the engine, through the model's
//! `sample_rate` (`concordia_anim::bake_channel`; Unreal's import "Custom Sample Rate"). What the
//! bake changes is measured on the model's own keys: the bake's playback is compared with the
//! source's at every source key, just before each and at each frame's middle, where a
//! piecewise-linear difference peaks.

use concordia_anim::{PartSample, bake_channel, rotation_angle, sample_channel};
use concordia_assets::{Channel, ChannelPath};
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
    /// The largest motion change no render shows (no key shift).
    const UNSEEN: Self = Self {
        translation: TRANSLATION_UNSEEN,
        rotation: ROTATION_UNSEEN,
        scale: SCALE_UNSEEN,
        key_shift: 0.0,
    };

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
    // The clip ends at its last key, as the model importers make it.
    let end = channels
        .iter()
        .flat_map(|c| c.times.last().copied())
        .fold(0.0f32, f32::max);
    channels
        .iter()
        .filter(|c| c.path != ChannelPath::Weights && !c.times.is_empty())
        .map(|c| channel_error(c, fps, end))
        .fold(BakeError::default(), BakeError::max)
}

/// One channel's [`bake_error`] for a clip ending at `end`.
fn channel_error(channel: &Channel, fps: f64, end: f32) -> BakeError {
    let baked = bake_channel(channel, fps, end);
    let probes = probes(&channel.times, &baked.times);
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

/// The rotation between `a` and `b` in degrees.
fn angle_between(a: Quat, b: Quat) -> f32 {
    rotation_angle(a, b).to_degrees()
}

/// What Godot's importer does after baking, and how much of it the engine follows.
const OPTIMISER: &str = "Godot's importer then drops keys its optimiser finds redundant (lossy, \
                         rule undocumented); the engine drops what Godot was measured to drop \
                         (of step keys, all but each run's ends; of cubic keys, those within \
                         1e-3 of a line) and keeps every baked key of a linear channel";

/// How a model's `animation/fps` of `fps` is reported: Info, as the engine bakes the clips as
/// Godot does, with the bake's measured change from the source keys when they can be read.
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
    let baked = format!(
        "the engine bakes the clips at animation/fps {fps} as Godot does (keys every 1/{fps} s \
         from 0 and one at the clip's end, linear)"
    );
    if !unread.is_empty() {
        return (
            Severity::Info,
            format!(
                "{baked}; the keys of {} can't be read to measure what the bake changes; \
                 {OPTIMISER}",
                unread.join(", ")
            ),
        );
    }
    let error = outline
        .clip_channels
        .values()
        .map(|c| bake_error(c, fps))
        .fold(BakeError::default(), BakeError::max);
    // Below the bounds the measure is rounding noise that differs between machines, so the
    // bounds are reported in its place.
    let (moved, seen) = match error.unseen() {
        true => (BakeError::UNSEEN, "below anything a render shows"),
        false => (error, "as in Godot"),
    };
    (
        Severity::Info,
        format!(
            "{baked}; measured over every clip, the bake moves a joint from the source keys by at \
             most {:.1e} m, {:.1e}° and scale {:.1e} ({seen}), and a source key lies at most \
             {:.1e} s off its frame; {OPTIMISER}",
            moved.translation, moved.rotation, moved.scale, error.key_shift
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_assets::Interpolation;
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

    /// A change below the unseen bounds is reported as the bounds, so rounding noise that
    /// differs between machines leaves the message the same (M21 21.107).
    #[test]
    fn an_unseen_change_reports_the_bounds_not_the_noise() {
        let report_for = |angle: f32| {
            let keys: Vec<(f32, Vec<f32>)> = (0..=12)
                .map(|k| {
                    let a = if k % 2 == 0 { 0.0 } else { angle };
                    (
                        k as f32 / 60.0,
                        vec![(a / 2.0).sin(), 0.0, 0.0, (a / 2.0).cos()],
                    )
                })
                .collect();
            let keys: Vec<(f32, &[f32])> = keys.iter().map(|(t, v)| (*t, v.as_slice())).collect();
            let rotation = channel(ChannelPath::Rotation, Interpolation::Linear, &keys);
            let measured = bake_error(std::slice::from_ref(&rotation), 30.0);
            assert!(measured.rotation > 0.0 && measured.unseen(), "{measured:?}");
            let outline = ModelOutline {
                clips: vec!["clip".into()],
                clip_channels: [("clip".to_owned(), vec![rotation])].into(),
                ..ModelOutline::default()
            };
            (measured.rotation, report(&outline, 30.0))
        };
        let (a, first) = report_for(2.0e-5_f32.to_radians());
        let (b, second) = report_for(5.0e-5_f32.to_radians());
        assert!((a - b).abs() > 1.0e-5, "the noise differs: {a} {b}");
        assert_eq!(first, second);
        assert_eq!(first.0, Severity::Info);
        assert!(
            first.1.contains(
                "at most 1.0e-4 m, 1.0e-2° and scale 1.0e-4 (below anything a render shows)"
            ),
            "{}",
            first.1
        );
    }

    /// A step channel bakes to step keys: a jump on a frame stays a jump (M21 21.102); one
    /// between frames moves to the next frame.
    #[test]
    fn a_step_jump_stays_a_jump() {
        let step = |at: f32| {
            bake_error(
                &[channel(
                    ChannelPath::Scale,
                    Interpolation::Step,
                    &[
                        (0.0, &[1.0, 1.0, 1.0]),
                        (at, &[2.0, 2.0, 2.0]),
                        (2.0, &[2.0, 2.0, 2.0]),
                    ],
                )],
                24.0,
            )
        };
        assert!(step(1.0).unseen(), "{:?}", step(1.0));
        let between = step(1.01);
        assert!(between.scale > 0.99, "{between:?}");
    }
}
