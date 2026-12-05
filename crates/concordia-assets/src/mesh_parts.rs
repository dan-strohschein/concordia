//! The mesh parts an asset reference selects, for the read-only `asset.*_stats` methods.

use concordia_core::id::AssetId;

use crate::{AssetDb, AssetError, AssetRef};

/// An asset's mesh sub-assets, and the one a reference names (if it names one).
#[derive(Debug, Clone)]
pub(crate) struct MeshSelection {
    /// The asset.
    pub id: AssetId,
    /// Every `mesh/...` sub-asset of the asset, in sub-asset order.
    pub all: Vec<String>,
    /// The one sub-asset the reference names; none for the whole asset.
    pub only: Option<String>,
    /// The asset's effective import settings.
    pub settings: serde_json::Value,
}

impl MeshSelection {
    /// The selected sub-asset paths, in sub-asset order.
    pub fn selected(&self) -> impl Iterator<Item = &String> {
        self.all
            .iter()
            .filter(|path| self.only.as_ref().is_none_or(|s| s == *path))
    }

    /// The reference to one of the asset's sub-assets.
    pub fn part(&self, path: &str) -> AssetRef {
        AssetRef::Asset {
            id: self.id,
            sub: Some(path.to_owned()),
        }
    }
}

impl AssetDb {
    /// The mesh parts `asset` selects: an imported asset, or one of its `mesh/...` sub-assets.
    pub(crate) fn mesh_selection(&self, asset: &AssetRef) -> Result<MeshSelection, AssetError> {
        let not_found = || AssetError::NotFound(asset.to_string());
        let AssetRef::Asset { id, sub } = asset else {
            return Err(not_found());
        };
        let (subs, settings) = self.subs_and_settings(*id).ok_or_else(not_found)?;
        if sub
            .as_ref()
            .is_some_and(|s| !s.starts_with("mesh/") || !subs.contains(s))
        {
            return Err(not_found());
        }
        Ok(MeshSelection {
            id: *id,
            all: subs
                .into_iter()
                .filter(|s| s.starts_with("mesh/"))
                .collect(),
            only: sub.clone(),
            settings,
        })
    }
}
