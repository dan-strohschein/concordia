//! How a number is squeezed onto the wire: fixed-point ranges and "smallest three" rotations.

use crate::{BitReader, BitWriter, WireError};

/// A quantization rule for one replicated number; `None`-like `Exact` sends the full value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quantize {
    /// The value's own canonical wire bytes, unchanged.
    Exact,
    /// A float in `[min, max]` stored in `bits` bits (1..=32); error at most half a step.
    Range {
        /// Lowest value.
        min: f32,
        /// Highest value.
        max: f32,
        /// Bits per value.
        bits: u32,
    },
    /// A float in `[-1, 1]` (normals, unit directions) in `bits` bits.
    Unit {
        /// Bits per value.
        bits: u32,
    },
    /// A unit quaternion in "smallest three" form, `bits` bits per component.
    Rotation {
        /// Bits per component.
        bits: u32,
    },
}

/// The bound of the three smaller components of a unit quaternion: `1 / sqrt(2)`.
const SMALL_COMPONENT: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Quaternions shorter than this cannot be normalised.
const MIN_QUAT_LEN: f64 = 1e-6;

/// A validated linear mapping of `[min, max]` onto `bits`-bit integers.
#[derive(Clone, Copy, Debug)]
struct Linear {
    min: f64,
    max: f64,
    bits: u32,
    /// An even step count, so the range's midpoint (zero, for symmetric ranges) is exact.
    centred: bool,
}

impl Linear {
    fn new(min: f64, max: f64, bits: u32) -> Result<Self, WireError> {
        check_bits(bits, 1)?;
        if !(min.is_finite() && max.is_finite() && min < max) {
            return Err(WireError::Invalid(format!(
                "a quantize range needs finite min < max, got [{min}, {max}]"
            )));
        }
        Ok(Self {
            min,
            max,
            bits,
            centred: false,
        })
    }

    /// Like [`Linear::new`], but with an even step count (at least 2 bits), so the midpoint is
    /// a level: a quaternion's zero components survive exactly.
    fn centred(min: f64, max: f64, bits: u32) -> Result<Self, WireError> {
        check_bits(bits, 2)?;
        Ok(Self {
            centred: true,
            ..Self::new(min, max, bits)?
        })
    }

    fn steps(self) -> u64 {
        (1u64 << self.bits) - if self.centred { 2 } else { 1 }
    }

    fn half_step(self) -> f64 {
        (self.max - self.min) / self.steps() as f64 / 2.0
    }

    fn encode(self, w: &mut BitWriter, value: f64) -> Result<(), WireError> {
        if value.is_nan() {
            return Err(WireError::Invalid("NaN cannot be quantized".into()));
        }
        let t = (value.clamp(self.min, self.max) - self.min) / (self.max - self.min);
        let q = (t * self.steps() as f64)
            .round()
            .clamp(0.0, self.steps() as f64) as u64;
        w.write_bits(q, self.bits)
    }

    fn decode(self, r: &mut BitReader<'_>) -> Result<f64, WireError> {
        let q = r.read_bits(self.bits)?;
        let t = q.min(self.steps()) as f64 / self.steps() as f64;
        Ok((self.min + t * (self.max - self.min)).clamp(self.min, self.max))
    }
}

fn check_bits(bits: u32, lowest: u32) -> Result<(), WireError> {
    if (lowest..=32).contains(&bits) {
        Ok(())
    } else {
        Err(WireError::Invalid(format!(
            "{bits} bits per value is outside {lowest}..=32"
        )))
    }
}

impl Quantize {
    /// Checks the rule: bits in range (1..=32; rotations 2..=32), finite `min < max`.
    pub fn validate(&self) -> Result<(), WireError> {
        match *self {
            Self::Exact => Ok(()),
            Self::Range { .. } | Self::Unit { .. } => self.linear().map(|_| ()),
            Self::Rotation { bits } => check_bits(bits, 2),
        }
    }

    /// True for `Exact`.
    pub fn is_exact(&self) -> bool {
        matches!(self, Self::Exact)
    }

    /// The largest error one quantized float (or rotation component) may have; zero for `Exact`.
    pub fn max_error(&self) -> Result<f32, WireError> {
        self.validate()?;
        Ok(match *self {
            Self::Exact => 0.0,
            Self::Range { .. } | Self::Unit { .. } => self.linear()?.half_step() as f32,
            Self::Rotation { bits } => {
                Linear::centred(-SMALL_COMPONENT, SMALL_COMPONENT, bits)?.half_step() as f32
            }
        })
    }

