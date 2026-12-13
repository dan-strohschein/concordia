//! QUIC transport settings: channels, keep-alive and idle timeout, validated on build.

use std::time::Duration;

use super::ChannelTable;
use crate::NetError;

/// The shortest keep-alive interval accepted.
pub const MIN_KEEP_ALIVE: Duration = Duration::from_millis(50);
/// The longest keep-alive interval accepted.
pub const MAX_KEEP_ALIVE: Duration = Duration::from_secs(60);
/// The shortest idle timeout accepted.
pub const MIN_IDLE_TIMEOUT: Duration = Duration::from_millis(200);
/// The longest idle timeout accepted.
pub const MAX_IDLE_TIMEOUT: Duration = Duration::from_secs(600);
/// The default keep-alive (heartbeat) interval.
pub const DEFAULT_KEEP_ALIVE: Duration = Duration::from_secs(1);
/// The default idle timeout.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(10);

/// Validated settings for a [`super::QuicTransport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuicConfig {
    channels: ChannelTable,
    keep_alive: Duration,
    idle_timeout: Duration,
}

impl QuicConfig {
    /// Starts a builder over `channels`, with the default keep-alive and idle timeout.
    pub fn builder(channels: ChannelTable) -> QuicConfigBuilder {
        QuicConfigBuilder {
            channels,
            keep_alive: DEFAULT_KEEP_ALIVE,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
        }
    }

    /// The channel table.
    pub fn channels(&self) -> &ChannelTable {
        &self.channels
    }

    /// How often an otherwise idle connection sends a heartbeat.
    pub fn keep_alive(&self) -> Duration {
        self.keep_alive
    }

    /// How long a silent peer has before it times out.
    pub fn idle_timeout(&self) -> Duration {
        self.idle_timeout
    }
}

/// Builds a [`QuicConfig`]; [`QuicConfigBuilder::build`] validates every setting.
#[derive(Clone, Debug)]
pub struct QuicConfigBuilder {
    channels: ChannelTable,
    keep_alive: Duration,
    idle_timeout: Duration,
}

impl QuicConfigBuilder {
    /// Sets the heartbeat interval (`MIN_KEEP_ALIVE..=MAX_KEEP_ALIVE`).
    pub fn keep_alive(mut self, interval: Duration) -> Self {
        self.keep_alive = interval;
        self
    }

    /// Sets the idle timeout (`MIN_IDLE_TIMEOUT..=MAX_IDLE_TIMEOUT`, at least twice the keep-alive).
    pub fn idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// Validates the settings and builds the config.
    pub fn build(self) -> Result<QuicConfig, NetError> {
        check_duration(
            "keep-alive",
            self.keep_alive,
            MIN_KEEP_ALIVE,
            MAX_KEEP_ALIVE,
        )?;
        check_duration(
            "idle timeout",
            self.idle_timeout,
            MIN_IDLE_TIMEOUT,
            MAX_IDLE_TIMEOUT,
        )?;
        check_heartbeat_fits(self.keep_alive, self.idle_timeout)?;
        Ok(QuicConfig {
            channels: self.channels,
            keep_alive: self.keep_alive,
            idle_timeout: self.idle_timeout,
        })
    }
}

/// Errors unless `min <= value <= max`.
fn check_duration(
    what: &str,
    value: Duration,
    min: Duration,
    max: Duration,
) -> Result<(), NetError> {
    if value < min || value > max {
        return Err(NetError::Invalid(format!(
            "{what} must be in {min:?}..={max:?}, got {value:?}"
        )));
    }
    Ok(())
}

/// Errors unless at least two heartbeats fit in the idle timeout, so one lost heartbeat is survivable.
fn check_heartbeat_fits(keep_alive: Duration, idle_timeout: Duration) -> Result<(), NetError> {
    if keep_alive.saturating_mul(2) > idle_timeout {
        return Err(NetError::Invalid(format!(
            "idle timeout {idle_timeout:?} must be at least twice the keep-alive {keep_alive:?}"
        )));
    }
    Ok(())
}
