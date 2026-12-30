//! The server's clock as a client estimates it from snapshots.
//!
//! Each new snapshot says "the server is at tick T" at some tick of the client's own. The
//! difference between the two clocks is steady but for the network's jitter, so the estimate moves
//! only a small part of the way to each new sample, and never faster than [`MAX_SLEW`]. What is
//! shown then runs evenly, at most 5% fast or slow. A difference larger than [`JUMP_SECONDS`]
//! (a stall, a long pause) is taken at once.

use concordia_core::time::TickRate;

/// The share of a sample's difference taken each time.
const GAIN: f64 = 1.0 / 32.0;
/// The most the estimate moves against the client's clock in one tick, in ticks.
const MAX_SLEW: f64 = 0.05;
/// A difference past this many seconds is no jitter.
const JUMP_SECONDS: f64 = 0.25;

/// The estimate.
#[derive(Debug, Default)]
pub(super) struct SnapshotClock {
    /// Client ticks so far.
    ticks: u64,
    /// The newest server tick heard of.
    newest: Option<u64>,
    /// Whether `newest` is from this tick.
    fresh: bool,
    /// The server's ticks minus the client's.
    offset: Option<f64>,
    /// [`JUMP_SECONDS`] in ticks.
    jump: f64,
}

impl SnapshotClock {
    pub(super) fn new(rate: TickRate) -> Self {
        Self {
            jump: JUMP_SECONDS * f64::from(rate.hz()),
            ..Self::default()
        }
    }

    /// A snapshot of server tick `tick` arrived.
    pub(super) fn heard(&mut self, tick: u64) {
        if self.newest.is_none_or(|n| tick > n) {
            self.newest = Some(tick);
            self.fresh = true;
        }
    }

    /// One client tick passed, its snapshots heard.
    pub(super) fn advance(&mut self) {
        self.ticks += 1;
        let Some(newest) = self.newest.filter(|_| std::mem::take(&mut self.fresh)) else {
            return;
        };
        let sample = newest as f64 - self.ticks as f64;
        self.offset = Some(match self.offset {
            Some(offset) if (sample - offset).abs() <= self.jump => {
                offset + ((sample - offset) * GAIN).clamp(-MAX_SLEW, MAX_SLEW)
            }
            _ => sample,
        });
    }

    /// The newest server tick heard of.
    pub(super) fn newest(&self) -> Option<u64> {
        self.newest
    }

    /// The server tick a snapshot arriving now should be of.
    pub(super) fn now(&self) -> Option<f64> {
        Some(self.ticks as f64 + self.offset?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clock fed one snapshot a tick, each `late(i)` ticks after it was sent.
    fn run(ticks: u64, late: impl Fn(u64) -> u64) -> Vec<f64> {
        let mut clock = SnapshotClock::new(TickRate::HZ_60);
        (0..ticks)
            .map(|now| {
                (0..=now)
                    .filter(|sent| sent + late(*sent) == now)
                    .for_each(|sent| clock.heard(100 + sent));
                clock.advance();
                clock.now().unwrap_or(f64::NAN)
            })
            .collect()
    }

    #[test]
    fn a_steady_link_gives_the_exact_clock() {
        let now = run(50, |_| 3);
        assert_eq!(now[10], 107.0);
        assert_eq!(now[49], 146.0);
    }

    #[test]
    fn jitter_never_makes_the_clock_jump() {
        let now = run(600, |i| 3 + (i * 7919) % 5);
        for pair in now[10..].windows(2) {
            let step = pair[1] - pair[0];
            assert!((0.95..=1.05).contains(&step), "{step}");
        }
    }

    #[test]
    fn a_stall_is_taken_at_once() {
        // The server is silent for a second, then 60 ticks behind where the client had it.
        let mut clock = SnapshotClock::new(TickRate::HZ_60);
        for tick in 0..10 {
            clock.heard(tick);
            clock.advance();
        }
        (0..60).for_each(|_| clock.advance());
        clock.heard(10);
        clock.advance();
        assert_eq!(clock.now(), Some(10.0));
    }
}
