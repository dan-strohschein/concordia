//! Splitting a join snapshot into control-channel chunks, and putting it back together.

use bytes::{Bytes, BytesMut};

use super::wire::{CHUNK_HEADER_LEN, ControlMessage};
use crate::NetError;

/// Splits `payload` into chunk messages that each fit `max_message_len`.
pub(crate) fn split(
    payload: &Bytes,
    max_message_len: usize,
) -> Result<Vec<ControlMessage>, NetError> {
    let room = max_message_len.saturating_sub(CHUNK_HEADER_LEN);
    if room == 0 {
        return Err(NetError::Invalid(format!(
            "a {max_message_len}-byte control channel can't carry snapshot chunks"
        )));
    }
    let count = payload.len().div_ceil(room).max(1);
    let total = u32::try_from(count).map_err(|_| {
        NetError::Invalid(format!("a {}-byte snapshot is too large", payload.len()))
    })?;
    Ok((0..total)
        .map(|index| chunk(payload, index, total, room))
        .collect())
}

fn chunk(payload: &Bytes, index: u32, total: u32, room: usize) -> ControlMessage {
    let start = (index as usize).saturating_mul(room).min(payload.len());
    let end = start.saturating_add(room).min(payload.len());
    ControlMessage::SnapshotChunk {
        index,
        total,
        payload: payload.slice(start..end),
    }
}

/// Collects in-order snapshot chunks, bounded by a size limit.
#[derive(Debug)]
pub(crate) struct Reassembly {
    limit: usize,
    expected: u32,
    total: u32,
    buf: BytesMut,
}

impl Reassembly {
    /// An empty reassembly accepting at most `limit` bytes.
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            expected: 0,
            total: 0,
            buf: BytesMut::new(),
        }
    }

    /// Adds a chunk; returns the whole snapshot once its last chunk arrives.
    pub(crate) fn push(
        &mut self,
        index: u32,
        total: u32,
        payload: &[u8],
    ) -> Result<Option<Bytes>, NetError> {
        self.check_order(index, total)?;
        if self.buf.len().saturating_add(payload.len()) > self.limit {
            self.reset();
            return Err(NetError::Refused(format!(
                "the join snapshot exceeds the {}-byte limit",
                self.limit
            )));
        }
        self.buf.extend_from_slice(payload);
        self.expected += 1;
        if self.expected < total {
            return Ok(None);
        }
        let whole = std::mem::take(&mut self.buf).freeze();
        self.reset();
        Ok(Some(whole))
    }

    fn check_order(&mut self, index: u32, total: u32) -> Result<(), NetError> {
        let starts = index == 0;
        let continues = self.expected > 0 && index == self.expected && total == self.total;
        if starts {
            self.reset();
            self.total = total;
            return Ok(());
        }
        if continues {
            return Ok(());
        }
        self.reset();
        Err(NetError::Refused(format!(
            "snapshot chunk {index}/{total} arrived out of order"
        )))
    }

    fn reset(&mut self) {
        self.expected = 0;
        self.total = 0;
        self.buf.clear();
    }
}
