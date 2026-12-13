//! How a number is squeezed onto the wire (filled in by 22.1b).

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
