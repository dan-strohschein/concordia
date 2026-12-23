//! A read handle on a project's asset database that a play session's script services share,
//! opened on first use (a session that reads no imported artifact opens none).

use std::sync::{Arc, Mutex};

use crate::db::AssetDb;
use crate::error::AssetError;
use crate::module::AssetsModule;

/// The project's database, opened when first needed.
pub(crate) struct LazyDb {
    module: AssetsModule,
    db: Mutex<Option<AssetDb>>,
}

impl std::fmt::Debug for LazyDb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyDb")
            .field("module", &self.module)
            .finish_non_exhaustive()
    }
}

impl LazyDb {
    /// A handle on `module`'s project.
    pub(crate) fn new(module: AssetsModule) -> Self {
        Self {
            module,
            db: Mutex::new(None),
        }
    }

    /// Runs `f` on the database, opening it first if needed.
    pub(crate) fn with<R>(
        &self,
        f: impl FnOnce(&mut AssetDb) -> Result<R, AssetError>,
    ) -> Result<R, String> {
        let mut db = self.db.lock().unwrap_or_else(|p| p.into_inner());
        if db.is_none() {
            *db = Some(self.module.open_db().map_err(|e| e.to_string())?);
        }
        match db.as_mut() {
            Some(db) => f(db).map_err(|e| e.to_string()),
            None => Err("the asset database is unavailable".into()),
        }
    }
}

/// The play world's read handle on the project's database (a resource the assets module adds at
/// play start, M21 21.105), shared with the script services: engine systems that meet an asset
/// named during play (a UI font a script sets) load it through this. Imported content is fixed
/// during play, so a load gives the same result at every thread count.
#[derive(Debug, Clone)]
pub struct PlayAssetDb(Arc<LazyDb>);

impl PlayAssetDb {
    /// A resource over the session's shared handle.
    pub(crate) fn new(db: Arc<LazyDb>) -> Self {
        Self(db)
    }

    /// Runs `f` on the database, opening it on first use; an error when it can't be opened.
    pub fn with<R>(&self, f: impl FnOnce(&mut AssetDb) -> R) -> Result<R, String> {
        self.0.with(|db| Ok(f(db)))
    }
}
