//! The chunked pack (M19 19.4, ADR-0400 D7): named entries over content-addressed (blake3)
//! blobs, each compressed on its own. A package lists its packs base first; later packs overlay
//! earlier ones ([`PackSet`]).

mod file;
mod loose;
mod set;

pub use file::{PACK_EXTENSION, PackFile, pack_bytes, write_pack};
pub use loose::{LOOSE_INDEX, LoosePack, write_loose};
pub use set::PackSet;

use std::collections::BTreeMap;
use std::io::{Read, Write};

use crate::error::PackageError;

/// Named entries to pack, sorted by name.
pub type Entries = BTreeMap<String, Vec<u8>>;

/// A blake3 content address.
pub type Hash = [u8; 32];

/// One read-only pack: entries by name, each checked against its hash when read.
pub trait Pack: Send + Sync {
    /// Entry `name`'s bytes, or `None` when this pack doesn't hold it.
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, PackageError>;
    /// Every entry name, sorted.
    fn names(&self) -> Vec<String>;
    /// How entry `name` is stored, or `None` when this pack doesn't hold it.
    fn stored(&self, name: &str) -> Option<StoredBlob>;
}

/// An entry's blob in a pack; entries with the same bytes share one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredBlob {
    /// Its content address.
    pub hash: Hash,
    /// Its bytes on disk (compressed, in a packed pack).
    pub bytes: u64,
}

/// Longest entry name.
const MAX_NAME: usize = 1024;

/// Checks an entry name: relative, `/`-separated, no empty or `..` segment, no NUL or `\`.
pub fn check_name(name: &str) -> Result<(), PackageError> {
    let bad = name.is_empty()
        || name.len() > MAX_NAME
        || name.starts_with('/')
        || name.contains(['\0', '\\'])
        || name
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == "..");
    match bad {
        true => Err(PackageError::BadName(name.to_owned())),
        false => Ok(()),
    }
}

/// The content address of `bytes`.
pub fn hash(bytes: &[u8]) -> Hash {
    *blake3::hash(bytes).as_bytes()
}

/// How a blob is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub(crate) enum Codec {
    /// As is (compression didn't help).
    Stored = 0,
    /// Deflate (RFC 1951) at [`LEVEL`].
    Deflate = 1,
}

/// The deflate level: fixed, so the same bytes always pack the same.
const LEVEL: u32 = 6;

/// `raw` compressed, or stored when deflate doesn't make it smaller.
pub(crate) fn compress(raw: &[u8]) -> (Codec, Vec<u8>) {
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(LEVEL));
    let packed = encoder
        .write_all(raw)
        .and_then(|()| encoder.finish())
        .ok()
        .filter(|p| p.len() < raw.len());
    match packed {
        Some(p) => (Codec::Deflate, p),
        None => (Codec::Stored, raw.to_vec()),
    }
}

/// `stored` decoded to `raw_len` bytes (`None`: it doesn't decode to that length).
pub(crate) fn decompress(codec: Codec, stored: &[u8], raw_len: usize) -> Option<Vec<u8>> {
    match codec {
        Codec::Stored => (stored.len() == raw_len).then(|| stored.to_vec()),
        Codec::Deflate => {
            let mut out = Vec::with_capacity(raw_len);
            flate2::read::DeflateDecoder::new(stored)
                .take(raw_len as u64 + 1)
                .read_to_end(&mut out)
                .ok()?;
            (out.len() == raw_len).then_some(out)
        }
    }
}

/// Lowercase hex of `hash`.
pub(crate) fn hex(hash: &Hash) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// The hash `text` spells in hex.
pub(crate) fn from_hex(text: &str) -> Option<Hash> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}
