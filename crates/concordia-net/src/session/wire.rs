//! The control-channel format: `[version u8][tag u8][fields]`, little-endian, length-checked.
//!
//! Strings are a `u16` byte length then UTF-8. Decoding rejects unknown versions and tags,
//! short input, over-long fields and trailing bytes; it never panics.

use bytes::Bytes;

use super::token::{SessionToken, TOKEN_LEN};
use super::{BuildIdentity, MAX_BUILD_PART_LEN, PlayerId, Tick};

/// The control format version this build speaks.
pub(crate) const VERSION: u8 = 1;
/// The longest refusal reason sent, in bytes; longer reasons are cut at a character boundary.
pub(crate) const MAX_REASON_LEN: usize = 512;
/// A snapshot chunk's bytes before its payload.
pub(crate) const CHUNK_HEADER_LEN: usize = 2 + 4 + 4 + 4;
/// The smallest control-channel limit sessions work with (fits the largest fixed message).
pub(crate) const MIN_CONTROL_LEN: usize = 1024;

const TAG_HELLO: u8 = 1;
const TAG_WELCOME: u8 = 2;
const TAG_REFUSED: u8 = 3;
const TAG_LEAVE: u8 = 4;
const TAG_SNAPSHOT_CHUNK: u8 = 5;
const TAG_TOKEN_REFRESH: u8 = 6;

/// One control message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ControlMessage {
    /// Client to server: join (or rejoin with a token).
    Hello {
        build: BuildIdentity,
        token: Option<SessionToken>,
    },
    /// Server to client: joined as `player`.
    Welcome {
        player: PlayerId,
        token: SessionToken,
        server_tick: Tick,
    },
    /// Server to client: the join was refused.
    Refused { reason: String },
    /// Client to server: leaving for good.
    Leave,
    /// Server to client: one piece of the join snapshot.
    SnapshotChunk {
        index: u32,
        total: u32,
        payload: Bytes,
    },
    /// Server to client: a replacement token (the old one is now invalid).
    TokenRefresh { token: SessionToken },
}

/// Why a control message couldn't be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DecodeError {
    /// The version byte isn't one this build speaks.
    Version(u8),
    /// Anything else malformed, with what.
    Malformed(&'static str),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Version(v) => write!(
                f,
                "unsupported session protocol version {v} (this build speaks {VERSION})"
            ),
            Self::Malformed(what) => write!(f, "malformed session message: {what}"),
        }
    }
}

impl ControlMessage {
    /// Encodes the message.
    pub(crate) fn encode(&self) -> Bytes {
        let mut out = vec![VERSION];
        match self {
            Self::Hello { build, token } => encode_hello(&mut out, build, token.as_ref()),
            Self::Welcome {
                player,
                token,
                server_tick,
            } => {
                out.push(TAG_WELCOME);
                out.extend_from_slice(&player.0.to_le_bytes());
                out.extend_from_slice(&token.to_bytes());
                out.extend_from_slice(&server_tick.0.to_le_bytes());
            }
            Self::Refused { reason } => {
                out.push(TAG_REFUSED);
                put_str(&mut out, truncate(reason, MAX_REASON_LEN));
            }
            Self::Leave => out.push(TAG_LEAVE),
            Self::SnapshotChunk {
                index,
                total,
                payload,
            } => encode_chunk(&mut out, *index, *total, payload),
            Self::TokenRefresh { token } => {
                out.push(TAG_TOKEN_REFRESH);
                out.extend_from_slice(&token.to_bytes());
            }
        }
        Bytes::from(out)
    }

    /// Decodes a message; never panics.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        let mut r = Reader(bytes);
        let version = r.u8()?;
        if version != VERSION {
            return Err(DecodeError::Version(version));
        }
        let msg = match r.u8()? {
            TAG_HELLO => decode_hello(&mut r)?,
            TAG_WELCOME => decode_welcome(&mut r)?,
            TAG_REFUSED => Self::Refused {
                reason: r.str(MAX_REASON_LEN)?,
            },
            TAG_LEAVE => Self::Leave,
            TAG_SNAPSHOT_CHUNK => decode_chunk(&mut r)?,
            TAG_TOKEN_REFRESH => Self::TokenRefresh { token: r.token()? },
            _ => return Err(DecodeError::Malformed("unknown message tag")),
        };
        r.finish()?;
        Ok(msg)
    }
}

