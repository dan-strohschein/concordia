//! A seeded link simulator wrapping any `Transport` (M22 22.1c).
//!
//! [`LinkSimulator`] adds latency, jitter, loss, duplication, reordering and a bandwidth cap to
//! each direction of each peer's link. Loss, duplication and reordering touch only
//! [`Delivery::Unreliable`] channels; reliable channels, connects and disconnects are only
//! delayed, and keep their order.
//!
//! **Time is simulated.** The simulator never reads the wall clock: it keeps its own clock,
//! starting at zero, moved forward by [`LinkSimulator::advance`], [`LinkSimulator::set_now`] or
//! [`LinkSimulator::poll_at`]. [`Transport::poll`] delivers what is due at the current clock.
//! **Randomness is seeded** (ChaCha8, one stream per direction), and waiting items are ordered by
//! (deliver time, sequence), so the same seed, settings and calls give the same behaviour.

mod chance;
mod settings;
mod shaper;
mod stats;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use bytes::Bytes;

pub use settings::{LinkSettings, MAX_LINK_DELAY, PeerLink, Probability};
pub use stats::{DirectionStats, LinkStats};

use chance::Chance;
use shaper::{Kind, Offer, Shaper};

use crate::{ChannelId, Delivery, NetError, PeerId, Transport, TransportEvent};

/// Something this side asked the wrapped transport to do, held until the link delivers it.
#[derive(Clone, Debug)]
enum Outgoing {
    /// A message to send.
    Send {
        peer: PeerId,
        channel: ChannelId,
        bytes: Bytes,
    },
    /// A disconnect to forward.
    Disconnect { peer: PeerId, reason: String },
}

/// A [`Transport`] that passes traffic through a simulated, seeded, imperfect link.
#[derive(Debug)]
pub struct LinkSimulator<T: Transport> {
    inner: T,
    now: Duration,
    default_link: PeerLink,
    peer_links: BTreeMap<PeerId, PeerLink>,
    outgoing: Shaper<Outgoing>,
    incoming: Shaper<TransportEvent>,
    closing: BTreeSet<PeerId>,
    send_errors: u64,
}

impl<T: Transport> LinkSimulator<T> {
    /// Wraps `inner` with a perfect link by default; `seed` fixes every random draw.
    pub fn new(inner: T, seed: u64) -> Self {
        Self {
            inner,
            now: Duration::ZERO,
            default_link: PeerLink::default(),
            peer_links: BTreeMap::new(),
            outgoing: Shaper::new(Chance::new(seed, 0)),
            incoming: Shaper::new(Chance::new(seed, 1)),
            closing: BTreeSet::new(),
            send_errors: 0,
        }
    }

    /// Wraps `inner` with `link` as every peer's default.
    pub fn with_link(inner: T, seed: u64, link: PeerLink) -> Result<Self, NetError> {
        let mut sim = Self::new(inner, seed);
        sim.set_default_link(link)?;
        Ok(sim)
    }

    /// Sets the link used by peers without their own settings.
    pub fn set_default_link(&mut self, link: PeerLink) -> Result<(), NetError> {
        link.validate()?;
        self.default_link = link;
        Ok(())
    }

    /// Gives `peer` its own link settings; they apply to traffic offered from now on.
    pub fn set_peer_link(&mut self, peer: PeerId, link: PeerLink) -> Result<(), NetError> {
        link.validate()?;
        self.peer_links.insert(peer, link);
        Ok(())
    }

    /// Returns `peer` to the default link.
    pub fn clear_peer_link(&mut self, peer: PeerId) {
        self.peer_links.remove(&peer);
    }

    /// The link settings `peer` uses.
    pub fn link_for(&self, peer: PeerId) -> PeerLink {
        self.peer_links
            .get(&peer)
            .copied()
            .unwrap_or(self.default_link)
    }

    /// The simulated clock, from zero at construction.
    pub fn now(&self) -> Duration {
        self.now
    }

    /// Moves the simulated clock forward by `dt`.
    pub fn advance(&mut self, dt: Duration) -> Result<(), NetError> {
        let now = self.now.checked_add(dt).ok_or_else(|| {
            NetError::Invalid(format!("advancing the link clock by {dt:?} overflows"))
        })?;
        self.now = now;
        Ok(())
    }

    /// Sets the simulated clock to `now`, which may not be earlier than the current time.
    pub fn set_now(&mut self, now: Duration) -> Result<(), NetError> {
        if now < self.now {
            return Err(NetError::Invalid(format!(
                "the link clock can't go back from {:?} to {now:?}",
                self.now
            )));
        }
        self.now = now;
        Ok(())
    }

    /// Sets the clock to `now`, then polls.
    pub fn poll_at(&mut self, now: Duration) -> Result<Vec<TransportEvent>, NetError> {
        self.set_now(now)?;
        Ok(self.poll())
    }

    /// The counters for both directions.
    pub fn stats(&self) -> LinkStats {
        LinkStats {
            outgoing: self.outgoing.stats(),
            incoming: self.incoming.stats(),
            send_errors: self.send_errors,
        }
    }

