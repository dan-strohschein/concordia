//! Additive bone layers (M20 20.8, ADR-0421): `layers` keys sampled with the shared curves and
//! folded over the bone tracks. Translation adds, rotation (Euler degrees) applies after the
//! track's rotation, scale multiplies. `bone_clip` plays the layered tracks, so the runtime sees one
//! baked motion; `ApplyLayers` writes them into the tracks.

use std::collections::BTreeMap;

use concordia_core::math::Quat;

use super::channel::{Axis, ControlField, LayerChannel};
use super::sample::keys_curve;
use super::{BoneTrack, Clip};
use crate::posing::from_euler_degrees;

/// One bone's layer values per frame: translation offsets, rotation offsets (Euler degrees) and
/// scale factors, each `None` where no layer keys that part.
#[derive(Debug, Default)]
struct BoneLayer {
    translation: Option<Vec<[f32; 3]>>,
    rotation: Option<Vec<[f32; 3]>>,
    scale: Option<Vec<[f32; 3]>>,
}

impl Clip {
    /// The bone tracks with every layer of `bones` (default all) folded in.
    pub fn layered_bones(&self, bones: Option<&[String]>) -> BTreeMap<String, BoneTrack> {
        let mut tracks = self.bones.clone();
        for (bone, layer) in self.sampled_layers(bones) {
            if let Some(track) = tracks.get_mut(&bone) {
                fold(track, &layer);
            }
        }
        tracks
    }

    /// Each layered bone's per-frame layer values (channels that don't parse are skipped:
    /// validation reports them).
    fn sampled_layers(&self, only: Option<&[String]>) -> BTreeMap<String, BoneLayer> {
        let frames = self.frames as usize + 1;
        let mut out: BTreeMap<String, BoneLayer> = BTreeMap::new();
        for (name, keys) in &self.layers {
            let (Ok(channel), Ok(curve)) = (LayerChannel::parse(name), keys_curve(keys)) else {
                continue;
            };
            if only.is_some_and(|b| !b.contains(&channel.bone)) {
                continue;
            }
            let layer = out.entry(channel.bone.clone()).or_default();
            let (slot, rest) = match channel.part {
                ControlField::Translation => (&mut layer.translation, 0.0),
                ControlField::Rotation => (&mut layer.rotation, 0.0),
                ControlField::Scale => (&mut layer.scale, 1.0),
                ControlField::Value => continue,
            };
            let values = slot.get_or_insert_with(|| vec![[rest; 3]; frames]);
            let axis = axis_index(channel.axis);
            for (f, v) in values.iter_mut().enumerate() {
                v[axis] = curve.sample(f as f32);
            }
        }
        out
    }
}

fn axis_index(axis: Axis) -> usize {
    match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

/// `layer` folded over `track`'s animated parts.
fn fold(track: &mut BoneTrack, layer: &BoneLayer) {
    if let Some(offsets) = &layer.translation {
        for (t, d) in track.translation.iter_mut().zip(offsets) {
            *t = [t[0] + d[0], t[1] + d[1], t[2] + d[2]];
        }
    }
    if let Some(offsets) = &layer.rotation {
        for (r, d) in track.rotation.iter_mut().zip(offsets) {
            let q = (Quat::from_array(*r) * from_euler_degrees(*d)).normalize();
            *r = q.to_array();
        }
    }
    if let Some(factors) = &layer.scale {
        for (s, k) in track.scale.iter_mut().zip(factors) {
            *s = [s[0] * k[0], s[1] * k[1], s[2] * k[2]];
        }
    }
}

/// Whether `track` animates the part a layer channel adds to.
pub(super) fn animates(track: &BoneTrack, part: ControlField) -> bool {
    match part {
        ControlField::Translation => !track.translation.is_empty(),
        ControlField::Rotation => !track.rotation.is_empty(),
        ControlField::Scale => !track.scale.is_empty(),
        ControlField::Value => false,
    }
}
