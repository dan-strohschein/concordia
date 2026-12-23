//! The UI simulation's assets (M21 21.105, ADR-0540): the play-start snapshot, extended when the
//! layout meets an asset named during play (a font or image a script sets) by loading it through
//! the play session's read handle ([`PlayAssetDb`]). Loads are synchronous inside the system and
//! imported content is fixed during play, so the layout is the same at every thread count.

use std::sync::Arc;

use concordia_assets::{AssetRef, Material, PlayAssetDb};

use crate::assets::{AssetCache, DbAssets, ImageData, UiAssets};
use crate::fonts::{Font, FontSource};
use crate::theme::Theme;

/// The snapshot in `cache`, loading what it doesn't know through `db` (none: snapshot only).
pub(crate) struct SimAssets<'a> {
    pub(crate) cache: &'a mut AssetCache,
    pub(crate) db: Option<&'a PlayAssetDb>,
}

impl SimAssets<'_> {
    /// `f` over the cache, with the database open when `reference` isn't in the snapshot yet.
    fn get<R>(&mut self, reference: &AssetRef, f: impl Fn(&mut DbAssets<'_>) -> R) -> R {
        let play = self.db.filter(|_| !self.cache.knows(reference));
        if let Some(play) = play {
            let cache = &mut *self.cache;
            let loaded = play.with(|db| {
                f(&mut DbAssets {
                    db: Some(db),
                    cache,
                    transient: None,
                })
            });
            match loaded {
                Ok(found) => return found,
                Err(e) => {
                    tracing::warn!(target: "concordia::ui", error = %e, "the UI simulation can't open the asset database")
                }
            }
        }
        f(&mut DbAssets {
            db: None,
            cache: self.cache,
            transient: None,
        })
    }

    /// The cache alone (bakes are never loaded).
    fn cached(&mut self) -> DbAssets<'_> {
        DbAssets {
            db: None,
            cache: self.cache,
            transient: None,
        }
    }
}

impl FontSource for SimAssets<'_> {
    fn font(&mut self, font: &AssetRef) -> Option<Arc<Font>> {
        self.get(font, |a| a.font(font))
    }
}

impl UiAssets for SimAssets<'_> {
    fn image(&mut self, image: &AssetRef) -> Option<Arc<ImageData>> {
        self.get(image, |a| a.image(image))
    }

    fn theme(&mut self, theme: &AssetRef) -> Option<Arc<Theme>> {
        self.get(theme, |a| a.theme(theme))
    }

    fn material(&mut self, material: &AssetRef) -> Option<Arc<Material>> {
        self.get(material, |a| a.material(material))
    }

    fn baked(&mut self, key: u64) -> Option<Arc<ImageData>> {
        self.cached().baked(key)
    }

    fn keep_baked(&mut self, key: u64, image: Arc<ImageData>) {
        self.cached().keep_baked(key, image);
    }
}
