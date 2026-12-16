//! The frame-rate limit (M21 21.33; Unreal's `UGameUserSettings::SetFrameRateLimit`, Godot's
//! `Engine.max_fps`): the play viewport, which redraws after every simulation tick, skips a
//! redraw that comes sooner than the limit allows. Presentation only: the simulation keeps its
//! fixed rate, so a limit never changes what is simulated or replayed.

use std::time::{Duration, Instant};

/// The highest limit (`UserSettings` allows 0 to 1000).
pub const MAX_FRAME_RATE: f32 = 1000.0;

/// Paces play-viewport redraws to at most a frame rate.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FramePacer {
    /// The shortest time between redraws; none is no limit.
    interval: Option<Duration>,
    /// When the last redraw was let through.
    last: Option<Instant>,
}

/// A limit that isn't 0 (none) or a finite rate up to [`MAX_FRAME_RATE`].
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("frame-rate limit must be 0 (none) or up to {MAX_FRAME_RATE} frames per second, not {0}")]
pub struct FrameRateError(pub f32);

impl FramePacer {
    /// Limits redraws to `fps` per second; 0 removes the limit.
    pub fn set_limit(&mut self, fps: f32) -> Result<(), FrameRateError> {
        if !fps.is_finite() || !(0.0..=MAX_FRAME_RATE).contains(&fps) {
            return Err(FrameRateError(fps));
        }
        self.interval = (fps > 0.0).then(|| Duration::from_secs_f64(1.0 / f64::from(fps)));
        Ok(())
    }

    /// The limit in frames per second (0: none).
    pub fn limit(&self) -> f32 {
        self.interval
            .map_or(0.0, |i| (1.0 / i.as_secs_f64()) as f32)
    }

    /// Whether a redraw at `now` may go ahead; one that may is remembered as the last.
    pub fn admit(&mut self, now: Instant) -> bool {
        let due = match (self.interval, self.last) {
            (Some(interval), Some(last)) => now.saturating_duration_since(last) >= interval,
            _ => true,
        };
        if due {
            self.last = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_limit_admits_every_redraw() {
        let mut pacer = FramePacer::default();
        let now = Instant::now();
        assert!((0..5).all(|_| pacer.admit(now)));
        assert_eq!(pacer.limit(), 0.0);
    }

    #[test]
    fn a_limit_skips_redraws_that_come_too_soon() {
        let mut pacer = FramePacer::default();
        pacer.set_limit(30.0).unwrap();
        let start = Instant::now();
        let tick = Duration::from_secs_f64(1.0 / 60.0);
        let admitted = (0..60).filter(|i| pacer.admit(start + tick * *i)).count();
        assert_eq!(admitted, 30, "a 60 Hz tick shown at 30 fps");
        assert!((pacer.limit() - 30.0).abs() < 1e-3);
        pacer.set_limit(0.0).unwrap();
        assert!(pacer.admit(start + tick * 60) && pacer.admit(start + tick * 60));
    }

    #[test]
    fn bad_limits_are_refused() {
        let mut pacer = FramePacer::default();
        for bad in [-1.0, 1000.5, f32::NAN, f32::INFINITY] {
            assert!(pacer.set_limit(bad).is_err(), "{bad}");
        }
    }
}
