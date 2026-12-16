//! A property track compiled for sampling: numbers through the shared curves (one per number,
//! angles unwrapped the short way round first), quaternions slerped (or Hermite-blended and
//! normalized), and held values looked up.

use std::sync::Arc;

use concordia_assets::{Interp, PropertyTrack, PropertyTrackError, Tangent, TrackKind, TrackValue};
use concordia_core::math::Quat;

use crate::clip::{Span, span};
use crate::curve::{Curve, CurveKey};

/// What a track writes: an entity by path, a component, a field, and how the values reach it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PropertyTarget {
    /// `Name`s from the animated entity (`/`-separated, `..` up; empty: itself).
    pub path: String,
    /// The component's name.
    pub component: String,
    /// JSON pointer to the field (empty: the component's presence).
    pub field: String,
    /// The track's kind.
    pub kind: TrackKind,
}

/// The key tracks with one target share: a stable FNV-1a hash of the target (the same on every
/// platform and run, so poses hash and replay alike).
pub fn track_key(target: &PropertyTarget) -> u64 {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let kind = format!("{:?}", target.kind);
    let parts = [&target.path, &target.component, &target.field, &kind];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.bytes().chain(std::iter::once(0)) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(PRIME);
        }
    }
    hash
}

/// A validated property track, ready to sample at any time.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundProperty {
    key: u64,
    target: Arc<PropertyTarget>,
    sampler: Sampler,
}

#[derive(Debug, Clone, PartialEq)]
enum Sampler {
    /// One curve per number.
    Numbers(Vec<Curve>),
    /// Sign-aligned unit quaternions (and their component curves, for cubic tracks).
    Rotation {
        times: Vec<f32>,
        quats: Vec<Quat>,
        interp: Interp,
        cubic: Vec<Curve>,
    },
    /// Values held from each key to the next.
    Held {
        times: Vec<f32>,
        values: Vec<TrackValue>,
    },
}

impl BoundProperty {
    /// Checks `track` and compiles it.
    pub fn bind(track: &PropertyTrack) -> Result<Self, PropertyTrackError> {
        track.check()?;
        let target = PropertyTarget {
            path: track.path.clone(),
            component: track.component.clone(),
            field: track.field.clone(),
            kind: track.kind,
        };
        Ok(Self {
            key: track_key(&target),
            target: Arc::new(target),
            sampler: sampler(track),
        })
    }

    /// The target's key ([`track_key`]).
    pub fn key(&self) -> u64 {
        self.key
    }

    /// What it writes.
    pub fn target(&self) -> &Arc<PropertyTarget> {
        &self.target
    }

    /// The value at `time` seconds; the end keys' values outside the keys.
    pub fn sample(&self, time: f32) -> TrackValue {
        match &self.sampler {
            Sampler::Numbers(curves) => {
                TrackValue::Numbers(curves.iter().map(|c| c.sample(time)).collect())
            }
            Sampler::Rotation {
                times,
                quats,
                interp,
                cubic,
            } => TrackValue::Numbers(
                rotation(times, quats, *interp, cubic, time)
                    .to_array()
                    .to_vec(),
            ),
            Sampler::Held { times, values } => match span(times, time) {
                Span::Hold(k) | Span::Between { k, .. } => values[k].clone(),
            },
        }
    }
}

/// The sampler for a checked track.
fn sampler(track: &PropertyTrack) -> Sampler {
    let times: Vec<f32> = track.keys.iter().map(|k| k.time).collect();
    let numbers: Option<Vec<Vec<f32>>> = track
        .keys
        .iter()
        .map(|k| match &k.value {
            TrackValue::Numbers(v) => Some(v.clone()),
            TrackValue::Bool(_) | TrackValue::Text(_) => None,
        })
        .collect();
    match (track.kind, numbers) {
        (TrackKind::Discrete, _) | (_, None) => Sampler::Held {
            times,
            values: track.keys.iter().map(|k| k.value.clone()).collect(),
        },
        (TrackKind::Quaternion, Some(values)) => {
            let quats = aligned(&values);
            let as_numbers: Vec<Vec<f32>> = quats.iter().map(|q| q.to_array().to_vec()).collect();
            Sampler::Rotation {
                cubic: curves(track, &as_numbers, false),
                times,
                quats,
                interp: track.interp,
            }
        }
        (_, Some(values)) => Sampler::Numbers(curves(track, &values, track.wrap)),
    }
}

/// One curve per number of the keys' `values` (unwrapped first when they are angles).
fn curves(track: &PropertyTrack, values: &[Vec<f32>], wrap: bool) -> Vec<Curve> {
    let width = values.first().map_or(0, Vec::len);
    (0..width)
        .map(|c| {
            let mut column: Vec<f32> = values.iter().map(|v| v[c]).collect();
            if wrap {
                unwrap_degrees(&mut column);
            }
            let keys = track
                .keys
                .iter()
                .zip(column)
                .map(|(k, value)| CurveKey {
                    x: k.time,
                    value,
                    interp: track.interp,
                    tangent: k.tangents.get(c).copied().unwrap_or(Tangent::Auto),
                })
                .collect();
            let curve = Curve::new(keys);
            debug_assert!(curve.is_ok(), "the track was checked: {curve:?}");
            curve.unwrap_or_else(|_| constant_zero())
        })
        .collect()
}

/// A curve that is 0 everywhere (never reached: checked tracks always make curves).
fn constant_zero() -> Curve {
    Curve::new(vec![CurveKey {
        x: 0.0,
        value: 0.0,
        interp: Interp::Constant,
        tangent: Tangent::Flat,
    }])
    .unwrap_or_else(|_| unreachable!("one finite key is a curve"))
}

/// Moves each angle by whole turns to within half a turn of the one before, so interpolating
/// between neighbours takes the short way round (Godot's angle interpolation).
pub(crate) fn unwrap_degrees(angles: &mut [f32]) {
    for i in 1..angles.len() {
        let previous = angles[i - 1];
        let delta = (angles[i] - previous).rem_euclid(360.0);
        angles[i] = previous + if delta > 180.0 { delta - 360.0 } else { delta };
    }
}

/// The keys as unit quaternions, each flipped into the hemisphere of the one before.
fn aligned(values: &[Vec<f32>]) -> Vec<Quat> {
    let mut quats: Vec<Quat> = values
        .iter()
        .map(|v| Quat::from_xyzw(v[0], v[1], v[2], v[3]).normalize())
        .collect();
    for i in 1..quats.len() {
        if quats[i].dot(quats[i - 1]) < 0.0 {
            quats[i] = -quats[i];
        }
    }
    quats
}

/// The rotation at `time`: held, slerped, or the component curves normalized.
fn rotation(times: &[f32], quats: &[Quat], interp: Interp, cubic: &[Curve], time: f32) -> Quat {
    match (span(times, time), interp) {
        (Span::Hold(k), _) | (Span::Between { k, .. }, Interp::Constant) => quats[k],
        (Span::Between { k, s, .. }, Interp::Linear) => quats[k].slerp(quats[k + 1], s).normalize(),
        (Span::Between { .. }, Interp::Cubic) => {
            let c: Vec<f32> = cubic.iter().map(|c| c.sample(time)).collect();
            let q = Quat::from_xyzw(c[0], c[1], c[2], c[3]);
            if q.length_squared() > f32::EPSILON {
                q.normalize()
            } else {
                quats[0]
            }
        }
    }
}
