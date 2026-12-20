//! Bone tracks at their source keys (M21 21.88, ADR-0524): each part keyed at times in seconds,
//! held or linear (slerp for rotations), played as keyed channels instead of one sample a frame.

use concordia_assets::{Channel, ChannelPath, Interpolation};
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::BoneTrack;
use super::validate::{ClipDiagnostic, ClipDiagnosticKind, bad_samples, pointer};

/// One bone part's key times and how values between them are found.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct PartKeys {
    /// Key times in seconds, strictly increasing, one per value.
    pub times: Vec<f32>,
    /// Holds each key until the next (a stepped track); otherwise linear.
    pub step: bool,
}

/// One bone at its source keys: `values` holds one value per key of each part (an empty part is
/// left at rest), and each part's times and interpolation sit beside them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct KeyedBone {
    /// The key values, part by part.
    pub values: BoneTrack,
    /// The translation keys' times.
    pub translation: PartKeys,
    /// The rotation keys' times.
    pub rotation: PartKeys,
    /// The scale keys' times.
    pub scale: PartKeys,
}

impl KeyedBone {
    /// Each part: its channel, name, keys and flattened values (width 3 or 4).
    fn parts(&self) -> [(ChannelPath, &'static str, &PartKeys, Vec<&[f32]>); 3] {
        let v = &self.values;
        [
            (
                ChannelPath::Translation,
                "translation",
                &self.translation,
                v.translation.iter().map(|x| x.as_slice()).collect(),
            ),
            (
                ChannelPath::Rotation,
                "rotation",
                &self.rotation,
                v.rotation.iter().map(|x| x.as_slice()).collect(),
            ),
            (
                ChannelPath::Scale,
                "scale",
                &self.scale,
                v.scale.iter().map(|x| x.as_slice()).collect(),
            ),
        ]
    }
}

/// One channel per keyed part of bone `name`, bound by its name.
pub(super) fn channels(name: &str, bone: &KeyedBone, target: EntityId) -> Vec<Channel> {
    bone.parts()
        .into_iter()
        .filter(|(_, _, keys, values)| !keys.times.is_empty() && !values.is_empty())
        .map(|(path, _, keys, values)| Channel {
            target,
            target_name: name.to_owned(),
            path,
            interpolation: match keys.step {
                true => Interpolation::Step,
                false => Interpolation::Linear,
            },
            times: keys.times.clone(),
            values: values.concat(),
        })
        .collect()
}

/// Every problem of keyed bone `name`; `sampled` when `bones` also holds it.
pub(super) fn validate(name: &str, bone: &KeyedBone, sampled: bool, out: &mut Vec<ClipDiagnostic>) {
    let add = |out: &mut Vec<ClipDiagnostic>, path: String, message: String| {
        out.push(ClipDiagnostic::new(
            ClipDiagnosticKind::Bones,
            path,
            message,
        ));
    };
    if name.is_empty() || sampled {
        let message = "a keyed bone needs a name that no sampled bone track has".to_owned();
        add(out, pointer(&["keyed", name]), message);
    }
    for (_, part, keys, values) in bone.parts() {
        let at = pointer(&["keyed", name, part, "times"]);
        if keys.times.len() != values.len() {
            let message = format!(
                "{} key times for {} values; each value needs one",
                keys.times.len(),
                values.len()
            );
            add(out, at.clone(), message);
        }
        let ordered = keys.times.windows(2).all(|w| w[0] < w[1]);
        if !ordered || keys.times.iter().any(|t| !t.is_finite() || *t < 0.0) {
            let message = "key times must be finite, at least 0 and strictly increasing";
            add(out, at, message.to_owned());
        }
        bad_samples(&["keyed", name, "values", part], part, &values, out);
    }
}