    /// Writes one float: raw bits for `Exact`, fixed point for `Range`/`Unit` (clamped).
    pub fn encode_f32(&self, w: &mut BitWriter, value: f32) -> Result<(), WireError> {
        match self {
            Self::Exact => w.write_bits(u64::from(value.to_bits()), 32),
            Self::Range { .. } | Self::Unit { .. } => self.linear()?.encode(w, f64::from(value)),
            Self::Rotation { .. } => Err(not_a_float_rule()),
        }
    }

    /// Reads one float written by [`Quantize::encode_f32`] with the same rule.
    pub fn decode_f32(&self, r: &mut BitReader<'_>) -> Result<f32, WireError> {
        match self {
            Self::Exact => Ok(f32::from_bits(r.read_bits(32)? as u32)),
            Self::Range { .. } | Self::Unit { .. } => Ok(self.linear()?.decode(r)? as f32),
            Self::Rotation { .. } => Err(not_a_float_rule()),
        }
    }

    /// Writes a quaternion `[x, y, z, w]`: raw for `Exact`, "smallest three" for `Rotation`.
    pub fn encode_rotation(&self, w: &mut BitWriter, q: [f32; 4]) -> Result<(), WireError> {
        match *self {
            Self::Exact => q
                .iter()
                .try_for_each(|c| w.write_bits(u64::from(c.to_bits()), 32)),
            Self::Rotation { bits } => encode_smallest_three(w, q, bits),
            Self::Range { .. } | Self::Unit { .. } => Err(not_a_rotation_rule()),
        }
    }

    /// Reads a quaternion written by [`Quantize::encode_rotation`] with the same rule.
    pub fn decode_rotation(&self, r: &mut BitReader<'_>) -> Result<[f32; 4], WireError> {
        match *self {
            Self::Exact => {
                let mut q = [0.0f32; 4];
                for c in &mut q {
                    *c = f32::from_bits(r.read_bits(32)? as u32);
                }
                Ok(q)
            }
            Self::Rotation { bits } => decode_smallest_three(r, bits),
            Self::Range { .. } | Self::Unit { .. } => Err(not_a_rotation_rule()),
        }
    }

    fn linear(&self) -> Result<Linear, WireError> {
        match *self {
            Self::Range { min, max, bits } => Linear::new(f64::from(min), f64::from(max), bits),
            Self::Unit { bits } => Linear::new(-1.0, 1.0, bits),
            Self::Exact | Self::Rotation { .. } => Err(not_a_float_rule()),
        }
    }
}

fn not_a_float_rule() -> WireError {
    WireError::Invalid("a rotation rule cannot quantize a single float".into())
}

fn not_a_rotation_rule() -> WireError {
    WireError::Invalid("a range or unit rule cannot quantize a rotation".into())
}

/// Normalises `q` and flips it so its largest component is positive; returns it and that index.
fn canonical_quat(q: [f32; 4]) -> Result<([f64; 4], usize), WireError> {
    if q.iter().any(|c| !c.is_finite()) {
        return Err(WireError::Invalid(format!(
            "quaternion {q:?} has a non-finite component"
        )));
    }
    let q = q.map(f64::from);
    let len = q.iter().map(|c| c * c).sum::<f64>().sqrt();
    if len < MIN_QUAT_LEN {
        return Err(WireError::Invalid(format!(
            "quaternion {q:?} is too short to normalise"
        )));
    }
    let largest = (0..4)
        .max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs()))
        .unwrap_or(3);
    let sign = if q[largest] < 0.0 { -1.0 } else { 1.0 };
    Ok((q.map(|c| c * sign / len), largest))
}

fn encode_smallest_three(w: &mut BitWriter, q: [f32; 4], bits: u32) -> Result<(), WireError> {
    let small = Linear::centred(-SMALL_COMPONENT, SMALL_COMPONENT, bits)?;
    let (q, largest) = canonical_quat(q)?;
    w.write_bits(largest as u64, 2)?;
    (0..4)
        .filter(|&i| i != largest)
        .try_for_each(|i| small.encode(w, q[i]))
}

fn decode_smallest_three(r: &mut BitReader<'_>, bits: u32) -> Result<[f32; 4], WireError> {
    let small = Linear::centred(-SMALL_COMPONENT, SMALL_COMPONENT, bits)?;
    let largest = r.read_bits(2)? as usize;
    let mut q = [0.0f64; 4];
    for i in (0..4).filter(|&i| i != largest) {
        q[i] = small.decode(r)?;
    }
    let rest: f64 = q.iter().map(|c| c * c).sum();
    q[largest] = (1.0 - rest).max(0.0).sqrt();
    let len = q.iter().map(|c| c * c).sum::<f64>().sqrt();
    Ok(q.map(|c| (c / len) as f32))
}
