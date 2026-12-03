//! Baking (12.11, R7): a control clip evaluated through its rig at every frame into bone tracks
//! ([`bake_bones`], shared by clip import and `rig.bake`), skeleton poses solved backward into
//! control curves ([`bake_controls`]), and the key reduction those curves go through
//! ([`reduce_keys`]). Rigs are evaluated with the character at the origin, as live playback
//! evaluates them: [`live_pose`] is that one evaluation.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use concordia_anim::curve::Curve;
use concordia_anim::{
    BoneTrack, BoundClip, CLIP_VERSION, Clip, ClipDiagnostic, Key, Pose, Skeleton, describe_clip,
    matrix_transform,
};
use concordia_assets::{AssetRef, ClipData};
use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

use crate::engine::{BoundRig, ClipControls, RigClip, RigInstance, control_keys};
use crate::program::RigError;

mod reduce;

pub use reduce::{DEFAULT_TOLERANCE, reduce_keys};

use reduce::{curve_of, reduce_keys_keeping};

/// Why a bake failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BakeError {
    /// The clip is invalid (every problem, one per line).
    #[error("the clip is invalid: {0}")]
    Clip(String),
    /// The clip animates a bone the rig's skeleton lacks.
    #[error("the clip animates bone {bone:?}, which the rig's skeleton lacks")]
    UnknownBone {
        /// The bone.
        bone: String,
    },
    /// The rig refused an input or a pose.
    #[error(transparent)]
    Rig(#[from] RigError),
    /// The key reduction tolerance isn't finite and above zero.
    #[error("the tolerance must be finite and above 0, got {0}")]
    Tolerance(f32),
    /// A channel's samples are missing or not finite.
    #[error("{0}")]
    Samples(String),
}

impl From<Vec<ClipDiagnostic>> for BakeError {
    fn from(problems: Vec<ClipDiagnostic>) -> Self {
        Self::Clip(describe_clip(&problems))
    }
}

/// The time of `frame` in a clip at `rate` frames per second, as clips and players compute it.
pub fn frame_time(frame: u32, rate: u32) -> f32 {
    frame as f32 / rate as f32
}

/// The pose a live rig gives `seconds` into `clip`: `input` solved with the clip's keyed controls
/// at full weight (others at their initial values), with the character at the origin.
pub fn live_pose(
    bound: &BoundRig,
    clip: &RigClip,
    input: &Pose,
    seconds: f32,
) -> Result<Pose, RigError> {
    let mut instance = baking_instance();
    instance.controls = clip
        .controls_at(seconds, bound.animatable_controls(), 1.0)
        .into_iter()
        .collect();
    bound.solve(input, &Transform::default(), &instance, None)
}

/// An instance at full weight with no values set (bakes set the controls).
fn baking_instance() -> RigInstance {
    RigInstance::new(AssetRef::Builtin {
        kind: "rig".to_owned(),
        name: "bake".to_owned(),
    })
}

/// `clip` baked through `bound` at every frame 0..=frames: a clip with no rig and no curves whose
/// bone tracks hold the live pose at each frame (bit for bit), with the clip's events. The input
/// pose at each frame is the rest pose under the clip's own bone tracks, so a rig layer over a
/// sampled clip is frozen into it. Parts no frame moves from rest are left out.
pub fn bake_bones(bound: &BoundRig, clip: &Clip) -> Result<Clip, BakeError> {
    let rig_clip = RigClip::new(clip)?;
    let skeleton = bound.skeleton();
    let poses = clip_poses(skeleton, clip)?
        .iter()
        .zip(0..)
        .map(|(input, f)| live_pose(bound, &rig_clip, input, frame_time(f, clip.rate)))
        .collect::<Result<Vec<_>, _>>()?;
    let baked = Clip {
        version: CLIP_VERSION,
        rate: clip.rate,
        frames: clip.frames,
        looping: clip.looping,
        rig: None,
        curves: BTreeMap::new(),
        bones: bone_tracks(skeleton, &poses),
        events: clip.events.clone(),
    };
    Ok(baked)
}

/// The input pose at every frame 0..=frames of `clip`: the rest pose under its bone tracks.
pub fn clip_poses(skeleton: &Skeleton, clip: &Clip) -> Result<Vec<Pose>, BakeError> {
    let problems = clip.validate();
    if !problems.is_empty() {
        return Err(problems.into());
    }
    let inputs = InputTracks::of(skeleton, clip)?;
    Ok((0..=clip.frames as usize)
        .map(|f| inputs.pose(skeleton, f))
        .collect())
}

