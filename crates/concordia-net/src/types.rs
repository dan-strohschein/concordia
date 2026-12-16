//! The types every transport shares.

use bytes::Bytes;

/// One connected peer, unique for the life of a transport (never reused).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PeerId(pub u64);

/// A logical channel; each has one [`Delivery`] mode, fixed when the transport is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelId(pub u8);

/// How a channel delivers messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Delivery {
    /// Every message arrives once, in send order (a QUIC stream).
    ReliableOrdered,
    /// A message may be lost, but never arrives corrupted or twice (QUIC datagrams).
    Unreliable,
}

/// Why a peer went away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    /// This side closed it.
    Local,
    /// The other side closed it, with its reason text.
    Remote(String),
    /// Nothing arrived within the timeout.
    TimedOut,
    /// The connection failed (handshake, certificate, transport error).
    Failed(String),
}

/// Something that happened since the last [`Transport::poll`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportEvent {
    /// A peer connected.
    Connected {
        /// The new peer.
        peer: PeerId,
    },
    /// A peer disconnected.
    Disconnected {
        /// The peer that left.
        peer: PeerId,
        /// Why.
        reason: DisconnectReason,
    },
    /// A message arrived.
    Message {
        /// Who sent it.
        peer: PeerId,
        /// Its channel.
        channel: ChannelId,
        /// Its bytes, exactly as sent.
        bytes: Bytes,
    },
}

/// A message transport polled once per simulation tick; it never blocks.
pub trait Transport: Send {
    /// Queues `bytes` for `peer` on `channel`. Errors on an unknown peer or channel, or a
    /// message larger than the channel allows.
    fn send(
        &mut self,
        peer: PeerId,
        channel: ChannelId,
        bytes: Bytes,
    ) -> Result<(), crate::NetError>;
    /// Returns the events since the last poll, in the order they happened.
    fn poll(&mut self) -> Vec<TransportEvent>;
    /// Closes the connection to `peer` with a reason the other side sees.
    fn disconnect(&mut self, peer: PeerId, reason: &str) -> Result<(), crate::NetError>;
    /// The delivery mode of `channel`, or `None` if it isn't configured.
    fn delivery(&self, channel: ChannelId) -> Option<Delivery>;
    /// The largest message `channel` accepts, in bytes.
    fn max_message_len(&self, channel: ChannelId) -> Option<usize>;
}

/// A boxed transport is a transport, so sessions can run over `Box<dyn Transport>`.
impl<T: Transport + ?Sized> Transport for Box<T> {
    fn send(
        &mut self,
        peer: PeerId,
        channel: ChannelId,
        bytes: Bytes,
    ) -> Result<(), crate::NetError> {
        (**self).send(peer, channel, bytes)
    }

    fn poll(&mut self) -> Vec<TransportEvent> {
        (**self).poll()
    }

    fn disconnect(&mut self, peer: PeerId, reason: &str) -> Result<(), crate::NetError> {
        (**self).disconnect(peer, reason)
    }

    fn delivery(&self, channel: ChannelId) -> Option<Delivery> {
        (**self).delivery(channel)
    }

    fn max_message_len(&self, channel: ChannelId) -> Option<usize> {
        (**self).max_message_len(channel)
    }
}
