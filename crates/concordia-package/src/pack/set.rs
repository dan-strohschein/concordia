//! A package's packs, base first: a later pack's entry hides the same name in earlier ones.

use std::path::Path;

use super::{LOOSE_INDEX, LoosePack, Pack, PackFile, StoredBlob};
use crate::error::PackageError;

/// Packs overlaid in order (the base first).
#[derive(Default)]
pub struct PackSet {
    packs: Vec<Box<dyn Pack>>,
}

impl std::fmt::Debug for PackSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackSet")
            .field("packs", &self.packs.len())
            .finish()
    }
}

impl PackSet {
    /// An empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `pack` over the ones before it.
    pub fn with(mut self, pack: Box<dyn Pack>) -> Self {
        self.packs.push(pack);
        self
    }

    /// Opens `path` as a pack: a folder holding [`LOOSE_INDEX`] is loose, anything else packed.
    pub fn open_pack(path: &Path) -> Result<Box<dyn Pack>, PackageError> {
        Ok(match path.join(LOOSE_INDEX).is_file() {
            true => Box::new(LoosePack::open(path)?),
            false => Box::new(PackFile::open(path)?),
        })
    }

    /// Entry `name` from the last pack holding it.
    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>, PackageError> {
        for pack in self.packs.iter().rev() {
            if let Some(bytes) = pack.get(name)? {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }

    /// How entry `name` is stored in the last pack holding it.
    pub fn stored(&self, name: &str) -> Option<StoredBlob> {
        self.packs.iter().rev().find_map(|p| p.stored(name))
    }

    /// Every name any pack holds, sorted, once.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.packs.iter().flat_map(|p| p.names()).collect();
        names.sort();
        names.dedup();
        names
    }
}

impl concordia_assets::PackEntries for PackSet {
    fn entry(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.get(name).map_err(|e| e.to_string())
    }
}
