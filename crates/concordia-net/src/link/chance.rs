//! Seeded draws for the link simulator.

use std::time::Duration;

use rand_chacha::ChaCha8Rng;
use rand_core::{Rng, SeedableRng};

use super::settings::Probability;

/// A seeded random source for one direction of the link.
#[derive(Clone, Debug)]
pub(crate) struct Chance(ChaCha8Rng);

impl Chance {
    /// Stream `stream` of `seed`.
    pub(crate) fn new(seed: u64, stream: u64) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        rng.set_stream(stream);
        Self(rng)
    }

    /// True with probability `p`; always draws, so the draw sequence doesn't depend on `p`.
    pub(crate) fn happens(&mut self, p: Probability) -> bool {
        self.unit() < p.get()
    }

    /// `base` varied uniformly within `±jitter`, never below zero.
    pub(crate) fn jittered(&mut self, base: Duration, jitter: Duration) -> Duration {
        if jitter.is_zero() {
            return base;
        }
        let offset = jitter.mul_f64(2.0 * self.unit());
        (base + offset).saturating_sub(jitter)
    }

    /// A uniform draw in `[0, 1)` from 53 random bits.
    fn unit(&mut self) -> f64 {
        (self.0.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }
}
