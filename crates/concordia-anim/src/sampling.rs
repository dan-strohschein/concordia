//! Sampling clips into bone tracks (M12 12.11, moved here from `concordia-rig` in M20 20.3 so
//! Create Editable Copy and the rig bake share them): frame times, an imported clip sampled at
//! every frame, and the per-bone tracks of a run of poses.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use concordia_assets::ClipData;
use concordia_scene::builtin::Transform;

use crate::clip::BoundClip;
use crate::clip_text::{BoneTrack, Clip};
use crate::error::AnimError;
use crate::pose::Pose;
use crate::skeleton::Skeleton;

/// The time of `frame` in a clip at `rate` frames per second, as clips and players compute it.
pub fn frame_time(frame: u32, rate: u32) -> f32 {
    frame as f32 / rate as f32
}

/// `data` (an imported skeleton clip) sampled at every frame at `rate` as a looping clip of bone
/// tracks, with its events at their nearest frames and its property tracks as they are.
pub fn sampled_clip(
    skeleton: &Skeleton,
    data: &ClipData,
    rate: NonZeroU32,
) -> Result<Clip, AnimError> {
    let bound = BoundClip::bind(data, skeleton)?;
    let rate = rate.get();
    let frames = ((data.duration * rate as f32).round() as u32).max(1);
    let poses = (0..=frames)
        .map(|f| {
            let mut pose = skeleton.rest_pose();
            bound.sample(frame_time(f, rate), &mut pose).map(|()| pose)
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
        bones: bone_tracks(skeleton, &poses),
        events,
        properties: data.properties.clone(),
        ..Clip::new(rate, frames)
    })
}

/// One track per bone that some pose moves from rest, holding only the parts that move.
pub fn bone_tracks(skeleton: &Skeleton, poses: &[Pose]) -> BTreeMap<String, BoneTrack> {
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
