//! An in-memory `Transport` for tests (M22 22.1a): a connected pair, or a hub that hands out
//! clients of one server endpoint.
//!
//! Same semantics as QUIC: every channel is ordered and nothing is ever dropped, corrupted or
//! duplicated here (losing, delaying and reordering is the link simulator's job). Size limits
//! come from the same [`ChannelTable`]. Delivery is immediate: a message is visible to the
//! other side's next `poll`.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use bytes::Bytes;

use crate::channels::{ChannelTable, check_reason};
use crate::{ChannelId, Delivery, DisconnectReason, NetError, PeerId, Transport, TransportEvent};

/// The peer id every client of a pair or hub gives the other side.
const SERVER_PEER: PeerId = PeerId(1);
/// The reason peers see when an endpoint is dropped without disconnecting.
const DROPPED_REASON: &str = "transport dropped";

/// The way to one remote endpoint.
struct Link {
    /// The remote endpoint's inbox.
    to: Sender<Envelope>,
    /// The id the remote endpoint knows this side by.
    remote_id: PeerId,
}

/// What lands in an endpoint's inbox; `peer` is in the receiver's numbering.
enum Envelope {
    /// A link to a new peer.
    Connected { peer: PeerId, link: Link },
    /// A message from a peer.
    Message {
        peer: PeerId,
        channel: ChannelId,
        bytes: Bytes,
    },
    /// The peer closed the link.
    Closed { peer: PeerId, reason: String },
}

/// One in-memory endpoint; learns its peers only through its inbox, so events stay ordered.
pub struct MemoryTransport {
    channels: ChannelTable,
    inbox: Receiver<Envelope>,
    peers: HashMap<PeerId, Link>,
    pending: Vec<TransportEvent>,
}

impl MemoryTransport {
    /// Two endpoints connected to each other; each sees the other as `PeerId(1)`.
    pub fn pair(channels: ChannelTable) -> (Self, Self) {
        let (a_inbox, a) = Self::endpoint(channels.clone());
        let (b_inbox, b) = Self::endpoint(channels);
        let linked = link(&a_inbox, SERVER_PEER, &b_inbox, SERVER_PEER);
        debug_assert!(linked.is_ok(), "both inboxes are alive");
        (a, b)
    }

    /// A fresh endpoint and the sender for its inbox.
    fn endpoint(channels: ChannelTable) -> (Sender<Envelope>, Self) {
        let (sender, inbox) = channel();
        let transport = Self {
            channels,
            inbox,
            peers: HashMap::new(),
            pending: Vec::new(),
        };
        (sender, transport)
    }

    /// The connected peers, in id order, as of the last poll.
    pub fn peers(&self) -> Vec<PeerId> {
        let mut peers: Vec<PeerId> = self.peers.keys().copied().collect();
        peers.sort_unstable();
        peers
    }

    /// The channel table this transport was built with.
    pub fn channels(&self) -> &ChannelTable {
        &self.channels
    }

    /// Moves everything in the inbox into `pending`.
    fn drain(&mut self) {
        while let Ok(envelope) = self.inbox.try_recv() {
            self.apply(envelope);
        }
    }

    /// Updates peer state for one envelope and queues the public event, if any.
    fn apply(&mut self, envelope: Envelope) {
        match envelope {
            Envelope::Connected { peer, link } => {
                self.peers.insert(peer, link);
                self.pending.push(TransportEvent::Connected { peer });
            }
            Envelope::Message {
                peer,
                channel,
                bytes,
            } => {
                if self.peers.contains_key(&peer) {
                    self.pending.push(TransportEvent::Message {
                        peer,
                        channel,
                        bytes,
                    });
                }
            }
            Envelope::Closed { peer, reason } => {
                if self.peers.remove(&peer).is_some() {
                    let reason = DisconnectReason::Remote(reason);
                    self.pending
                        .push(TransportEvent::Disconnected { peer, reason });
                }
            }
        }
    }
}

