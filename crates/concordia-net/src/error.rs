//! Transport and session errors.

use crate::{ChannelId, PeerId};

/// A networking error; each names what was wrong.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    /// The peer isn't connected.
    #[error("unknown peer {0:?}")]
    UnknownPeer(PeerId),
    /// The channel isn't configured on this transport.
    #[error("unknown channel {0:?}")]
    UnknownChannel(ChannelId),
    /// The message is larger than the channel allows.
    #[error("message of {len} bytes exceeds the {max}-byte limit of channel {channel:?}")]
    TooLarge {
        /// The channel.
        channel: ChannelId,
        /// The message length.
        len: usize,
        /// The channel's limit.
        max: usize,
    },
    /// A setting is out of range.
    #[error("invalid setting: {0}")]
    Invalid(String),
    /// The session refused something (bad token, full server, wrong build).
    #[error("refused: {0}")]
    Refused(String),
    /// A transport-level failure (sockets, TLS, QUIC).
    #[error("transport: {0}")]
    Transport(String),
}
