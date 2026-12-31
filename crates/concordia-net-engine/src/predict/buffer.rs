//! The server's side of a player's inputs: a small buffer between the ticks a client says its
//! inputs belong to and the ticks the simulation takes them on.
//!
//! One client tick is taken per server tick, in order. On an empty buffer the server goes on without
//! input; what then arrives in a burst waits its turn, and once more than the configured number of
//! ticks wait, two are taken on one server tick (their inputs act together), but only for ticks the
//! server spent without input, plus a trickle for clock drift. So a client can't act faster than
//! time passes. Client ticks are claims: one may be at most [`MAX_LEAD_TICKS`] ahead of the
//! server ticks that passed, and one already received is ignored. A client whose messages all run too
//! far ahead for [`RESYNC_TICKS`] is taken at its word again: the server fell behind it, and without
//! this the player could never act again.

use std::collections::BTreeMap;

use super::InputFrame;
use crate::NetEngineError;
use crate::rpc::RpcCall;

/// How far a client's ticks may run ahead of the time that passed on the server.
pub const MAX_LEAD_TICKS: u64 = 64;
/// Server ticks of refused messages after which the client's clock is taken as it is.
pub const RESYNC_TICKS: u64 = 8;
/// The most client ticks that wait; older ones are dropped unprocessed.
pub const MAX_QUEUED_TICKS: usize = 32;
/// The most server ticks without input that count towards catching up.
pub const MAX_CREDIT_TICKS: u32 = 32;
/// Beyond the clock, one more client tick is allowed every this many server ticks (clock drift).
const DRIFT_TICKS: u64 = 16;

/// What became of a player's inputs, counted since it connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InputStats {
    /// Messages refused (malformed, forged ticks, not predicted RPCs).
    pub refused: u64,
    /// Client ticks dropped because too many waited.
    pub dropped: u64,
    /// Server ticks that took two client ticks at once.
    pub merged: u64,
    /// Server ticks without input.
    pub starved: u64,
}

/// One player's inputs waiting for their server tick.
#[derive(Debug, Clone, Default)]
pub struct InputBuffer {
    waiting: BTreeMap<u64, Vec<RpcCall>>,
    /// The newest client tick received, and the server tick it came on.
    received: Option<(u64, u64)>,
    /// How far the client may still run ahead, in 1/[`DRIFT_TICKS`] ticks.
    slack: u64,
    /// The server tick since which every new message ran too far ahead.
    ahead_since: Option<u64>,
    /// The newest client tick whose inputs were given to the simulation.
    released: Option<u64>,
    /// The newest one whose inputs the simulation has acted on (they act a tick after release).
    processed: Option<u64>,
    credit: u32,
    stats: InputStats,
}

impl InputBuffer {
    /// Takes in a message that arrived on server tick `now`: ticks not received before wait. Refuses
    /// one whose ticks run too far ahead of the server's clock.
    pub fn accept(&mut self, frame: InputFrame, now: u64) -> Result<(), NetEngineError> {
        let newest = frame.newest;
        let slack = match self.slack_after(newest, now) {
            Err(_) if self.fell_behind(now) => Some(MAX_LEAD_TICKS * DRIFT_TICKS),
            slack => slack.inspect_err(|_| self.refuse())?,
        };
        let Some(slack) = slack else {
            return Ok(());
        };
        let before = self.received.map(|(tick, _)| tick);
        self.slack = slack;
        self.ahead_since = None;
        self.received = Some((newest, now));
        let new = |tick: &u64| before.is_none_or(|b| *tick > b);
        self.waiting
            .extend(frame.into_ticks().filter(|(tick, _)| new(tick)));
        while self.waiting.len() > MAX_QUEUED_TICKS {
            self.waiting.pop_first();
            self.stats.dropped += 1;
        }
        Ok(())
    }

    /// The slack left if `newest` is taken now; `None` when it brings nothing new.
    fn slack_after(&self, newest: u64, now: u64) -> Result<Option<u64>, NetEngineError> {
        let most = MAX_LEAD_TICKS * DRIFT_TICKS;
        let Some((received, at)) = self.received else {
            return Ok(Some(most));
        };
        if newest <= received {
            return Ok(None);
        }
        let passed = now.saturating_sub(at).saturating_mul(DRIFT_TICKS + 1);
        let allowed = self.slack.saturating_add(passed);
        match (newest - received)
            .checked_mul(DRIFT_TICKS)
            .and_then(|used| allowed.checked_sub(used))
        {
            Some(left) => Ok(Some(left.min(most))),
            None => Err(NetEngineError::Rpc(format!(
                "input tick {newest} is too far ahead: tick {received} came {} server ticks ago",
                now.saturating_sub(at)
            ))),
        }
    }

    /// Notes a message too far ahead; whether they have come for [`RESYNC_TICKS`] now.
    fn fell_behind(&mut self, now: u64) -> bool {
        let since = *self.ahead_since.get_or_insert(now);
        now.saturating_sub(since) >= RESYNC_TICKS
    }

    /// Counts a refused message.
    pub(crate) fn refuse(&mut self) {
        self.stats.refused += 1;
    }

    /// Server tick `now`: the client ticks whose inputs the simulation takes now, oldest first (one,
    /// two when catching up past `depth` waiting ticks, or none).
    pub fn release(&mut self, now: u64, depth: u32) -> Vec<(u64, Vec<RpcCall>)> {
        self.processed = self.released;
        let Some(first) = self.waiting.pop_first() else {
            if self.received.is_some() {
                self.stats.starved += 1;
                self.credit = (self.credit + 1).min(MAX_CREDIT_TICKS);
            }
            return Vec::new();
        };
        let mut out = vec![first];
        if self.waiting.len() > depth as usize && self.may_catch_up(now) {
            self.stats.merged += 1;
            out.extend(self.waiting.pop_first());
        }
        self.released = out.last().map(|(tick, _)| *tick);
        out
    }

    /// Spends a credit; without one, true on every [`DRIFT_TICKS`]th tick.
    fn may_catch_up(&mut self, now: u64) -> bool {
        match self.credit.checked_sub(1) {
            Some(left) => {
                self.credit = left;
                true
            }
            None => now.is_multiple_of(DRIFT_TICKS),
        }
    }

    /// The newest client tick whose inputs this tick's state includes.
    pub fn processed(&self) -> Option<u64> {
        self.processed
    }

    /// Client ticks waiting.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// Its counters.
    pub fn stats(&self) -> InputStats {
        self.stats
    }
}