    /// Sends and disconnects still in flight.
    pub fn pending_outgoing(&self) -> usize {
        self.outgoing.pending()
    }

    /// Received events still in flight.
    pub fn pending_incoming(&self) -> usize {
        self.incoming.pending()
    }

    /// The wrapped transport.
    pub fn inner(&self) -> &T {
        &self.inner
    }

    /// The wrapped transport, mutably (traffic sent through it bypasses the link).
    pub fn inner_mut(&mut self) -> &mut T {
        &mut self.inner
    }

    /// Unwraps the transport, discarding anything still in flight.
    pub fn into_inner(self) -> T {
        self.inner
    }

    /// Checks a send before it enters the link, as the wrapped transport would.
    fn check_send(&self, peer: PeerId, channel: ChannelId, len: usize) -> Result<Kind, NetError> {
        if self.closing.contains(&peer) {
            return Err(NetError::UnknownPeer(peer));
        }
        let delivery = self
            .inner
            .delivery(channel)
            .ok_or(NetError::UnknownChannel(channel))?;
        let max = self
            .inner
            .max_message_len(channel)
            .ok_or(NetError::UnknownChannel(channel))?;
        if len > max {
            return Err(NetError::TooLarge { channel, len, max });
        }
        Ok(kind_of(delivery, channel))
    }

    /// Hands every due send and disconnect to the wrapped transport.
    fn flush_outgoing(&mut self) {
        for item in self.outgoing.take_due(self.now) {
            let result = match item {
                Outgoing::Send {
                    peer,
                    channel,
                    bytes,
                } => self.inner.send(peer, channel, bytes),
                Outgoing::Disconnect { peer, reason } => self.inner.disconnect(peer, &reason),
            };
            if let Err(error) = result {
                self.send_errors += 1;
                tracing::debug!(%error, "link simulator: delayed operation refused");
            }
        }
    }

    /// Puts every new event from the wrapped transport into the incoming link.
    fn receive_from_inner(&mut self) {
        for event in self.inner.poll() {
            let offer = self.incoming_offer(&event);
            let settings = self.link_for(offer.peer).incoming;
            self.incoming.offer(self.now, &settings, offer, event);
        }
    }

    /// How the incoming link treats `event`.
    fn incoming_offer(&self, event: &TransportEvent) -> Offer {
        match event {
            TransportEvent::Connected { peer } => Offer {
                peer: *peer,
                kind: Kind::Open,
                len: 0,
            },
            TransportEvent::Disconnected { peer, .. } => Offer {
                peer: *peer,
                kind: Kind::Close,
                len: 0,
            },
            TransportEvent::Message {
                peer,
                channel,
                bytes,
            } => Offer {
                peer: *peer,
                kind: self
                    .inner
                    .delivery(*channel)
                    .map_or(Kind::Reliable(*channel), |d| kind_of(d, *channel)),
                len: bytes.len(),
            },
        }
    }

    /// Forgets closing peers whose disconnect has been delivered.
    fn note_delivered(&mut self, events: &[TransportEvent]) {
        for event in events {
            if let TransportEvent::Disconnected { peer, .. } = event {
                self.closing.remove(peer);
            }
        }
    }
}

impl<T: Transport> Transport for LinkSimulator<T> {
    fn send(&mut self, peer: PeerId, channel: ChannelId, bytes: Bytes) -> Result<(), NetError> {
        let kind = self.check_send(peer, channel, bytes.len())?;
        let offer = Offer {
            peer,
            kind,
            len: bytes.len(),
        };
        let settings = self.link_for(peer).outgoing;
        let item = Outgoing::Send {
            peer,
            channel,
            bytes,
        };
        self.outgoing.offer(self.now, &settings, offer, item);
        self.flush_outgoing();
        Ok(())
    }

    fn poll(&mut self) -> Vec<TransportEvent> {
        self.flush_outgoing();
        self.receive_from_inner();
        let events = self.incoming.take_due(self.now);
        self.note_delivered(&events);
        events
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) -> Result<(), NetError> {
        if !self.closing.insert(peer) {
            return Err(NetError::UnknownPeer(peer));
        }
        let offer = Offer {
            peer,
            kind: Kind::Close,
            len: 0,
        };
        let settings = self.link_for(peer).outgoing;
        let item = Outgoing::Disconnect {
            peer,
            reason: reason.to_owned(),
        };
        self.outgoing.offer(self.now, &settings, offer, item);
        self.flush_outgoing();
        Ok(())
    }

    fn delivery(&self, channel: ChannelId) -> Option<Delivery> {
        self.inner.delivery(channel)
    }

    fn max_message_len(&self, channel: ChannelId) -> Option<usize> {
        self.inner.max_message_len(channel)
    }
}

/// The link treatment for a channel's delivery mode.
fn kind_of(delivery: Delivery, channel: ChannelId) -> Kind {
    match delivery {
        Delivery::ReliableOrdered => Kind::Reliable(channel),
        Delivery::Unreliable => Kind::Unreliable,
    }
}
