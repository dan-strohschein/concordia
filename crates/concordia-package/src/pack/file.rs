//! The packed form: one file, memory-mapped when read.
//!
//! Layout: [`MAGIC`], the unique blobs sorted by hash, the postcard [`PackIndex`], then a footer
//! of the index's offset and length (u64 little-endian), its blake3 hash and [`END`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Codec, Entries, Hash, Pack, StoredBlob, check_name, compress, decompress, hash};
use crate::error::{PackageError, io};

/// The extension of a packed pack.
pub const PACK_EXTENSION: &str = "cpak";

/// Leads every pack (the format version is its last byte).
const MAGIC: &[u8; 8] = b"CPAK\0\0\0\x01";
/// Ends every pack.
const END: &[u8; 8] = b"CPAKEND1";
/// Footer length: offset, length, index hash, end marker.
const FOOTER: usize = 8 + 8 + 32 + 8;

/// One stored blob.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Blob {
    hash: Hash,
    offset: u64,
    stored: u64,
    raw: u64,
    codec: Codec,
}

/// Names to content addresses, and where each blob lies.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PackIndex {
    /// Sorted by name.
    names: Vec<(String, Hash)>,
    /// Sorted by hash, each once.
    blobs: Vec<Blob>,
}

/// The pack holding `entries`; the same entries always give the same bytes.
pub fn pack_bytes(entries: &Entries) -> Result<Vec<u8>, PackageError> {
    let mut by_hash: BTreeMap<Hash, &[u8]> = BTreeMap::new();
    let mut index = PackIndex::default();
    for (name, bytes) in entries {
        check_name(name)?;
        let h = hash(bytes);
        by_hash.insert(h, bytes);
        index.names.push((name.clone(), h));
    }
    let mut out = MAGIC.to_vec();
    for (h, raw) in by_hash {
        let (codec, stored) = compress(raw);
        index.blobs.push(Blob {
            hash: h,
            offset: out.len() as u64,
            stored: stored.len() as u64,
            raw: raw.len() as u64,
            codec,
        });
        out.extend_from_slice(&stored);
    }
    let encoded = postcard::to_allocvec(&index)
        .map_err(|e| PackageError::Cook(format!("pack index: {e}")))?;
    let offset = out.len() as u64;
    out.extend_from_slice(&encoded);
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&(encoded.len() as u64).to_le_bytes());
    out.extend_from_slice(&hash(&encoded));
    out.extend_from_slice(END);
    Ok(out)
}

/// Writes `entries` as a pack at `path`.
pub fn write_pack(path: &Path, entries: &Entries) -> Result<(), PackageError> {
    std::fs::write(path, pack_bytes(entries)?).map_err(|e| io(path, e))
}

/// A packed pack, memory-mapped.
pub struct PackFile {
    path: PathBuf,
    map: memmap2::Mmap,
    /// Name to blob, by position in `blobs`.
    names: BTreeMap<String, usize>,
    blobs: Vec<Blob>,
}

impl std::fmt::Debug for PackFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackFile")
            .field("path", &self.path)
            .field("entries", &self.names.len())
            .finish()
    }
}

impl PackFile {
    /// Opens and maps the pack at `path`, checking its header, footer and index.
    pub fn open(path: &Path) -> Result<Self, PackageError> {
        let file = std::fs::File::open(path).map_err(|e| io(path, e))?;
        let len = file.metadata().map_err(|e| io(path, e))?.len();
        let format = |reason: &str| PackageError::Format {
            path: path.to_path_buf(),
            reason: reason.to_owned(),
        };
        if len < (MAGIC.len() + FOOTER) as u64 {
            return Err(format("too short"));
        }
        // SAFETY: packs are read-only install files that nothing writes while a game runs; every
        // read below is bounds-checked against the map and every entry is hash-checked.
        let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|e| io(path, e))?;
        let PackIndex {
            names: index,
            blobs,
        } = read_index(&map).map_err(|r| format(&r))?;
        let at: BTreeMap<Hash, usize> =
            blobs.iter().enumerate().map(|(i, b)| (b.hash, i)).collect();
        let mut names = BTreeMap::new();
        for (name, h) in index {
            let blob = *at.get(&h).ok_or_else(|| format("an entry names no blob"))?;
            names.insert(name, blob);
        }
        Ok(Self {
            path: path.to_path_buf(),
            map,
            names,
            blobs,
        })
    }

    /// Where it was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The index, after checking the magic, footer and index hash.
fn read_index(bytes: &[u8]) -> Result<PackIndex, String> {
    if !bytes.starts_with(MAGIC) {
        return Err("no pack header (or another format version)".into());
    }
    let footer = &bytes[bytes.len() - FOOTER..];
    if &footer[FOOTER - END.len()..] != END {
        return Err("no pack footer (truncated?)".into());
    }
    let word = |i: usize| u64::from_le_bytes(footer[i..i + 8].try_into().unwrap_or_default());
    let (offset, len) = (word(0) as usize, word(8) as usize);
    let body_end = bytes.len() - FOOTER;
    let encoded = offset
        .checked_add(len)
        .filter(|end| *end <= body_end && offset >= MAGIC.len())
        .map(|end| &bytes[offset..end])
        .ok_or("the index lies outside the pack")?;
    if hash(encoded)[..] != footer[16..48] {
        return Err("the index is corrupt".into());
    }
    let index: PackIndex = postcard::from_bytes(encoded).map_err(|e| format!("index: {e}"))?;
    let in_body = |b: &Blob| {
        (b.offset as usize)
            .checked_add(b.stored as usize)
            .is_some_and(|end| b.offset as usize >= MAGIC.len() && end <= offset)
    };
    if !index.blobs.iter().all(in_body) {
        return Err("a blob lies outside the pack".into());
    }
    Ok(index)
}

impl Pack for PackFile {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, PackageError> {
        let Some(&i) = self.names.get(name) else {
            return Ok(None);
        };
        let blob = &self.blobs[i];
        let start = blob.offset as usize;
        let stored = &self.map[start..start + blob.stored as usize];
        let corrupt = || PackageError::Corrupt {
            pack: self.path.clone(),
            name: name.to_owned(),
        };
        let raw = decompress(blob.codec, stored, blob.raw as usize).ok_or_else(corrupt)?;
        match hash(&raw) == blob.hash {
            true => Ok(Some(raw)),
            false => Err(corrupt()),
        }
    }

    fn names(&self) -> Vec<String> {
        self.names.keys().cloned().collect()
    }

    fn stored(&self, name: &str) -> Option<StoredBlob> {
        let blob = &self.blobs[*self.names.get(name)?];
        Some(StoredBlob {
            hash: blob.hash,
            bytes: blob.stored,
        })
    }
}
