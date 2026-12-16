//! A read handle on a project's asset database that a play session's script services share,
//! opened on first use (a session that reads no imported artifact opens none).

use std::sync::Mutex;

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
