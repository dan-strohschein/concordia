//! Counters a link simulator keeps, for tests and `net.stats`.

/// Counters for one direction of the link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DirectionStats {
    /// Messages and events offered to the link.
    pub sent: u64,
    /// Message bytes offered to the link.
    pub sent_bytes: u64,
    /// Messages and events delivered out of the link (duplicates included).
    pub delivered: u64,
    /// Unreliable messages lost.
    pub dropped: u64,
    /// Unreliable messages delivered an extra time.
    pub duplicated: u64,
    /// Unreliable messages that skipped the latency.
    pub reordered: u64,
    /// Message bytes delivered later than they were offered.
    pub delayed_bytes: u64,
}

/// Counters for both directions of a link simulator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStats {
    /// Messages this side sent.
    pub outgoing: DirectionStats,
    /// Events this side received.
    pub incoming: DirectionStats,
    /// Delayed sends or disconnects the wrapped transport refused when they came due.
    pub send_errors: u64,
}
