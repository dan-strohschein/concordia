//! Key reduction (12.11): the frames, chosen greedily, whose cubic keys reproduce every sample
//! within a tolerance. Each key holds its sample and the samples' slope there (`User` tangents,
//! `Flat` where level), so a key never changes its neighbours' segments. Greedy insertion of the
//! worst frame always ends: with every frame keyed the curve passes through each sample exactly.

use std::collections::BTreeSet;

use concordia_anim::Key;
use concordia_anim::curve::{Curve, CurveKey, Interp, Tangent};

use super::{BakeError, check_tolerance};

/// The default reduction tolerance, in value units (metres, degrees, plain numbers).
pub const DEFAULT_TOLERANCE: f32 = 1e-4;

/// Cubic keys at a subset of the frames of `samples` (one per frame from 0) whose curve is
/// within `tolerance` of every sample.
pub fn reduce_keys(samples: &[f32], tolerance: f32) -> Result<Vec<Key>, BakeError> {
    reduce_keys_keeping(samples, tolerance, &BTreeSet::new())
}

/// [`reduce_keys`], keying every frame of `keep` (frames past the samples are ignored).
pub(crate) fn reduce_keys_keeping(
    samples: &[f32],
    tolerance: f32,
    keep: &BTreeSet<usize>,
) -> Result<Vec<Key>, BakeError> {
    check_tolerance(tolerance)?;
    check_samples(samples)?;
    let mut kept: BTreeSet<usize> = keep
        .iter()
        .copied()
        .filter(|f| *f < samples.len())
        .collect();
    kept.insert(0);
    loop {
        let keys = keys_at(samples, &kept);
        match worst_frame(samples, &keys)? {
            Some((frame, error)) if error > tolerance && kept.insert(frame) => {}
            _ => return Ok(keys),
        }
    }
}

/// Refuses no samples, non-finite samples and more frames than a clip can key.
fn check_samples(samples: &[f32]) -> Result<(), BakeError> {
    if samples.is_empty() {
        return Err(BakeError::Samples("there are no samples to key".to_owned()));
    }
    if u32::try_from(samples.len()).is_err() {
        return Err(BakeError::Samples(format!(
            "{} samples are more frames than a clip holds",
            samples.len()
        )));
    }
    match samples.iter().position(|v| !v.is_finite()) {
        Some(frame) => Err(BakeError::Samples(format!(
            "the sample at frame {frame} is not finite"
        ))),
        None => Ok(()),
    }
}

/// Cubic keys at the frames `kept`, each with the samples' slope there.
fn keys_at(samples: &[f32], kept: &BTreeSet<usize>) -> Vec<Key> {
    kept.iter()
        .map(|&f| Key {
            frame: f as u32,
            value: samples[f],
            interp: Interp::Cubic,
            tangent: tangent(slope(samples, f)),
        })
        .collect()
}

/// The samples' slope at frame `f` per frame: central inside, one-sided at the ends (finite
/// samples whose differences overflow give 0).
fn slope(samples: &[f32], f: usize) -> f32 {
    let last = samples.len() - 1;
    let s = match (f.checked_sub(1), (f < last).then_some(f + 1)) {
        (Some(a), Some(b)) => (samples[b] - samples[a]) / 2.0,
        (None, Some(b)) => samples[b] - samples[f],
        (Some(a), None) => samples[f] - samples[a],
        (None, None) => 0.0,
    };
    if s.is_finite() { s } else { 0.0 }
}

/// `User` slopes, or `Flat` where the curve is level.
fn tangent(slope: f32) -> Tangent {
    match slope == 0.0 {
        true => Tangent::Flat,
        false => Tangent::User(slope, slope),
    }
}

/// The frame where the curve through `keys` is furthest from its sample, and how far.
fn worst_frame(samples: &[f32], keys: &[Key]) -> Result<Option<(usize, f32)>, BakeError> {
    let curve = curve_of(keys)?;
    Ok(samples
        .iter()
        .enumerate()
        .map(|(f, v)| (f, (curve.sample(f as f32) - v).abs()))
        .fold(None, |worst: Option<(usize, f32)>, (f, e)| match worst {
            Some((_, w)) if w >= e => worst,
            _ => Some((f, e)),
        }))
}

/// `keys` as a curve over frames, as clip playback builds it.
pub(crate) fn curve_of(keys: &[Key]) -> Result<Curve, BakeError> {
    Curve::new(
        keys.iter()
            .map(|k| CurveKey {
                x: k.frame as f32,
                value: k.value,
                interp: k.interp,
                tangent: k.tangent,
            })
            .collect(),
    )
    .map_err(|e| BakeError::Samples(e.to_string()))
}
