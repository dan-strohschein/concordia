//! One direction of a simulated link: decides when (and how often) each item is delivered,
//! and holds items until then, ordered by (deliver time, sequence).

use std::collections::BTreeMap;
use std::time::Duration;

use super::chance::Chance;
use super::settings::LinkSettings;
use super::stats::DirectionStats;
use crate::{ChannelId, PeerId};

/// How the link may treat an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A reliable-channel message: delayed only, in order within its channel.
    Reliable(ChannelId),
    /// An unreliable message: may be lost, duplicated or reordered.
    Unreliable,
    /// The peer's connect: delayed only, and nothing for the peer arrives before it.
    Open,
    /// The peer's disconnect (or close): delayed only, and arrives after everything else.
    Close,
}

/// One item to shape: its peer, kind and wire size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Offer {
    /// The peer it belongs to.
    pub(crate) peer: PeerId,
    /// How the link may treat it.
    pub(crate) kind: Kind,
    /// Its size in bytes (zero for events).
    pub(crate) len: usize,
}

/// Per-peer ordering and bandwidth state.
#[derive(Clone, Debug, Default)]
struct PeerState {
    /// When the capped link finishes sending what's already queued.
    link_free_at: Duration,
    /// The latest open delivery; nothing for the peer arrives earlier.
    open_floor: Duration,
    /// The latest delivery of anything for the peer.
    latest: Duration,
    /// The latest delivery per reliable channel.
    channel_floor: BTreeMap<ChannelId, Duration>,
}

/// One direction of the link and the items waiting in it.
#[derive(Debug)]
pub(crate) struct Shaper<I> {
    chance: Chance,
    queue: BTreeMap<(Duration, u64), I>,
    next_seq: u64,
    peers: BTreeMap<PeerId, PeerState>,
    stats: DirectionStats,
}

impl<I: Clone> Shaper<I> {
    /// An empty direction drawing from `chance`.
    pub(crate) fn new(chance: Chance) -> Self {
        Self {
            chance,
            queue: BTreeMap::new(),
            next_seq: 0,
            peers: BTreeMap::new(),
            stats: DirectionStats::default(),
        }
    }

    /// The direction's counters.
    pub(crate) fn stats(&self) -> DirectionStats {
        self.stats
    }

    /// Offers `item` at `now`; it's lost, queued once, or queued twice.
    pub(crate) fn offer(&mut self, now: Duration, settings: &LinkSettings, offer: Offer, item: I) {
        self.count_offer(offer.len);
        let unreliable = offer.kind == Kind::Unreliable;
        if unreliable && self.chance.happens(settings.loss) {
            self.stats.dropped += 1;
            return;
        }
        let copies = if unreliable && self.chance.happens(settings.duplication) {
            self.stats.duplicated += 1;
            2
        } else {
            1
        };
        for _ in 0..copies {
            let at = self.deliver_time(now, settings, offer);
            self.push(at, item.clone());
        }
        if offer.kind == Kind::Close {
            self.peers.remove(&offer.peer);
        }
    }

    /// Removes and returns every item due at `now`, in (deliver time, sequence) order.
    pub(crate) fn take_due(&mut self, now: Duration) -> Vec<I> {
        let mut due = Vec::new();
        while let Some(entry) = self.queue.first_entry() {
            if entry.key().0 > now {
                break;
            }
            due.push(entry.remove());
        }
        self.stats.delivered += due.len() as u64;
        due
    }

    /// The number of items waiting.
    pub(crate) fn pending(&self) -> usize {
        self.queue.len()
    }

    fn count_offer(&mut self, len: usize) {
        self.stats.sent += 1;
        self.stats.sent_bytes = self.stats.sent_bytes.saturating_add(len as u64);
    }

    fn push(&mut self, at: Duration, item: I) {
        debug_assert!(!self.queue.contains_key(&(at, self.next_seq)));
        self.queue.insert((at, self.next_seq), item);
        self.next_seq += 1;
    }

    /// When one copy of `offer` arrives: bandwidth, then flight time, then ordering floors.
    fn deliver_time(&mut self, now: Duration, settings: &LinkSettings, offer: Offer) -> Duration {
        let sent_at = self.transmit(now, settings, offer);
        let flight = self.flight(settings, offer.kind);
        let at = self.order(offer, sent_at.saturating_add(flight));
        if at > now {
            self.stats.delayed_bytes = self.stats.delayed_bytes.saturating_add(offer.len as u64);
        }
        at
    }

    /// When the last byte leaves under the bandwidth cap.
    fn transmit(&mut self, now: Duration, settings: &LinkSettings, offer: Offer) -> Duration {
        let cap = settings.bandwidth_bytes_per_sec;
        if cap == 0 || offer.len == 0 {
            return now;
        }
        let state = self.peers.entry(offer.peer).or_default();
        let start = now.max(state.link_free_at);
        let done = start.saturating_add(transmit_time(offer.len, cap));
        state.link_free_at = done;
        done
    }

    /// The one-way flight time; a reordered unreliable message skips the latency.
    fn flight(&mut self, settings: &LinkSettings, kind: Kind) -> Duration {
        if kind == Kind::Unreliable && self.chance.happens(settings.reordering) {
            self.stats.reordered += 1;
            return Duration::ZERO;
        }
        self.chance.jittered(settings.latency, settings.jitter)
    }

    /// Clamps `at` so opens, reliable channels and closes keep their order.
    fn order(&mut self, offer: Offer, at: Duration) -> Duration {
        let state = self.peers.entry(offer.peer).or_default();
        let mut at = at.max(state.open_floor);
        match offer.kind {
            Kind::Reliable(channel) => {
                let floor = state.channel_floor.entry(channel).or_default();
                at = at.max(*floor);
                *floor = at;
            }
            Kind::Unreliable => {}
            Kind::Open | Kind::Close => at = at.max(state.latest),
        }
        if offer.kind == Kind::Open {
            state.open_floor = at;
        }
        state.latest = state.latest.max(at);
        at
    }
}

/// How long `len` bytes take at `bytes_per_sec`.
fn transmit_time(len: usize, bytes_per_sec: u64) -> Duration {
    debug_assert!(bytes_per_sec > 0);
    let nanos = (len as u128 * 1_000_000_000) / u128::from(bytes_per_sec);
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}