/// `data` (an imported skeleton clip) sampled at every frame at `rate` as a looping clip of bone
/// tracks, with its events at their nearest frames.
pub fn sampled_clip(
    skeleton: &Skeleton,
    data: &ClipData,
    rate: NonZeroU32,
) -> Result<Clip, BakeError> {
    let bound = BoundClip::bind(data, skeleton).map_err(|e| BakeError::Clip(e.to_string()))?;
    let rate = rate.get();
    let frames = ((data.duration * rate as f32).round() as u32).max(1);
    let poses = (0..=frames)
        .map(|f| {
            let mut pose = skeleton.rest_pose();
            bound
                .sample(frame_time(f, rate), &mut pose)
                .map(|()| pose)
                .map_err(|e| BakeError::Clip(e.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut events: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    for event in bound.events() {
        let frame = ((event.time * rate as f32).round().max(0.0) as u32).min(frames);
        events.entry(event.name.clone()).or_default().push(frame);
    }
    for frames in events.values_mut() {
        frames.sort_unstable();
        frames.dedup();
    }
    Ok(Clip {
        version: CLIP_VERSION,
        rate,
        frames,
        looping: true,
        rig: None,
        curves: BTreeMap::new(),
        bones: bone_tracks(skeleton, &poses),
        events,
    })
}

/// Per-bone tolerances a control bake keeps forward evaluation within (12.5's round trip).
const POSE_POSITION: f32 = 1e-4;
const POSE_ROTATION: f32 = 1e-4;

/// The control curves `bound`'s backward event recovers from `poses` (one per frame from 0),
/// each channel reduced to the keys a cubic curve needs to stay within `tolerance` (value units;
/// degrees for rotations). Channels that stay within `tolerance` of the control's initial value
/// throughout are left out (playback gives them that value). Where the reduced curves would pose
/// a bone more than 12.5's round-trip tolerances (1e-4 m, 1e-4 rad) from the source, that frame
/// is keyed on every channel and left-out channels that differ there are added (a nearly straight
/// leg makes its pole sensitive; a loose tolerance can leave a moving control out).
pub fn bake_controls(
    bound: &BoundRig,
    poses: &[Pose],
    tolerance: f32,
) -> Result<BTreeMap<String, Vec<Key>>, BakeError> {
    check_tolerance(tolerance)?;
    let samples = control_samples(bound, poses)?;
    let mut keyed: BTreeSet<&str> = samples
        .iter()
        .filter(|(_, s)| s.strays(tolerance))
        .map(|(c, _)| c.as_str())
        .collect();
    let mut keep = BTreeSet::new();
    loop {
        let curves = samples
            .iter()
            .filter(|(c, _)| keyed.contains(c.as_str()))
            .map(|(c, s)| Ok((c.clone(), reduce_keys_keeping(&s.values, tolerance, &keep)?)))
            .collect::<Result<BTreeMap<_, _>, BakeError>>()?;
        let missed = missed_frames(bound, poses, &curves)?;
        let before = (keep.len(), keyed.len());
        keep.extend(missed.iter().copied());
        // A channel left at its initial value within the tolerance can still move the pose too far.
        keyed.extend(
            samples
                .iter()
                .filter(|(_, s)| missed.iter().any(|&f| s.moved_at(f)))
                .map(|(c, _)| c.as_str()),
        );
        if (keep.len(), keyed.len()) == before {
            return Ok(curves);
        }
    }
}

/// One channel's value at every pose, with its initial value.
struct Samples {
    values: Vec<f32>,
    initial: f32,
    angle: bool,
}

impl Samples {
    /// Whether some sample is more than `tolerance` from the initial value.
    fn strays(&self, tolerance: f32) -> bool {
        self.values
            .iter()
            .any(|v| difference(*v, self.initial, self.angle) > tolerance)
    }

    /// Whether the sample at `frame` differs from the initial value at all.
    fn moved_at(&self, frame: usize) -> bool {
        self.values
            .get(frame)
            .is_some_and(|v| difference(*v, self.initial, self.angle) > 0.0)
    }
}

/// Each animatable channel's value at every pose, from the backward event (rotation channels
/// unwrapped).
fn control_samples(
    bound: &BoundRig,
    poses: &[Pose],
) -> Result<BTreeMap<String, Samples>, BakeError> {
    let initial = channel_values(bound.animatable_controls().iter().map(|(n, v)| (n, *v)));
    let mut values: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    for pose in poses {
        let controls = bound.program().backward(pose)?;
        let current = bound
            .animatable_controls()
            .iter()
            .map(|(name, init)| (name, controls.get(name).unwrap_or(*init)));
        for (channel, value) in channel_values(current) {
            values.entry(channel).or_default().push(value);
        }
    }
    Ok(values
        .into_iter()
        .map(|(channel, mut values)| {
            let angle = channel.contains(".rotation.");
            if angle {
                unwrap_degrees(&mut values);
            }
            let initial = initial.get(&channel).copied().unwrap_or_default();
            (
                channel,
                Samples {
                    values,
                    initial,
                    angle,
                },
            )
        })
        .collect())
}

/// The frames where `curves` played through `bound` (as `rig.clip` and `rig.solve` would) pose
/// some bone beyond the pose tolerances from `poses`, in component space.
fn missed_frames(
    bound: &BoundRig,
    poses: &[Pose],
    curves: &BTreeMap<String, Vec<Key>>,
) -> Result<Vec<usize>, BakeError> {
    let controls = ClipControls::new(curves.keys().map(String::as_str));
    let sampled: BTreeMap<&str, Curve> = curves
        .iter()
        .map(|(c, keys)| Ok((c.as_str(), curve_of(keys)?)))
        .collect::<Result<_, BakeError>>()?;
    let skeleton = bound.skeleton();
    let rest = skeleton.rest_pose();
    let mut missed = Vec::new();
    for (f, want) in poses.iter().enumerate() {
        let mut instance = baking_instance();
        instance.controls = controls
            .values(
                |c| sampled.get(c).map(|curve| curve.sample(f as f32)),
                bound.animatable_controls(),
                1.0,
            )
            .into_iter()
            .collect();
        let got = bound.solve(&rest, &Transform::default(), &instance, None)?;
        if !within_pose_tolerance(skeleton, want, &got) {
            missed.push(f);
        }
    }
    Ok(missed)
}

/// Whether every bone of `got` is within the pose tolerances of `want`, in component space.
fn within_pose_tolerance(skeleton: &Skeleton, want: &Pose, got: &Pose) -> bool {
    let (Ok(a), Ok(b)) = (skeleton.model_space(want), skeleton.model_space(got)) else {
        return false;
    };
    a.into_iter().zip(b).all(|(a, b)| {
        let (a, b) = (matrix_transform(a), matrix_transform(b));
        let d = a.rotation.inverse() * b.rotation;
        let turned = 2.0 * d.xyz().length().atan2(d.w.abs());
        a.translation.distance(b.translation) <= POSE_POSITION && turned <= POSE_ROTATION
    })
}

/// Every channel of `controls`, by name.
fn channel_values<'a>(
    controls: impl Iterator<Item = (&'a String, crate::format::Value)>,
) -> BTreeMap<String, f32> {
    controls
        .flat_map(|(name, value)| control_keys(name, value))
        .collect()
}

/// How far `v` is from `base`; angles in degrees compare across whole turns.
fn difference(v: f32, base: f32, angle: bool) -> f32 {
    let d = v - base;
    match angle {
        true => (d + 180.0).rem_euclid(360.0) - 180.0,
        false => d,
    }
    .abs()
}

/// Shifts each angle (degrees) by whole turns to the one nearest the angle before it.
fn unwrap_degrees(values: &mut [f32]) {
    for i in 1..values.len() {
        let previous = values[i - 1];
        let turns = ((values[i] - previous) / 360.0).round();
        values[i] -= turns * 360.0;
    }
}

fn check_tolerance(tolerance: f32) -> Result<(), BakeError> {
    match tolerance.is_finite() && tolerance > 0.0 {
        true => Ok(()),
        false => Err(BakeError::Tolerance(tolerance)),
    }
}

/// A clip's bone tracks by joint index.
struct InputTracks<'a> {
    tracks: Vec<(usize, &'a BoneTrack)>,
}

impl<'a> InputTracks<'a> {
    /// The tracks of `clip`, each bound to its joint of `skeleton`.
    fn of(skeleton: &Skeleton, clip: &'a Clip) -> Result<Self, BakeError> {
        let tracks = clip
            .bones
            .iter()
            .map(|(bone, track)| {
                skeleton
                    .index_of(bone)
                    .map(|j| (j, track))
                    .ok_or_else(|| BakeError::UnknownBone { bone: bone.clone() })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { tracks })
    }

    /// The rest pose with each track's sample at `frame` (rotations normalized, as clips play).
    fn pose(&self, skeleton: &Skeleton, frame: usize) -> Pose {
        let mut pose = skeleton.rest_pose();
        for (j, track) in &self.tracks {
            let bone = &mut pose.bones[*j];
            if let Some(t) = track.translation.get(frame) {
                bone.translation = Vec3::from_array(*t);
            }
            if let Some(r) = track.rotation.get(frame) {
                bone.rotation = Quat::from_array(*r).normalize();
            }
            if let Some(s) = track.scale.get(frame) {
                bone.scale = Vec3::from_array(*s);
            }
        }
        pose
    }
}

/// One track per bone that some pose moves from rest, holding only the parts that move.
fn bone_tracks(skeleton: &Skeleton, poses: &[Pose]) -> BTreeMap<String, BoneTrack> {
    let rest = skeleton.rest_pose();
    let mut tracks = BTreeMap::new();
    for (j, joint) in skeleton.joints().iter().enumerate() {
        let track = BoneTrack {
            translation: moved(poses, &rest.bones[j], j, |t| t.translation.to_array()),
            rotation: moved(poses, &rest.bones[j], j, |t| t.rotation.to_array()),
            scale: moved(poses, &rest.bones[j], j, |t| t.scale.to_array()),
        };
        if track != BoneTrack::default() {
            tracks.insert(joint.name.clone(), track);
        }
    }
    tracks
}

/// Bone `j`'s part `get` in every pose, or nothing when every pose keeps its `rest` bits.
fn moved<const N: usize>(
    poses: &[Pose],
    rest: &Transform,
    j: usize,
    get: fn(&Transform) -> [f32; N],
) -> Vec<[f32; N]> {
    let rest = get(rest);
    let samples: Vec<[f32; N]> = poses.iter().map(|p| get(&p.bones[j])).collect();
    let still = samples
        .iter()
        .all(|s| s.iter().zip(&rest).all(|(a, b)| a.to_bits() == b.to_bits()));
    if still { Vec::new() } else { samples }
}
