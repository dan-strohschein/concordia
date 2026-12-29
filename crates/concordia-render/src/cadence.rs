//! Even frame pacing on fast screens (M19 D22). A game too heavy for its screen's full rate would
//! show some frames one refresh early and others one late. Its frames are held for as many
//! refreshes as fit in 1/60 s instead, so a 120 Hz screen shows a steady 60 frames a second.
//! Presentation only: the simulation keeps its fixed rate.

use std::time::Duration;

/// Refresh rates a screen can plausibly have (Hz); others leave frames unheld.
const RATES: std::ops::RangeInclusive<f64> = 20.0..=1000.0;

/// Frames are never held longer than this rate's interval.
const STEADY_HZ: f64 = 60.0;

/// Frames per decision, each on their median GPU time.
const FRAMES: usize = 30;

/// Shares of a refresh: a longer GPU frame starts holding, a shorter one stops it.
const HOLD_ABOVE: f64 = 0.95;
const FREE_BELOW: f64 = 0.75;

/// How much sooner than the wanted refresh a hold ends (a share of one), so rounding never costs
/// another refresh.
const EARLY: f64 = 0.125;

/// Decides how long each frame stays on screen from the frames' GPU times.
#[derive(Debug, Default)]
pub(crate) struct Cadence {
    /// The screen's refresh rate (Hz), once known.
    refresh_hz: Option<f64>,
    /// GPU times (ms) since the last decision.
    times: Vec<f64>,
    held: bool,
}

impl Cadence {
    /// Follows a screen of `hz`; an implausible rate means unknown.
    pub(crate) fn set_refresh(&mut self, hz: f64) {
        *self = Self {
            refresh_hz: RATES.contains(&hz).then_some(hz),
            ..Self::default()
        };
    }

    /// Notes a presented frame's GPU time; whether the hold changed.
    pub(crate) fn note(&mut self, gpu_ms: f64) -> bool {
        let Some(hz) = self.refresh_hz.filter(|_| gpu_ms.is_finite()) else {
            return false;
        };
        self.times.push(gpu_ms);
        if self.times.len() < FRAMES {
            return false;
        }
        self.times.sort_by(f64::total_cmp);
        let share = self.times[FRAMES / 2] * hz / 1000.0;
        self.times.clear();
        let held = share > if self.held { FREE_BELOW } else { HOLD_ABOVE };
        std::mem::replace(&mut self.held, held) != held
    }

    /// The least time each frame stays on screen; none shows it for as little as one refresh.
    pub(crate) fn hold(&self) -> Option<Duration> {
        let hz = self.refresh_hz.filter(|_| self.held)?;
        // Screens a little under a multiple of 60 (119.88 Hz) count as one.
        let refreshes = (hz / STEADY_HZ + 0.05).floor();
        (refreshes >= 2.0).then(|| Duration::from_secs_f64((refreshes - EARLY) / hz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(hz: f64, gpu_ms: &[f64]) -> Cadence {
        let mut cadence = Cadence::default();
        cadence.set_refresh(hz);
        for ms in gpu_ms {
            (0..FRAMES).for_each(|_| {
                cadence.note(*ms);
            });
        }
        cadence
    }

    /// The refreshes a frame stays for: the first at which its hold has passed.
    fn refreshes(cadence: &Cadence, hz: f64) -> u32 {
        cadence
            .hold()
            .map_or(1, |hold| (hold.as_secs_f64() * hz).ceil() as u32)
    }

    #[test]
    fn a_game_too_heavy_for_a_fast_screen_shows_a_steady_60() {
        for (hz, expected) in [(120.0, 2), (119.88, 2), (144.0, 2), (240.0, 4), (165.0, 2)] {
            let cadence = after(hz, &[14.6]);
            assert_eq!(refreshes(&cadence, hz), expected, "{hz} Hz");
        }
    }

    #[test]
    fn a_light_game_keeps_the_full_rate() {
        assert_eq!(after(120.0, &[5.0]).hold(), None);
    }

    #[test]
    fn a_60_hz_or_unknown_screen_never_holds() {
        for hz in [60.0, 59.94, 75.0, 0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(after(hz, &[30.0]).hold(), None, "{hz} Hz");
        }
        assert_eq!(Cadence::default().hold(), None);
    }

    /// Slower than 60 fps, frames are still held no longer than 1/60 s.
    #[test]
    fn a_very_heavy_game_is_not_held_back_further() {
        assert_eq!(refreshes(&after(120.0, &[40.0]), 120.0), 2);
    }

    #[test]
    fn the_hold_waits_for_a_clear_change() {
        assert!(after(120.0, &[8.2]).hold().is_some());
        assert!(after(120.0, &[7.0]).hold().is_none());
        assert!(after(120.0, &[14.6, 7.0]).hold().is_some(), "still held");
        assert!(after(120.0, &[14.6, 5.0]).hold().is_none(), "freed");
    }

    #[test]
    fn a_few_slow_frames_change_nothing() {
        let mut cadence = after(120.0, &[5.0]);
        let slow = |k: usize| if k.is_multiple_of(4) { 40.0 } else { 5.0 };
        assert!((0..4 * FRAMES).all(|k| !cadence.note(slow(k))));
        assert_eq!(cadence.hold(), None);
    }

    #[test]
    fn another_screen_starts_afresh() {
        let mut cadence = after(120.0, &[14.6]);
        cadence.set_refresh(60.0);
        assert_eq!(cadence.hold(), None);
    }
}
