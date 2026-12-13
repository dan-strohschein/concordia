//! The channel table every transport is built with: each channel's delivery and size limits.

use std::collections::BTreeMap;

use crate::{ChannelId, Delivery, NetError};

/// The largest unreliable message any transport accepts: one QUIC datagram at the 1200-byte
/// minimum path MTU (RFC 9000 §14) after headers, the AEAD tag and our one-byte channel id.
pub const MAX_UNRELIABLE_LEN: usize = 1149;
/// The default cap on one reliable message.
pub const DEFAULT_MAX_RELIABLE_LEN: usize = 1 << 20;
/// The largest reliable-message cap a table accepts.
pub const MAX_RELIABLE_LEN: usize = 64 << 20;

/// Channels with their delivery modes and per-mode message caps; validated on build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelTable {
    channels: BTreeMap<ChannelId, Delivery>,
    max_reliable_len: usize,
    max_unreliable_len: usize,
}

impl ChannelTable {
    /// Builds a table from `(channel, delivery)` pairs; errors on none or a duplicate channel.
    pub fn new(
        channels: impl IntoIterator<Item = (ChannelId, Delivery)>,
    ) -> Result<Self, NetError> {
        let mut map = BTreeMap::new();
        for (id, delivery) in channels {
            if map.insert(id, delivery).is_some() {
                return Err(NetError::Invalid(format!(
                    "channel {id:?} is configured twice"
                )));
            }
        }
        if map.is_empty() {
            return Err(NetError::Invalid(
                "a transport needs at least one channel".into(),
            ));
        }
        Ok(Self {
            channels: map,
            max_reliable_len: DEFAULT_MAX_RELIABLE_LEN,
            max_unreliable_len: MAX_UNRELIABLE_LEN,
        })
    }

    /// Sets the reliable-message cap, in `1..=MAX_RELIABLE_LEN` bytes.
    pub fn with_max_reliable_len(mut self, len: usize) -> Result<Self, NetError> {
        check_range("max reliable message length", len, MAX_RELIABLE_LEN)?;
        self.max_reliable_len = len;
        Ok(self)
    }

    /// Sets the unreliable-message cap, in `1..=MAX_UNRELIABLE_LEN` bytes.
    pub fn with_max_unreliable_len(mut self, len: usize) -> Result<Self, NetError> {
        check_range("max unreliable message length", len, MAX_UNRELIABLE_LEN)?;
        self.max_unreliable_len = len;
        Ok(self)
    }

    /// The delivery mode of `channel`, if configured.
    pub fn delivery(&self, channel: ChannelId) -> Option<Delivery> {
        self.channels.get(&channel).copied()
    }

    /// The largest message `channel` accepts, if configured.
    pub fn max_message_len(&self, channel: ChannelId) -> Option<usize> {
        self.delivery(channel).map(|d| self.max_len_of(d))
    }

    /// The cap for a delivery mode.
    pub fn max_len_of(&self, delivery: Delivery) -> usize {
        match delivery {
            Delivery::ReliableOrdered => self.max_reliable_len,
            Delivery::Unreliable => self.max_unreliable_len,
        }
    }

    /// Checks that `channel` exists and accepts `len` bytes; returns its delivery mode.
    pub fn check(&self, channel: ChannelId, len: usize) -> Result<Delivery, NetError> {
        let delivery = self
            .delivery(channel)
            .ok_or(NetError::UnknownChannel(channel))?;
        let max = self.max_len_of(delivery);
        if len > max {
            return Err(NetError::TooLarge { channel, len, max });
        }
        Ok(delivery)
    }

    /// The configured channels in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ChannelId, Delivery)> + '_ {
        self.channels.iter().map(|(id, d)| (*id, *d))
    }

    /// How many channels are reliable ordered.
    pub fn reliable_count(&self) -> usize {
        self.channels
            .values()
            .filter(|d| **d == Delivery::ReliableOrdered)
            .count()
    }
}

/// Errors unless `1 <= value <= max`.
fn check_range(what: &str, value: usize, max: usize) -> Result<(), NetError> {
    if value == 0 || value > max {
        return Err(NetError::Invalid(format!(
            "{what} must be in 1..={max}, got {value}"
        )));
    }
    Ok(())
}

/// The longest disconnect reason a transport sends, in bytes (it rides in one close frame).
pub const MAX_REASON_LEN: usize = 256;

/// Errors if a disconnect reason is too long to send.
pub(crate) fn check_reason(reason: &str) -> Result<(), NetError> {
    if reason.len() > MAX_REASON_LEN {
        return Err(NetError::Invalid(format!(
            "a disconnect reason must be at most {MAX_REASON_LEN} bytes, got {}",
            reason.len()
        )));
    }
    Ok(())
}