fn encode_hello(out: &mut Vec<u8>, build: &BuildIdentity, token: Option<&SessionToken>) {
    out.push(TAG_HELLO);
    put_str(out, &build.engine);
    out.extend_from_slice(&build.protocol.to_le_bytes());
    put_str(out, &build.content);
    match token {
        Some(token) => {
            out.push(1);
            out.extend_from_slice(&token.to_bytes());
        }
        None => out.push(0),
    }
}

fn encode_chunk(out: &mut Vec<u8>, index: u32, total: u32, payload: &[u8]) {
    debug_assert!(u32::try_from(payload.len()).is_ok());
    out.push(TAG_SNAPSHOT_CHUNK);
    out.extend_from_slice(&index.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    let len = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(payload);
}

fn decode_hello(r: &mut Reader<'_>) -> Result<ControlMessage, DecodeError> {
    let engine = r.str(MAX_BUILD_PART_LEN)?;
    let protocol = r.u32()?;
    let content = r.str(MAX_BUILD_PART_LEN)?;
    let build = BuildIdentity {
        engine,
        protocol,
        content,
    };
    build
        .validate()
        .map_err(|_| DecodeError::Malformed("invalid build identity"))?;
    let token = match r.u8()? {
        0 => None,
        1 => Some(r.token()?),
        _ => return Err(DecodeError::Malformed("bad token flag")),
    };
    Ok(ControlMessage::Hello { build, token })
}

fn decode_welcome(r: &mut Reader<'_>) -> Result<ControlMessage, DecodeError> {
    let player = PlayerId(r.u16()?);
    let token = r.token()?;
    let server_tick = Tick(r.u64()?);
    if token.player() != player {
        return Err(DecodeError::Malformed("welcome token names another player"));
    }
    Ok(ControlMessage::Welcome {
        player,
        token,
        server_tick,
    })
}

fn decode_chunk(r: &mut Reader<'_>) -> Result<ControlMessage, DecodeError> {
    let index = r.u32()?;
    let total = r.u32()?;
    if total == 0 || index >= total {
        return Err(DecodeError::Malformed("snapshot chunk index out of range"));
    }
    let len =
        usize::try_from(r.u32()?).map_err(|_| DecodeError::Malformed("snapshot chunk too long"))?;
    let payload = Bytes::copy_from_slice(r.take(len)?);
    Ok(ControlMessage::SnapshotChunk {
        index,
        total,
        payload,
    })
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    debug_assert!(s.len() <= usize::from(u16::MAX));
    let len = u16::try_from(s.len()).unwrap_or(u16::MAX);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&s.as_bytes()[..usize::from(len)]);
}

/// The longest prefix of `s` within `max` bytes that ends on a character boundary.
fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// A bounds-checked cursor over a message.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        if self.0.len() < n {
            return Err(DecodeError::Malformed("message too short"));
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, DecodeError> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, DecodeError> {
        self.array().map(u64::from_le_bytes)
    }

    fn str(&mut self, max: usize) -> Result<String, DecodeError> {
        let len = usize::from(self.u16()?);
        if len > max {
            return Err(DecodeError::Malformed("string too long"));
        }
        let raw = self.take(len)?;
        String::from_utf8(raw.to_vec()).map_err(|_| DecodeError::Malformed("string not UTF-8"))
    }

    fn token(&mut self) -> Result<SessionToken, DecodeError> {
        SessionToken::from_bytes(self.take(TOKEN_LEN)?)
            .map_err(|_| DecodeError::Malformed("bad token"))
    }

    fn finish(&self) -> Result<(), DecodeError> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(DecodeError::Malformed("trailing bytes"))
        }
    }
}
