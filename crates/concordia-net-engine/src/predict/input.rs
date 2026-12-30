//! The INPUTS message: every client tick the server hasn't processed yet, with the predicted RPCs
//! raised on it. Each message repeats the earlier ones, so losing one loses nothing.
//!
//! A version byte, the newest tick (varint), the number of ticks (varint), then for each tick,
//! oldest first and without gaps, its number of calls (varint) and each call's length (varint) and
//! bytes ([`encode_call`]).

use bytes::Bytes;
use concordia_net_wire::{BitReader, BitWriter, WireError};

use crate::NetEngineError;
use crate::rpc::{RpcCall, decode_call, encode_call};

/// The INPUTS format this build writes and reads.
pub const INPUTS_VERSION: u8 = 1;
/// The most ticks one message carries, and so the most a client keeps unprocessed.
pub const MAX_INPUT_TICKS: usize = 256;
/// The most bytes a message spends besides its ticks.
const OVERHEAD: usize = 1 + 10 + 2;

/// A run of client ticks and their predicted RPCs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InputFrame {
    /// The newest tick.
    pub newest: u64,
    /// Each tick's calls, oldest tick first; the last is `newest`'s.
    pub ticks: Vec<Vec<RpcCall>>,
}

impl InputFrame {
    /// Each tick with its calls, oldest first.
    pub fn into_ticks(self) -> impl Iterator<Item = (u64, Vec<RpcCall>)> {
        let before = (self.ticks.len() as u64).saturating_sub(1);
        let first = self.newest.saturating_sub(before);
        (first..=self.newest).zip(self.ticks)
    }
}

/// Encodes the newest of `frame`'s ticks that fit in `max` bytes; errors when not even the newest
/// does, or a call doesn't encode.
pub fn encode_inputs(frame: &InputFrame, max: usize) -> Result<Bytes, NetEngineError> {
    let mut room = max.saturating_sub(OVERHEAD);
    let mut kept = Vec::new();
    for calls in frame.ticks.iter().rev().take(MAX_INPUT_TICKS) {
        let bytes = tick_bytes(calls)?;
        if bytes.len() > room {
            break;
        }
        room -= bytes.len();
        kept.push(bytes);
    }
    if kept.is_empty() {
        return Err(invalid(format!(
            "the inputs of tick {} don't fit in {max} bytes",
            frame.newest
        )));
    }
    let mut w = BitWriter::new();
    w.write_bytes(&[INPUTS_VERSION]);
    w.write_varint(frame.newest);
    w.write_varint(kept.len() as u64);
    kept.iter().rev().for_each(|bytes| w.write_bytes(bytes));
    Ok(Bytes::from(w.finish()))
}

/// The bytes one tick's calls take in a message.
pub(super) fn tick_bytes(calls: &[RpcCall]) -> Result<Vec<u8>, NetEngineError> {
    let mut w = BitWriter::new();
    w.write_varint(calls.len() as u64);
    for call in calls {
        let bytes = encode_call(call)?;
        w.write_varint(bytes.len() as u64);
        w.write_bytes(&bytes);
    }
    Ok(w.finish())
}

/// True if a tick with `calls` alone fits in a message of `max` bytes.
pub(super) fn fits(calls: &[RpcCall], max: usize) -> Result<bool, NetEngineError> {
    Ok(tick_bytes(calls)?.len() + OVERHEAD <= max)
}

/// Decodes a message; errors on a wrong version, a run that is empty, too long or starts before
/// tick 0, a malformed call, or trailing bytes.
pub fn decode_inputs(bytes: &[u8]) -> Result<InputFrame, NetEngineError> {
    let mut r = BitReader::new(bytes);
    let version = r.read_bytes(1)?[0];
    if version != INPUTS_VERSION {
        return Err(invalid(format!(
            "inputs version {version} is not {INPUTS_VERSION}"
        )));
    }
    let newest = r.read_varint()?;
    let count = r.read_varint()?;
    if count == 0 || count > MAX_INPUT_TICKS as u64 || count - 1 > newest {
        return Err(invalid(format!(
            "{count} input ticks up to tick {newest}: expected 1 to {MAX_INPUT_TICKS}, from tick 0"
        )));
    }
    let ticks = (0..count)
        .map(|_| read_tick(&mut r))
        .collect::<Result<_, _>>()?;
    match r.remaining_bits() {
        0 => Ok(InputFrame { newest, ticks }),
        left => Err(invalid(format!(
            "{} unexpected bytes after the inputs",
            left / 8
        ))),
    }
}

fn read_tick(r: &mut BitReader<'_>) -> Result<Vec<RpcCall>, NetEngineError> {
    let calls = r.read_varint()?;
    // Every call takes at least a byte, so a forged count stops at the end of the message.
    (0..calls)
        .map(|_| {
            let len = usize::try_from(r.read_varint()?).unwrap_or(usize::MAX);
            decode_call(&r.read_bytes(len)?)
        })
        .collect()
}

fn invalid(why: String) -> NetEngineError {
    NetEngineError::Wire(WireError::Invalid(why))
}
