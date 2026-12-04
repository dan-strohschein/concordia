//! `GodotRng`: Godot's `RandomNumberGenerator`, so seeded rolls in translated code and oracle
//! suites match the original bit for bit.
//!
//! The generator is PCG32 (O'Neill 2014, "PCG: A Family of Simple Fast Space-Efficient
//! Statistically Good Algorithms for Random Number Generation"; the XSH-RR output of
//! pcg-random.org's minimal C implementation, Apache-2.0), seeded on Godot's default stream.
//! Godot's float and range mappings were derived from the class reference and checked against
//! the 4.7.2 binary's output (`tests/fixtures/godot/oracle/probe.json`); no Godot source was read.

/// PCG32's state multiplier.
const MULTIPLIER: u64 = 6_364_136_223_846_793_005;
/// The stream Godot seeds every generator on (PCG's default increment).
const DEFAULT_STREAM: u64 = 1_442_695_040_888_963_407;

/// Godot's `RandomNumberGenerator`: `seed`, `state`, `randi`, `randf`, `randi_range` and
/// `randf_range`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GodotRng {
    seed: u64,
    state: u64,
    inc: u64,
}

impl GodotRng {
    /// A generator seeded like `rng.seed = seed`.
    pub fn new(seed: u64) -> Self {
        let mut rng = Self {
            seed,
            state: 0,
            inc: (DEFAULT_STREAM << 1) | 1,
        };
        rng.next_u32();
        rng.state = rng.state.wrapping_add(seed);
        rng.next_u32();
        rng
    }

    /// A generator at a saved `state` (Godot's `state` property).
    pub fn from_state(seed: u64, state: u64) -> Self {
        Self {
            seed,
            state,
            inc: (DEFAULT_STREAM << 1) | 1,
        }
    }

    /// The seed.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// The state (Godot's `state`).
    pub fn state(&self) -> u64 {
        self.state
    }

    /// PCG32's next output (XSH-RR).
    fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(MULTIPLIER).wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    /// `randi()`: a uniform 32-bit integer.
    pub fn randi(&mut self) -> u32 {
        self.next_u32()
    }

    /// `randf()`: a float in [0, 1]. One draw picks the exponent (its leading zeros), a second
    /// the mantissa with its top bit set.
    pub fn randf(&mut self) -> f32 {
        let exponent_bits = self.next_u32();
        if exponent_bits == 0 {
            return 0.0;
        }
        let significand = self.next_u32() | 0x8000_0000;
        let exp = -32 - exponent_bits.leading_zeros() as i32;
        // f32 conversion rounds like Godot's float cast; the scaling by 2^exp is exact.
        (significand as f32) * 2f32.powi(exp)
    }

    /// `randi_range(from, to)`: uniform over both ends, in either order.
    pub fn randi_range(&mut self, from: i32, to: i32) -> i32 {
        if from == to {
            return from;
        }
        let span = from.abs_diff(to);
        let low = from.min(to);
        match span.checked_add(1) {
            Some(bound) => low.wrapping_add(self.bounded(bound) as i32),
            None => low.wrapping_add(self.next_u32() as i32),
        }
    }

    /// `randf_range(from, to)`: `randf() * (to - from) + from`.
    pub fn randf_range(&mut self, from: f32, to: f32) -> f32 {
        self.randf() * (to - from) + from
    }

    /// A uniform value below `bound` without modulo bias (rejection below the threshold).
    fn bounded(&mut self, bound: u32) -> u32 {
        debug_assert!(bound > 0);
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let r = self.next_u32();
            if r >= threshold {
                return r % bound;
            }
        }
    }
}
