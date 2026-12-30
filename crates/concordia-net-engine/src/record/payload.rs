//! The recorded form of a tick's network inputs: a JSON array, one object per input, with RPC
//! arguments as lowercase hex (`[{"joined":{"player":1}},{"rpc":{"player":1,"rpc":"Fire",
//! "target":7,"args":"0a0b","reliable":true}}]`). JSON so replay files stay readable and diffable.

use bytes::Bytes;
use concordia_net::session::PlayerId;
use concordia_replication::NetId;
use concordia_terra::{Moment, Seen};
use serde::{Deserialize, Serialize};

use super::NetInput;
use crate::NetEngineError;
use crate::rpc::RpcCall;

/// One input as stored.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Stored {
    Joined {
        player: u16,
    },
    Left {
        player: u16,
    },
    Rpc {
        player: u16,
        rpc: String,
        target: u32,
        args: String,
        reliable: bool,
    },
    Viewed {
        player: u16,
        /// In 1/256 ticks.
        at: u64,
        newest: u64,
    },
    Predicted {
        player: u16,
        tick: u64,
        rpc: String,
        target: u32,
        args: String,
        reliable: bool,
    },
}

/// Encodes a tick's inputs.
pub(super) fn encode(inputs: &[NetInput]) -> Result<String, NetEngineError> {
    let stored: Vec<Stored> = inputs.iter().map(to_stored).collect();
    serde_json::to_string(&stored)
        .map_err(|e| NetEngineError::World(format!("network inputs don't encode: {e}")))
}

/// Decodes the inputs recorded for `tick`; errors name the tick.
pub(super) fn decode(text: &str, tick: u64) -> Result<Vec<NetInput>, NetEngineError> {
    let stored: Vec<Stored> = serde_json::from_str(text).map_err(|e| {
        NetEngineError::World(format!("the network inputs recorded for tick {tick}: {e}"))
    })?;
    stored
        .into_iter()
        .map(from_stored)
        .collect::<Result<_, String>>()
        .map_err(|e| {
            NetEngineError::World(format!("the network inputs recorded for tick {tick}: {e}"))
        })
}

fn to_stored(input: &NetInput) -> Stored {
    match input {
        NetInput::Joined { player } => Stored::Joined { player: player.0 },
        NetInput::Left { player } => Stored::Left { player: player.0 },
        NetInput::Rpc { player, call } => Stored::Rpc {
            player: player.0,
            rpc: call.rpc.clone(),
            target: call.target.0,
            args: to_hex(&call.args),
            reliable: call.reliable,
        },
        NetInput::Viewed { player, seen } => Stored::Viewed {
            player: player.0,
            at: seen.at.0,
            newest: seen.newest,
        },
        NetInput::Predicted { player, tick, call } => Stored::Predicted {
            player: player.0,
            tick: *tick,
            rpc: call.rpc.clone(),
            target: call.target.0,
            args: to_hex(&call.args),
            reliable: call.reliable,
        },
    }
}

fn from_stored(stored: Stored) -> Result<NetInput, String> {
    Ok(match stored {
        Stored::Joined { player } => NetInput::Joined {
            player: PlayerId(player),
        },
        Stored::Left { player } => NetInput::Left {
            player: PlayerId(player),
        },
        Stored::Viewed { player, at, newest } => NetInput::Viewed {
            player: PlayerId(player),
            seen: Seen {
                at: Moment(at),
                newest,
            },
        },
        Stored::Rpc {
            player,
            rpc,
            target,
            args,
            reliable,
        } => NetInput::Rpc {
            player: PlayerId(player),
            call: stored_call(rpc, target, &args, reliable)?,
        },
        Stored::Predicted {
            player,
            tick,
            rpc,
            target,
            args,
            reliable,
        } => NetInput::Predicted {
            player: PlayerId(player),
            tick,
            call: stored_call(rpc, target, &args, reliable)?,
        },
    })
}

fn stored_call(rpc: String, target: u32, args: &str, reliable: bool) -> Result<RpcCall, String> {
    if rpc.is_empty() {
        return Err("an RPC has an empty type name".into());
    }
    Ok(RpcCall {
        rpc,
        target: NetId(target),
        args: Bytes::from(from_hex(args)?),
        reliable,
    })
}

/// Lowercase hex.
fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(DIGITS[usize::from(b >> 4)] as char);
        out.push(DIGITS[usize::from(b & 0x0f)] as char);
    }
    out
}

/// Parses hex (either case); errors on an odd length or a non-hex digit.
fn from_hex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) {
        return Err(format!(
            "RPC args {text:?} have an odd number of hex digits"
        ));
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| Ok((nibble(pair[0], text)? << 4) | nibble(pair[1], text)?))
        .collect()
}

fn nibble(digit: u8, text: &str) -> Result<u8, String> {
    (digit as char)
        .to_digit(16)
        .map(|d| d as u8)
        .ok_or_else(|| format!("RPC args {text:?} are not hex"))
}