impl Transport for MemoryTransport {
    fn send(&mut self, peer: PeerId, channel: ChannelId, bytes: Bytes) -> Result<(), NetError> {
        self.channels.check(channel, bytes.len())?;
        let link = self.peers.get(&peer).ok_or(NetError::UnknownPeer(peer))?;
        // A dropped remote has already queued its `Closed`; the message is lost in flight.
        let _ = link.to.send(Envelope::Message {
            peer: link.remote_id,
            channel,
            bytes,
        });
        Ok(())
    }

    fn poll(&mut self) -> Vec<TransportEvent> {
        self.drain();
        std::mem::take(&mut self.pending)
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) -> Result<(), NetError> {
        check_reason(reason)?;
        self.drain();
        let link = self
            .peers
            .remove(&peer)
            .ok_or(NetError::UnknownPeer(peer))?;
        let _ = link.to.send(Envelope::Closed {
            peer: link.remote_id,
            reason: reason.to_owned(),
        });
        self.pending.push(TransportEvent::Disconnected {
            peer,
            reason: DisconnectReason::Local,
        });
        Ok(())
    }

    fn delivery(&self, channel: ChannelId) -> Option<Delivery> {
        self.channels.delivery(channel)
    }

    fn max_message_len(&self, channel: ChannelId) -> Option<usize> {
        self.channels.max_message_len(channel)
    }
}

impl Drop for MemoryTransport {
    fn drop(&mut self) {
        // Pick up connects not yet polled, so every peer that knows us hears we are gone.
        self.drain();
        for link in self.peers.values() {
            let reason = DROPPED_REASON.to_owned();
            let _ = link.to.send(Envelope::Closed {
                peer: link.remote_id,
                reason,
            });
        }
    }
}

impl std::fmt::Debug for MemoryTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryTransport")
            .field("peers", &self.peers())
            .finish_non_exhaustive()
    }
}

/// Hands out clients connected to one server endpoint; server-side peer ids count up from 1.
pub struct MemoryHub {
    channels: ChannelTable,
    server_inbox: Sender<Envelope>,
    next_peer: u64,
}

impl MemoryHub {
    /// A hub and its server endpoint.
    pub fn new(channels: ChannelTable) -> (Self, MemoryTransport) {
        let (server_inbox, server) = MemoryTransport::endpoint(channels.clone());
        let hub = Self {
            channels,
            server_inbox,
            next_peer: SERVER_PEER.0,
        };
        (hub, server)
    }

    /// A new client connected to the server; it sees the server as `PeerId(1)`.
    pub fn connect(&mut self) -> Result<MemoryTransport, NetError> {
        let server_side = self.allocate_peer()?;
        let (client_inbox, client) = MemoryTransport::endpoint(self.channels.clone());
        link(&self.server_inbox, server_side, &client_inbox, SERVER_PEER)?;
        Ok(client)
    }

    /// The next server-side peer id; monotonic and never reused.
    fn allocate_peer(&mut self) -> Result<PeerId, NetError> {
        let peer = PeerId(self.next_peer);
        self.next_peer = self
            .next_peer
            .checked_add(1)
            .ok_or_else(|| NetError::Transport("the hub ran out of peer ids".into()))?;
        Ok(peer)
    }
}

impl std::fmt::Debug for MemoryHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryHub")
            .field("next_peer", &self.next_peer)
            .finish_non_exhaustive()
    }
}

/// Connects two inboxes: `a` sees the other as `a_sees_b`, `b` sees `a` as `b_sees_a`.
fn link(
    a: &Sender<Envelope>,
    a_sees_b: PeerId,
    b: &Sender<Envelope>,
    b_sees_a: PeerId,
) -> Result<(), NetError> {
    let to_b = Link {
        to: b.clone(),
        remote_id: b_sees_a,
    };
    a.send(Envelope::Connected {
        peer: a_sees_b,
        link: to_b,
    })
    .map_err(|_| NetError::Transport("the server endpoint is gone".into()))?;
    let to_a = Link {
        to: a.clone(),
        remote_id: a_sees_b,
    };
    b.send(Envelope::Connected {
        peer: b_sees_a,
        link: to_a,
    })
    .map_err(|_| NetError::Transport("the client endpoint is gone".into()))?;
    Ok(())
}
