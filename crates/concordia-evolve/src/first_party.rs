//! First-party plugins (M6 6.7a): plugins linked into the engine binary, each pinned to the hash
//! of its folder as `concordia new` writes it (the plugin's `evolve.toml` alone).

use std::collections::BTreeMap;

use crate::{ContentHash, ManifestError, PluginId, PluginManifest, manifest_folder_hash};

/// Who approves a first-party plugin: the engine binary that links its code, not a human.
pub const FIRST_PARTY_APPROVER: &str = "engine:first-party";

/// The first-party plugins an engine links, by id, with their pinned folder hashes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FirstParty(BTreeMap<PluginId, ContentHash>);

impl FirstParty {
    /// Adds the plugin whose `evolve.toml` is `manifest`, pinned to its folder hash.
    pub fn with(mut self, manifest: &str) -> Result<Self, ManifestError> {
        let id = PluginManifest::parse(manifest)?.plugin.id;
        self.0.insert(id, manifest_folder_hash(manifest));
        Ok(self)
    }

    /// `id`'s pinned hash, if `id` is first-party.
    pub fn pinned(&self, id: &PluginId) -> Option<&ContentHash> {
        self.0.get(id)
    }

    /// Whether an engine approval of `id` at `hash` is valid: `id` is first-party and `hash` is
    /// its pinned hash.
    pub fn vouches_for(&self, id: &PluginId, hash: &ContentHash) -> bool {
        self.pinned(id) == Some(hash)
    }
}
