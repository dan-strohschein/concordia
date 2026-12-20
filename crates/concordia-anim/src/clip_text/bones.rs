//! A clip's bone tracks, events and property tracks as the runtime `ClipData` that `AnimPlayer`
//! plays.

use concordia_assets::{Channel, ChannelPath, ClipData, ClipEvent, Interpolation};
use concordia_core::id::EntityId;

use super::validate::ClipDiagnostic;
use super::{BoneTrack, Clip};

impl Clip {
    /// Its bone tracks with their layers folded in (linear between frames), its keyed bones at
    /// their keys, and events as a clip named `name`; channels bind by bone name, and `target`
    /// stands in for their prefab entity.
    pub fn bone_clip(&self, name: &str, target: EntityId) -> Result<ClipData, Vec<ClipDiagnostic>> {
        let problems = self.validate();
        if !problems.is_empty() {
            return Err(problems);
        }
        let times = self.frame_times();
        let keyed = self
            .keyed
            .iter()
            .flat_map(|(bone, keys)| super::keyed::channels(bone, keys, target));
        let channels = self
            .layered_bones(None)
            .iter()
            .flat_map(|(bone, track)| channels(bone, track, &times, target))
            .chain(keyed)
            .collect();
        Ok(ClipData {
            name: name.to_owned(),
            duration: self.duration(),
            frame_rate: Some(self.rate as f32),
            channels,
            events: self.clip_events(),
            properties: self.properties.clone(),
        })
    }

    /// The time of each frame 0..=frames, in seconds.
    fn frame_times(&self) -> Vec<f32> {
        (0..=self.frames)
            .map(|f| f as f32 / self.rate as f32)
            .collect()
    }

    /// Every event firing, in seconds, sorted by time then name.
    fn clip_events(&self) -> Vec<ClipEvent> {
        let mut events: Vec<ClipEvent> = self
            .events
            .iter()
            .flat_map(|(name, frames)| {
                frames.iter().map(|f| ClipEvent {
                    time: *f as f32 / self.rate as f32,
                    name: name.clone(),
                })
            })
            .collect();
        events.sort_by(|a, b| a.time.total_cmp(&b.time).then_with(|| a.name.cmp(&b.name)));
        events
    }
}

/// One channel per animated part of `track`.
fn channels(bone: &str, track: &BoneTrack, times: &[f32], target: EntityId) -> Vec<Channel> {
    let parts = [
        (ChannelPath::Translation, flatten(&track.translation)),
        (ChannelPath::Rotation, flatten(&track.rotation)),
        (ChannelPath::Scale, flatten(&track.scale)),
    ];
    parts
        .into_iter()
        .filter(|(_, values)| !values.is_empty())
        .map(|(path, values)| Channel {
            target,
            target_name: bone.to_owned(),
            path,
            interpolation: Interpolation::Linear,
            times: times.to_vec(),
            values,
        })
        .collect()
}

fn flatten<const N: usize>(samples: &[[f32; N]]) -> Vec<f32> {
    samples.iter().flatten().copied().collect()
}
