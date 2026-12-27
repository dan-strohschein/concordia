//! The loose form (`--loose`, for debugging): a folder with a text index of names to hashes and
//! each blob uncompressed under `objects/<blake3 hex>`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::{Entries, Hash, Pack, StoredBlob, check_name, from_hex, hash, hex};
use crate::error::{PackageError, io};

/// The loose pack's index file.
pub const LOOSE_INDEX: &str = "pack-index.ron";

/// Where the blobs go.
const OBJECTS: &str = "objects";

/// The only loose format version.
const LOOSE_FORMAT: u32 = 1;

/// `pack-index.ron`: entry names to blake3 hex.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
struct LooseIndex {
    /// Format version (1).
    format: u32,
    /// Entry names to content addresses.
    entries: BTreeMap<String, String>,
}

/// Writes `entries` as a loose pack in the folder `dir` (made if missing).
pub fn write_loose(dir: &Path, entries: &Entries) -> Result<(), PackageError> {
    let objects = dir.join(OBJECTS);
    std::fs::create_dir_all(&objects).map_err(|e| io(&objects, e))?;
    let mut index = LooseIndex {
        format: LOOSE_FORMAT,
        entries: BTreeMap::new(),
    };
    for (name, bytes) in entries {
        check_name(name)?;
        let h = hex(&hash(bytes));
        let path = objects.join(&h);
        if !path.exists() {
            std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
        }
        index.entries.insert(name.clone(), h);
    }
    let text = concordia_scene::write_document(&index)
        .map_err(|e| PackageError::Cook(format!("{LOOSE_INDEX}: {e}")))?;
    let path = dir.join(LOOSE_INDEX);
    std::fs::write(&path, text).map_err(|e| io(&path, e))
}

/// A loose pack, read file by file.
#[derive(Debug)]
pub struct LoosePack {
    dir: PathBuf,
    names: BTreeMap<String, Hash>,
}

impl LoosePack {
    /// Opens the loose pack in `dir`, reading its index.
    pub fn open(dir: &Path) -> Result<Self, PackageError> {
        let path = dir.join(LOOSE_INDEX);
        let text = std::fs::read_to_string(&path).map_err(|e| io(&path, e))?;
        let format = |reason: String| PackageError::Format {
            path: path.clone(),
            reason,
        };
        let index: LooseIndex =
            concordia_scene::read_document(&text).map_err(|e| format(e.to_string()))?;
        if index.format != LOOSE_FORMAT {
            return Err(format(format!(
                "format {} is not {LOOSE_FORMAT}",
                index.format
            )));
        }
        let mut names = BTreeMap::new();
        for (name, h) in index.entries {
            check_name(&name)?;
            let h = from_hex(&h).ok_or_else(|| format(format!("{name:?}: bad hash {h:?}")))?;
            names.insert(name, h);
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            names,
        })
    }
}

impl Pack for LoosePack {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, PackageError> {
        let Some(h) = self.names.get(name) else {
            return Ok(None);
        };
        let path = self.dir.join(OBJECTS).join(hex(h));
        let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
        match hash(&bytes) == *h {
            true => Ok(Some(bytes)),
            false => Err(PackageError::Corrupt {
                pack: self.dir.clone(),
                name: name.to_owned(),
            }),
        }
    }

    fn names(&self) -> Vec<String> {
        self.names.keys().cloned().collect()
    }

    fn stored(&self, name: &str) -> Option<StoredBlob> {
        let hash = *self.names.get(name)?;
        let file = std::fs::metadata(self.dir.join(OBJECTS).join(hex(&hash))).ok()?;
        Some(StoredBlob {
            hash,
            bytes: file.len(),
        })
    }
}
