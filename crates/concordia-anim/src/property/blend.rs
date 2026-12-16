//! Property values in a pose, blended the way graphs blend bones: numbers (and Euler angles) by
//! weighted average, quaternions by sign-aligned weighted sum then normalized, and held values
//! (bools, text, discrete numbers) taken from the heaviest source. Weights renormalize over the
//! sources that key a target, so a target only one input keys plays that input's value (Godot's
//! non-deterministic mixing); a source with no weight is left out.

use concordia_assets::{TrackKind, TrackValue};
use concordia_core::math::Quat;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// One animated field's value in a pose, and the share of the blend it carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PropertySample {
    /// The target's key (`track_key`); the library maps it back to the target.
    pub key: u64,
    /// The track's kind (how it blends and writes).
    pub kind: TrackKind,
    /// The value.
    pub value: TrackValue,
    /// Its weight in the blend so far (1 for one clip).
    pub weight: f32,
}

/// Sets `sample` in `samples` (sorted by key), replacing one with its key.
pub(crate) fn upsert(samples: &mut Vec<PropertySample>, sample: PropertySample) {
    match samples.binary_search_by_key(&sample.key, |s| s.key) {
        Ok(i) => samples[i] = sample,
        Err(i) => samples.insert(i, sample),
    }
}

/// `a` moved `w` of the way to `b`: `a`'s weights scaled by `1 − w`, `b`'s by `w`, merged.
pub(crate) fn blend_toward(a: &mut Vec<PropertySample>, b: &[PropertySample], w: f32) {
    merge(a, b, 1.0 - w, w);
}

/// An N-way blend of poses' property values.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct PropertyBlend {
    sum: Vec<PropertySample>,
}

impl PropertyBlend {
    /// Adds `weight` of `samples`.
    pub fn add(&mut self, samples: &[PropertySample], weight: f32) {
        merge(&mut self.sum, samples, 1.0, weight);
    }

    /// The blended values.
    pub fn finish(&self) -> Vec<PropertySample> {
        self.sum.clone()
    }
}

/// Merges `b` (weights times `wb`) into `a` (weights times `wa`), both sorted by key; entries
/// left with no weight are dropped.
fn merge(a: &mut Vec<PropertySample>, b: &[PropertySample], wa: f32, wb: f32) {
    if b.is_empty() && wa == 1.0 {
        return;
    }
    let mut out = Vec::with_capacity(a.len().max(b.len()));
    let (mut i, mut j) = (0, 0);
    let old = std::mem::take(a);
    while i < old.len() || j < b.len() {
        let order = match (old.get(i), b.get(j)) {
            (Some(x), Some(y)) => x.key.cmp(&y.key),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, _) => std::cmp::Ordering::Greater,
        };
        let merged = match order {
            std::cmp::Ordering::Less => {
                i += 1;
                scaled(&old[i - 1], wa)
            }
            std::cmp::Ordering::Greater => {
                j += 1;
                scaled(&b[j - 1], wb)
            }
            std::cmp::Ordering::Equal => {
                i += 1;
                j += 1;
                combine(scaled(&old[i - 1], wa), scaled(&b[j - 1], wb))
            }
        };
        if merged.weight > 0.0 && merged.weight.is_finite() {
            out.push(merged);
        }
    }
    *a = out;
}

fn scaled(s: &PropertySample, w: f32) -> PropertySample {
    PropertySample {
        weight: s.weight * w,
        ..s.clone()
    }
}

/// Two samples of one target as one, weighted by their weights.
fn combine(x: PropertySample, y: PropertySample) -> PropertySample {
    let total = x.weight + y.weight;
    if y.weight <= 0.0 {
        return x;
    }
    if x.weight <= 0.0 {
        return y;
    }
    let value = match (&x.value, &y.value, x.kind) {
        (_, _, TrackKind::Discrete) => None,
        (TrackValue::Numbers(a), TrackValue::Numbers(b), TrackKind::Quaternion)
            if a.len() == 4 && b.len() == 4 =>
        {
            Some(quaternion(a, x.weight, b, y.weight))
        }
        (TrackValue::Numbers(a), TrackValue::Numbers(b), _) if a.len() == b.len() => Some(
            a.iter()
                .zip(b)
                .map(|(a, b)| (a * x.weight + b * y.weight) / total)
                .collect(),
        ),
        _ => None,
    };
    let heaviest = if y.weight > x.weight {
        y.value
    } else {
        x.value
    };
    PropertySample {
        key: x.key,
        kind: x.kind,
        value: value.map_or(heaviest, TrackValue::Numbers),
        weight: total,
    }
}

/// The weighted, sign-aligned, normalized sum of two quaternions (`a` if it has no direction).
fn quaternion(a: &[f32], wa: f32, b: &[f32], wb: f32) -> Vec<f32> {
    let qa = Quat::from_slice(a);
    let qb = Quat::from_slice(b);
    let qb = if qa.dot(qb) < 0.0 { -qb } else { qb };
    let sum = qa * wa + qb * wb;
    let q = if sum.length_squared() > f32::EPSILON * f32::EPSILON {
        sum.normalize()
    } else {
        qa
    };
    q.to_array().to_vec()
}
