//! A plugin directory's content hash: BLAKE3 over its files' relative paths and bytes (ADR-0141).

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Directory names the hash skips at any depth (build output and VCS state).
pub const EXCLUDED_DIRS: [&str; 2] = ["target", ".git"];

const PREFIX: &str = "blake3:";

/// A content hash, written `blake3:<64 hex>`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    /// Wraps raw BLAKE3 output.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(PREFIX)?;
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContentHash({self})")
    }
}

impl FromStr for ContentHash {
    type Err = HashError;

    fn from_str(s: &str) -> Result<Self, HashError> {
        let bad = || HashError::Malformed { text: s.to_owned() };
        let hex = s.strip_prefix(PREFIX).ok_or_else(bad)?;
        if hex.len() != 64 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(bad());
        }
        let mut bytes = [0u8; 32];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(|_| bad())?;
        }
        Ok(Self(bytes))
    }
}

impl TryFrom<String> for ContentHash {
    type Error = HashError;

    fn try_from(text: String) -> Result<Self, HashError> {
        text.parse()
    }
}

impl From<ContentHash> for String {
    fn from(hash: ContentHash) -> String {
        hash.to_string()
    }
}

/// Why a directory could not be hashed, or a hash could not be read.
#[derive(Debug, thiserror::Error)]
pub enum HashError {
    /// Reading the directory or a file failed.
    #[error("hashing {}: {source}", path.display())]
    Io {
        /// The path being read.
        path: PathBuf,
        /// The I/O error.
        source: std::io::Error,
    },
    /// A symbolic link (refused: it could point outside the hashed tree).
    #[error("hashing {}: symbolic links are not allowed in a plugin", path.display())]
    Symlink {
        /// The link.
        path: PathBuf,
    },
    /// A path that is not UTF-8 (its hash would differ across platforms).
    #[error("hashing {}: file names must be UTF-8", path.display())]
    NotUtf8 {
        /// The path.
        path: PathBuf,
    },
    /// Text that is not `blake3:<64 lowercase hex>`.
    #[error("content hash {text:?} is not blake3:<64 lowercase hex digits>")]
    Malformed {
        /// The text.
        text: String,
    },
}

/// Hashes every file under `dir` (skipping [`EXCLUDED_DIRS`]): for each file in sorted
/// `/`-separated relative path order, its path and bytes, each length-prefixed.
pub fn content_hash(dir: &Path) -> Result<ContentHash, HashError> {
    let mut hasher = ContentHasher::new();
    for rel in &content_files(dir)? {
        hasher.add(rel, &read_content_file(dir, rel)?);
    }
    Ok(hasher.finish())
}

/// The `/`-separated relative paths of the files [`content_hash`] covers, sorted.
pub(crate) fn content_files(dir: &Path) -> Result<Vec<String>, HashError> {
    let mut files = Vec::new();
    collect(dir, "", &mut files)?;
    files.sort();
    Ok(files)
}

/// The bytes of `root/rel`.
pub(crate) fn read_content_file(root: &Path, rel: &str) -> Result<Vec<u8>, HashError> {
    let path = root.join(rel);
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .and_then(|mut f| f.read_to_end(&mut bytes))
        .map_err(|source| HashError::Io { path, source })?;
    Ok(bytes)
}

/// The content hash, fed one file at a time in [`content_files`] order (shared by
/// [`content_hash`] and packaging, so both hash the same way).
pub(crate) struct ContentHasher(blake3::Hasher);

impl ContentHasher {
    /// A hasher with the content domain tag.
    pub(crate) fn new() -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"concordia-evolve content v1\0");
        Self(hasher)
    }

    /// Adds one file: its relative path and bytes, each length-prefixed.
    pub(crate) fn add(&mut self, rel: &str, bytes: &[u8]) {
        self.0.update(&(rel.len() as u64).to_le_bytes());
        self.0.update(rel.as_bytes());
        self.0.update(&(bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
    }

    /// The hash.
    pub(crate) fn finish(self) -> ContentHash {
        ContentHash(*self.0.finalize().as_bytes())
    }
}

/// The [`content_hash`] of a folder holding only `evolve.toml` with `text` (a first-party
/// plugin's folder as `concordia new` writes it).
pub fn manifest_folder_hash(text: &str) -> ContentHash {
    let mut hasher = ContentHasher::new();
    hasher.add(crate::project::EVOLVE_TOML, text.as_bytes());
    hasher.finish()
}

/// Hashes one built library file: its bytes, length-prefixed, under a domain tag of its own (so
/// it never equals a content hash). The approval records it, because the module path may lie in
/// `target/`, which [`content_hash`] skips.
pub fn library_hash(path: &Path) -> Result<ContentHash, HashError> {
    let bytes = std::fs::read(path).map_err(|source| HashError::Io {
        path: path.to_owned(),
        source,
    })?;
    Ok(library_bytes_hash(&bytes))
}

/// [`library_hash`] of a library's bytes.
pub(crate) fn library_bytes_hash(bytes: &[u8]) -> ContentHash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"concordia-evolve library v1\0");
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    ContentHash(*hasher.finalize().as_bytes())
}

/// Appends the `/`-separated relative paths of the files under `dir/prefix`.
fn collect(root: &Path, prefix: &str, out: &mut Vec<String>) -> Result<(), HashError> {
    let dir = root.join(prefix);
    let io = |source| HashError::Io {
        path: dir.clone(),
        source,
    };
    for entry in std::fs::read_dir(&dir).map_err(io)? {
        let entry = entry.map_err(io)?;
        let path = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| HashError::NotUtf8 { path: path.clone() })?;
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry.file_type().map_err(io)?;
        if kind.is_symlink() {
            return Err(HashError::Symlink { path });
        }
        if kind.is_dir() {
            if !EXCLUDED_DIRS.contains(&name.as_str()) {
                collect(root, &rel, out)?;
            }
        } else {
            out.push(rel);
        }
    }
    Ok(())
}
