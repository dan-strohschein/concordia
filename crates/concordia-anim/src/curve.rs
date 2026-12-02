//! Keyed scalar curves over an `f32` domain (M12 12.10a, R16): per-key `Constant`, `Linear` or
//! `Cubic` interpolation, Hermite tangents (`Auto` clamped, `Flat`, `User` slopes), holding the
//! end values outside the keys. The Hermite basis is shared with the glTF cubic sampler.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The cubic Hermite basis weights at a fraction `s` of a segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hermite {
    /// Weight of the start value: 2s³ − 3s² + 1.
    pub h00: f32,
    /// Weight of the start tangent: s³ − 2s² + s.
    pub h10: f32,
    /// Weight of the end value: −2s³ + 3s².
    pub h01: f32,
    /// Weight of the end tangent: s³ − s².
    pub h11: f32,
}

impl Hermite {
    /// The weights at `s` (0 at the segment's start, 1 at its end).
    pub fn at(s: f32) -> Self {
        let (s2, s3) = (s * s, s * s * s);
        Self {
            h00: 2.0 * s3 - 3.0 * s2 + 1.0,
            h10: s3 - 2.0 * s2 + s,
            h01: -2.0 * s3 + 3.0 * s2,
            h11: s3 - s2,
        }
    }

    /// The spline value from values `p0`, `p1` and slopes `m0`, `m1` over a segment `span` long.
    pub fn blend(&self, span: f32, p0: f32, m0: f32, p1: f32, m1: f32) -> f32 {
        let (h10, h11) = (span * self.h10, span * self.h11);
        self.h00 * p0 + h10 * m0 + self.h01 * p1 + h11 * m1
    }
}

/// How a key's segment (to the next key) is interpolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Reflect)]
pub enum Interp {
    /// Hold the key's value until the next key.
    Constant,
    /// A straight line to the next key.
    Linear,
    /// A cubic Hermite spline, shaped by both keys' tangents.
    #[default]
    Cubic,
}

/// A key's slopes into and out of it (value units per domain unit).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum Tangent {
    /// Smooth, clamped so the curve never overshoots its keys; flat at the ends and at extrema.
    #[default]
    Auto,
    /// Zero slope on both sides.
    Flat,
    /// Explicit slopes: (in, out).
    User(f32, f32),
}

/// One key of a curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveKey {
    /// Where on the domain.
    pub x: f32,
    /// The value there.
    pub value: f32,
    /// How the segment after it is interpolated.
    pub interp: Interp,
    /// Its tangents (cubic segments only).
    pub tangent: Tangent,
}

/// Why keys don't make a curve.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CurveError {
    /// A curve needs at least one key.
    #[error("a curve needs at least one key")]
    NoKeys,
    /// A key's position, value or slope is NaN or infinite.
    #[error("key {index} has a non-finite position, value or slope")]
    NotFinite {
        /// The key.
        index: usize,
    },
    /// Keys must be at strictly increasing positions.
    #[error("key {index} at {x} is not after the key before it at {previous}")]
    NotIncreasing {
        /// The key.
        index: usize,
        /// Its position.
        x: f32,
        /// The previous key's position.
        previous: f32,
    },
}

/// A validated keyed scalar curve with its tangents resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    keys: Vec<CurveKey>,
    /// Resolved (in, out) slopes per key.
    slopes: Vec<(f32, f32)>,
}

impl Curve {
    /// A curve through `keys`: at least one, finite, at strictly increasing `x`.
    pub fn new(keys: Vec<CurveKey>) -> Result<Self, CurveError> {
        check(&keys)?;
        let slopes = (0..keys.len()).map(|i| slopes(&keys, i)).collect();
        Ok(Self { keys, slopes })
    }

    /// The keys, in order.
    pub fn keys(&self) -> &[CurveKey] {
        &self.keys
    }

    /// The value at `x`; the first key's value before it (and for NaN), the last's after it.
    pub fn sample(&self, x: f32) -> f32 {
        let last = self.keys.len() - 1;
        if x.is_nan() || x <= self.keys[0].x {
            return self.keys[0].value;
        }
        if x >= self.keys[last].x {
            return self.keys[last].value;
        }
        let k = self.keys.partition_point(|key| key.x <= x) - 1;
        self.segment(k, x)
    }

    /// The value at `x` between keys `k` and `k + 1`.
    fn segment(&self, k: usize, x: f32) -> f32 {
        let (a, b) = (&self.keys[k], &self.keys[k + 1]);
        let span = b.x - a.x;
        let s = (x - a.x) / span;
        match a.interp {
            Interp::Constant => a.value,
            Interp::Linear => a.value + (b.value - a.value) * s,
            Interp::Cubic => Hermite::at(s).blend(
                span,
                a.value,
                self.slopes[k].1,
                b.value,
                self.slopes[k + 1].0,
            ),
        }
    }
}

fn check(keys: &[CurveKey]) -> Result<(), CurveError> {
    if keys.is_empty() {
        return Err(CurveError::NoKeys);
    }
    for (index, key) in keys.iter().enumerate() {
        let user = match key.tangent {
            Tangent::User(i, o) => i.is_finite() && o.is_finite(),
            Tangent::Auto | Tangent::Flat => true,
        };
        if !(key.x.is_finite() && key.value.is_finite() && user) {
            return Err(CurveError::NotFinite { index });
        }
        if index > 0 && keys[index - 1].x >= key.x {
            return Err(CurveError::NotIncreasing {
                index,
                x: key.x,
                previous: keys[index - 1].x,
            });
        }
    }
    Ok(())
}

/// Key `i`'s (in, out) slopes.
fn slopes(keys: &[CurveKey], i: usize) -> (f32, f32) {
    match keys[i].tangent {
        Tangent::Flat => (0.0, 0.0),
        Tangent::User(i, o) => (i, o),
        Tangent::Auto => {
            let m = auto_slope(keys, i);
            (m, m)
        }
    }
}

/// The clamped auto slope: flat at the ends and at extrema, else the Catmull-Rom slope limited to
/// three times the smaller neighbouring secant (Fritsch–Carlson), so segments stay monotone.
fn auto_slope(keys: &[CurveKey], i: usize) -> f32 {
    if i == 0 || i + 1 == keys.len() {
        return 0.0;
    }
    let (a, k, b) = (&keys[i - 1], &keys[i], &keys[i + 1]);
    let before = (k.value - a.value) / (k.x - a.x);
    let after = (b.value - k.value) / (b.x - k.x);
    if before * after <= 0.0 {
        return 0.0;
    }
    let catmull_rom = (b.value - a.value) / (b.x - a.x);
    let limit = 3.0 * before.abs().min(after.abs());
    catmull_rom.clamp(-limit, limit)
}
