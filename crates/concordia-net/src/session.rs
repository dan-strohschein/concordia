//! Sessions: join, tokens, reconnect, leave and the player cap (M22 22.1e).
//!
//! A [`SessionServer`] and a [`SessionClient`] sit on any [`Transport`](crate::Transport) and
//! talk over one reserved reliable-ordered control channel. Time is a caller-supplied [`Tick`]
//! passed to every `poll`, so sessions are deterministic: there is no hidden wall clock.

mod client;
mod server;
mod snapshot;
mod token;
mod wire;

pub use client::{ClientConfig, ClientEvent, SessionClient};
pub use server::{LeaveReason, ServerConfig, ServerEvent, SessionServer};
pub use token::{ServerSecret, SessionToken, TOKEN_LEN};

use crate::{ChannelId, Delivery, NetError, Transport};

/// The largest player cap a server accepts.
pub const MAX_PLAYERS: u16 = 1024;
/// The longest span in ticks any session setting accepts (keeps tick arithmetic overflow-free).
pub const MAX_TICKS: u64 = 1 << 48;
/// The longest part of a build identity, in bytes.
pub const MAX_BUILD_PART_LEN: usize = 256;

/// A point on the caller's clock (a simulation tick); it must never go backwards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tick(pub u64);

impl Tick {
    /// This tick plus `span`, saturating at `u64::MAX`.
    #[must_use]
    pub fn after(self, span: Ticks) -> Tick {
        Tick(self.0.saturating_add(span.get()))
    }
}

/// A validated span of ticks, in `1..=MAX_TICKS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticks(u64);

impl Ticks {
    /// A span of `n` ticks; errors on zero or more than [`MAX_TICKS`].
    pub fn new(n: u64) -> Result<Self, NetError> {
        if n == 0 || n > MAX_TICKS {
            return Err(NetError::Invalid(format!(
                "a tick span must be in 1..={MAX_TICKS}, got {n}"
            )));
        }
        Ok(Self(n))
    }

    /// The span in ticks.
    #[must_use]
    pub fn get(self) -> u64 {
        self.0
    }
}

/// A player's number (its slot on the server), stable across reconnects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayerId(pub u16);

/// A validated player cap, in `1..=MAX_PLAYERS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayerCap(u16);

impl PlayerCap {
    /// A cap of `n` players; errors outside `1..=MAX_PLAYERS`.
    pub fn new(n: u16) -> Result<Self, NetError> {
        if n == 0 || n > MAX_PLAYERS {
            return Err(NetError::Invalid(format!(
                "the player cap must be in 1..={MAX_PLAYERS}, got {n}"
            )));
        }
        Ok(Self(n))
    }

    /// The cap.
    #[must_use]
    pub fn get(self) -> u16 {
        self.0
    }
}

/// What a peer must match to join (engine, protocol, content), from the wire crate's handshake.
pub use concordia_net_wire::BuildIdentity;

/// Checks that `channel` exists on `transport` and is reliable-ordered.
fn check_control_channel<T: Transport>(transport: &T, channel: ChannelId) -> Result<(), NetError> {
    match transport.delivery(channel) {
        Some(Delivery::ReliableOrdered) => Ok(()),
        Some(Delivery::Unreliable) => Err(NetError::Invalid(format!(
            "the session control channel {channel:?} must be reliable-ordered"
        ))),
        None => Err(NetError::UnknownChannel(channel)),
    }
}

/// The control channel's message limit, which must fit the largest fixed control message.
fn control_max_len<T: Transport>(transport: &T, channel: ChannelId) -> Result<usize, NetError> {
    let max = transport
        .max_message_len(channel)
        .ok_or(NetError::UnknownChannel(channel))?;
    if max < wire::MIN_CONTROL_LEN {
        return Err(NetError::Invalid(format!(
            "the control channel {channel:?} allows {max} bytes; sessions need at least {}",
            wire::MIN_CONTROL_LEN
        )));
    }
    Ok(max)
}
