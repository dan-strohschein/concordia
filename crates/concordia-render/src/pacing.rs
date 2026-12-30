//! The frame-rate limit (M21 21.33; Unreal's `UGameUserSettings::SetFrameRateLimit`, Godot's
//! `Engine.max_fps`): the render thread, which draws a viewport after every simulation tick and
//! between them, waits until the limit allows the next frame. Presentation only: the simulation keeps its
//! fixed rate, so a limit never changes what is simulated or replayed.

use std::time::{Duration, Instant};

/// The highest limit (`UserSettings` allows 0 to 1000).
pub const MAX_FRAME_RATE: f32 = 1000.0;

/// The longest wait for a frame, so a tiny limit never holds up the render thread's other work.
const MAX_WAIT: Duration = Duration::from_secs(1);

/// Paces viewport frames to at most a frame rate.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FramePacer {
    /// The shortest time between redraws; none is no limit.
    interval: Option<Duration>,
    /// The earliest the next frame may start.
    due: Option<Instant>,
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
        self.interval = (fps > 0.0)
            .then(|| Duration::from_secs_f64((1.0 / f64::from(fps)).min(MAX_WAIT.as_secs_f64())));
        self.due = None;
        Ok(())
    }

    /// The limit in frames per second (0: none).
    pub fn limit(&self) -> f32 {
        self.interval
            .map_or(0.0, |i| (1.0 / i.as_secs_f64()) as f32)
    }

    /// How long a frame ready at `now` waits before it starts; the next one is paced from there.
    pub fn wait(&mut self, now: Instant) -> Duration {
        let Some(interval) = self.interval else {
            return Duration::ZERO;
        };
        let start = self.due.map_or(now, |due| due.max(now));
        self.due = Some(start + interval);
        start - now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_limit_never_waits() {
        let mut pacer = FramePacer::default();
        let now = Instant::now();
        assert!((0..5).all(|_| pacer.wait(now).is_zero()));
        assert_eq!(pacer.limit(), 0.0);
    }

    #[test]
    fn a_limit_spaces_frames_however_soon_they_are_ready() {
        let mut pacer = FramePacer::default();
        pacer.set_limit(20.0).unwrap();
        let start = Instant::now();
        let mut now = start;
        for _ in 0..20 {
            now += pacer.wait(now) + Duration::from_millis(8);
        }
        let took = (now - start).as_secs_f64();
        assert!(
            (took - 0.958).abs() < 1e-3,
            "19 waits of 50 ms and a draw: {took}"
        );
        assert!((pacer.limit() - 20.0).abs() < 1e-3);
        let late = now + Duration::from_secs(1);
        assert!(pacer.wait(late).is_zero(), "a late frame starts at once");
        pacer.set_limit(0.0).unwrap();
        assert!(pacer.wait(late).is_zero());
    }

    #[test]
    fn a_tiny_limit_waits_a_second_at_most() {
        let mut pacer = FramePacer::default();
        pacer.set_limit(0.01).unwrap();
        let now = Instant::now();
        pacer.wait(now);
        assert_eq!(pacer.wait(now), MAX_WAIT);
    }

    #[test]
    fn bad_limits_are_refused() {
        let mut pacer = FramePacer::default();
        for bad in [-1.0, 1000.5, f32::NAN, f32::INFINITY] {
            assert!(pacer.set_limit(bad).is_err(), "{bad}");
        }
    }
}
