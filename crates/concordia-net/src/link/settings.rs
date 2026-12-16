//! Link settings: what one direction of a simulated link does to traffic.

use std::time::Duration;

use crate::NetError;

/// The longest one-way latency or jitter a link accepts.
pub const MAX_LINK_DELAY: Duration = Duration::from_secs(60);

/// A probability in `[0, 1]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Probability(f64);

impl Probability {
    /// Never.
    pub const NEVER: Self = Self(0.0);
    /// Always.
    pub const ALWAYS: Self = Self(1.0);

    /// Validates that `p` is finite and in `[0, 1]`.
    pub fn new(p: f64) -> Result<Self, NetError> {
        if p.is_finite() && (0.0..=1.0).contains(&p) {
            Ok(Self(p))
        } else {
            Err(NetError::Invalid(format!(
                "probability {p} must be a finite number in [0, 1]"
            )))
        }
    }

    /// The value in `[0, 1]`.
    pub fn get(self) -> f64 {
        self.0
    }
}

/// What one direction of a link does to traffic; the default is a perfect link.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkSettings {
    /// One-way latency added to every message and event.
    pub latency: Duration,
    /// Each delivery's latency varies uniformly within `±jitter` (never below zero).
    pub jitter: Duration,
    /// Chance an unreliable message is lost.
    pub loss: Probability,
    /// Chance an unreliable message arrives twice.
    pub duplication: Probability,
    /// Chance an unreliable message skips the latency and overtakes earlier ones (netem style).
    pub reordering: Probability,
    /// Bandwidth cap in bytes per second; 0 means unlimited.
    pub bandwidth_bytes_per_sec: u64,
}

impl LinkSettings {
    /// A perfect link: no delay, loss, duplication, reordering or cap.
    pub fn perfect() -> Self {
        Self::default()
    }

    /// Checks the durations are within [`MAX_LINK_DELAY`].
    pub fn validate(&self) -> Result<(), NetError> {
        check_delay("latency", self.latency)?;
        check_delay("jitter", self.jitter)
    }
}

/// The settings for both directions of one peer's link.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PeerLink {
    /// Applied to messages this side sends.
    pub outgoing: LinkSettings,
    /// Applied to events this side receives.
    pub incoming: LinkSettings,
}

impl PeerLink {
    /// The same settings in both directions.
    pub fn symmetric(settings: LinkSettings) -> Self {
        Self {
            outgoing: settings,
            incoming: settings,
        }
    }

    /// Validates both directions.
    pub fn validate(&self) -> Result<(), NetError> {
        self.outgoing.validate()?;
        self.incoming.validate()
    }
}

fn check_delay(name: &str, value: Duration) -> Result<(), NetError> {
    if value <= MAX_LINK_DELAY {
        Ok(())
    } else {
        Err(NetError::Invalid(format!(
            "{name} of {value:?} exceeds the {MAX_LINK_DELAY:?} limit"
        )))
    }
}
