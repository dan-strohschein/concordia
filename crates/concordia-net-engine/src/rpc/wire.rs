//! The `RpcCall` wire format: a version byte, a flags byte (bit 0: reliable), the type name
//! (varint length, UTF-8), the target `NetId` (varint) and the arguments (varint length, the
//! signal's canonical `concordia-reflect` wire bytes). Decoding checks every length and bit.

use bytes::Bytes;
use concordia_net_wire::{BitReader, BitWriter, WireError};
use concordia_replication::NetId;

use super::RpcCall;
use crate::NetEngineError;

/// The format version this build writes and reads.
pub const RPC_WIRE_VERSION: u8 = 1;
/// The longest type name a call may carry, in bytes.
pub const MAX_RPC_NAME: usize = 256;
/// The largest arguments a call may carry, in bytes.
pub const MAX_RPC_ARGS: usize = 64 * 1024;

const RELIABLE: u8 = 1;

/// Encodes a call for the wire; refuses an empty or over-long name or over-large arguments.
pub fn encode_call(call: &RpcCall) -> Result<Bytes, NetEngineError> {
    check_name_len(call.rpc.len())?;
    check_args_len(call.args.len())?;
    let mut w = BitWriter::new();
    w.write_bytes(&[RPC_WIRE_VERSION, if call.reliable { RELIABLE } else { 0 }]);
    w.write_varint(call.rpc.len() as u64);
    w.write_bytes(call.rpc.as_bytes());
    w.write_varint(u64::from(call.target.0));
    w.write_varint(call.args.len() as u64);
    w.write_bytes(&call.args);
    Ok(Bytes::from(w.finish()))
}

/// Decodes a call; errors on a wrong version, unknown flags, bad lengths or trailing bytes.
pub fn decode_call(bytes: &[u8]) -> Result<RpcCall, NetEngineError> {
    let mut r = BitReader::new(bytes);
    let version = read_u8(&mut r)?;
    if version != RPC_WIRE_VERSION {
        return Err(invalid(format!(
            "rpc wire version {version} is not {RPC_WIRE_VERSION}"
        )));
    }
    let flags = read_u8(&mut r)?;
    if flags & !RELIABLE != 0 {
        return Err(invalid(format!("unknown rpc flags {flags:#04x}")));
    }
    let call = RpcCall {
        rpc: read_name(&mut r)?,
        target: read_target(&mut r)?,
        args: read_args(&mut r)?,
        reliable: flags & RELIABLE != 0,
    };
    if r.remaining_bits() != 0 {
        return Err(invalid(format!(
            "{} unexpected bytes after the rpc call",
            r.remaining_bits() / 8
        )));
    }
    Ok(call)
}

fn invalid(why: String) -> NetEngineError {
    NetEngineError::Wire(WireError::Invalid(why))
}

fn read_u8(r: &mut BitReader<'_>) -> Result<u8, NetEngineError> {
    Ok(r.read_bytes(1)?[0])
}

fn read_len(r: &mut BitReader<'_>) -> Result<usize, NetEngineError> {
    Ok(usize::try_from(r.read_varint()?).unwrap_or(usize::MAX))
}

fn check_name_len(len: usize) -> Result<(), NetEngineError> {
    if (1..=MAX_RPC_NAME).contains(&len) {
        Ok(())
    } else {
        Err(invalid(format!(
            "an rpc name must be 1 to {MAX_RPC_NAME} bytes, got {len}"
        )))
    }
}

fn check_args_len(len: usize) -> Result<(), NetEngineError> {
    if len <= MAX_RPC_ARGS {
        Ok(())
    } else {
        Err(invalid(format!(
            "rpc arguments must be at most {MAX_RPC_ARGS} bytes, got {len}"
        )))
    }
}

fn read_name(r: &mut BitReader<'_>) -> Result<String, NetEngineError> {
    let len = read_len(r)?;
    check_name_len(len)?;
    String::from_utf8(r.read_bytes(len)?).map_err(|_| invalid("the rpc name is not UTF-8".into()))
}

fn read_target(r: &mut BitReader<'_>) -> Result<NetId, NetEngineError> {
    let v = r.read_varint()?;
    u32::try_from(v)
        .map(NetId)
        .map_err(|_| invalid(format!("rpc target {v} is over u32")))
}

fn read_args(r: &mut BitReader<'_>) -> Result<Bytes, NetEngineError> {
    let len = read_len(r)?;
    check_args_len(len)?;
    Ok(Bytes::from(r.read_bytes(len)?))
}
