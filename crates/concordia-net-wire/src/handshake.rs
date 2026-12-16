//! The version handshake: peers must run the same build.
//!
//! A Hello is the magic `CNH1`, the engine version (varint length + UTF-8), the protocol
//! version (varint) and the content hash (32 raw bytes). Both sides compare identities with
//! [`check`]; a mismatch is refused with the parts that differ.

use std::collections::BTreeMap;

use crate::{BitReader, BitWriter, WireError};

/// The bytes every Hello starts with.
pub const HELLO_MAGIC: [u8; 4] = *b"CNH1";

/// The longest engine version string accepted.
pub const MAX_ENGINE_LEN: usize = 128;

/// Bytes in a BLAKE3 hash.
const HASH_BYTES: usize = 32;

/// What a peer runs: the engine version, a protocol version and a hash of the game's code and
/// content (from the replay build identity's module fingerprints, ADR-0072).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildIdentity {
    /// Engine version.
    pub engine: String,
    /// The network protocol version.
    pub protocol: u32,
    /// BLAKE3 of the game's code and content fingerprints, hex.
    pub content: String,
}

impl BuildIdentity {
    /// An identity whose content hash covers `fingerprints` (name, hash) in any order.
    pub fn new<N: AsRef<str>, H: AsRef<str>>(
        engine: impl Into<String>,
        protocol: u32,
        fingerprints: &[(N, H)],
    ) -> Result<Self, WireError> {
        let identity = Self {
            engine: engine.into(),
            protocol,
            content: content_hash(fingerprints)?,
        };
        identity.validate()?;
        Ok(identity)
    }

    /// Checks the engine version (1..=128 bytes) and that `content` is 64 lowercase hex digits.
    pub fn validate(&self) -> Result<(), WireError> {
        check_engine(&self.engine)?;
        content_bytes(&self.content).map(|_| ())
    }
}

/// BLAKE3 over the fingerprints sorted by name; each string is length-prefixed.
fn content_hash<N: AsRef<str>, H: AsRef<str>>(
    fingerprints: &[(N, H)],
) -> Result<String, WireError> {
    let mut sorted = BTreeMap::new();
    for (name, hash) in fingerprints {
        let (name, hash) = (name.as_ref(), hash.as_ref());
        if sorted.insert(name, hash).is_some() {
            return Err(WireError::Invalid(format!(
                "fingerprint {name:?} appears more than once"
            )));
        }
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(sorted.len() as u64).to_le_bytes());
    for (name, hash) in sorted {
        hash_str(&mut hasher, name);
        hash_str(&mut hasher, hash);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn hash_str(hasher: &mut blake3::Hasher, s: &str) {
    hasher.update(&(s.len() as u64).to_le_bytes());
    hasher.update(s.as_bytes());
}

fn check_engine(engine: &str) -> Result<(), WireError> {
    if engine.is_empty() || engine.len() > MAX_ENGINE_LEN {
        return Err(WireError::Invalid(format!(
            "an engine version must be 1 to {MAX_ENGINE_LEN} bytes, got {}",
            engine.len()
        )));
    }
    Ok(())
}

fn content_bytes(content: &str) -> Result<[u8; HASH_BYTES], WireError> {
    let bad = || {
        WireError::Invalid(format!(
            "content hash {content:?} is not 64 lowercase hex digits"
        ))
    };
    if content.len() != HASH_BYTES * 2 {
        return Err(bad());
    }
    let mut out = [0u8; HASH_BYTES];
    for (byte, pair) in out.iter_mut().zip(content.as_bytes().as_chunks::<2>().0) {
        *byte = (hex_digit(pair[0]).ok_or_else(bad)? << 4) | hex_digit(pair[1]).ok_or_else(bad)?;
    }
    Ok(out)
}

fn hex_digit(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Encodes a Hello carrying `identity`.
pub fn encode_hello(identity: &BuildIdentity) -> Result<Vec<u8>, WireError> {
    identity.validate()?;
    let mut w = BitWriter::new();
    w.write_bytes(&HELLO_MAGIC);
    w.write_varint(identity.engine.len() as u64);
    w.write_bytes(identity.engine.as_bytes());
    w.write_varint(u64::from(identity.protocol));
    w.write_bytes(&content_bytes(&identity.content)?);
    Ok(w.finish())
}

/// Decodes a Hello; refuses a wrong magic, bad fields or trailing bytes.
pub fn decode_hello(bytes: &[u8]) -> Result<BuildIdentity, WireError> {
    let mut r = BitReader::new(bytes);
    if r.read_bytes(HELLO_MAGIC.len())? != HELLO_MAGIC {
        return Err(WireError::Invalid("not a Hello: wrong magic".into()));
    }
    let identity = BuildIdentity {
        engine: read_engine(&mut r)?,
        protocol: read_protocol(&mut r)?,
        content: to_hex(&r.read_bytes(HASH_BYTES)?),
    };
    if r.remaining_bits() != 0 {
        return Err(WireError::Invalid(format!(
            "{} unexpected bytes after the Hello",
            r.remaining_bits() / 8
        )));
    }
    Ok(identity)
}

fn read_engine(r: &mut BitReader<'_>) -> Result<String, WireError> {
    let len = usize::try_from(r.read_varint()?).unwrap_or(usize::MAX);
    if len == 0 || len > MAX_ENGINE_LEN {
        return Err(WireError::Invalid(format!(
            "an engine version must be 1 to {MAX_ENGINE_LEN} bytes, got {len}"
        )));
    }
    String::from_utf8(r.read_bytes(len)?)
        .map_err(|_| WireError::Invalid("the engine version is not UTF-8".into()))
}

fn read_protocol(r: &mut BitReader<'_>) -> Result<u32, WireError> {
    let v = r.read_varint()?;
    u32::try_from(v).map_err(|_| WireError::Invalid(format!("protocol version {v} is over u32")))
}

/// Refuses `theirs` unless it matches `ours`, naming every part that differs.
pub fn check(ours: &BuildIdentity, theirs: &BuildIdentity) -> Result<(), WireError> {
    let mut parts = Vec::new();
    if ours.engine != theirs.engine {
        parts.push(format!(
            "engine differs (ours {:?}, theirs {:?})",
            ours.engine, theirs.engine
        ));
    }
    if ours.protocol != theirs.protocol {
        parts.push(format!(
            "protocol differs (ours {}, theirs {})",
            ours.protocol, theirs.protocol
        ));
    }
    if ours.content != theirs.content {
        parts.push(format!(
            "content differs: code or content was changed (ours {}, theirs {})",
            short(&ours.content),
            short(&theirs.content)
        ));
    }
    if parts.is_empty() {
        return Ok(());
    }
    Err(WireError::BuildMismatch(parts.join("; ")))
}

fn short(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}
