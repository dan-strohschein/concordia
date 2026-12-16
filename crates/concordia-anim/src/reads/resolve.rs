//! Naming a clip: a `.clip.ron` path, or an asset reference that may itself be a text clip.

use concordia_api::{ApiError, Engine};
use concordia_assets::{AssetDb, AssetKind, AssetRef, ClipData};

use crate::clip_text::Clip;
use crate::key_methods::{CLIP_EXTENSION, existing, invalid};

/// A clip as the editor reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedClip {
    /// A text clip and its file.
    Text {
        /// The `.clip.ron` path.
        path: String,
        /// The clip.
        clip: Box<Clip>,
    },
    /// An imported clip (read-only for motion).
    Imported {
        /// `asset:<id>#clip/<name>`.
        asset: AssetRef,
        /// The clip.
        data: Box<ClipData>,
    },
}

/// The clip `name` names; an asset reference to a `.clip.ron` resolves to the text clip. Errors
/// point at `at`.
pub fn resolve_clip(engine: &mut Engine, name: &str, at: &str) -> Result<ResolvedClip, ApiError> {
    if !name.starts_with("asset:") {
        let clip = existing(engine, name).map_err(|e| e.at(at))?;
        return Ok(ResolvedClip::Text {
            path: name.to_owned(),
            clip: Box::new(clip),
        });
    }
    let asset: AssetRef = name
        .parse()
        .map_err(|e| invalid(format!("{name}: {e}")).at(at))?;
    let db = engine
        .state_mut::<AssetDb>()
        .ok_or_else(|| invalid("reading imported clips needs [assets]"))?;
    let text_path = asset
        .id()
        .and_then(|id| db.path_of(id))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|p| p.ends_with(CLIP_EXTENSION));
    if let Some(path) = text_path {
        let clip = existing(engine, &path).map_err(|e| e.at(at))?;
        return Ok(ResolvedClip::Text {
            path,
            clip: Box::new(clip),
        });
    }
    let data: ClipData = db
        .load(&asset, AssetKind::Clip)
        .map_err(|e| invalid(format!("clip {name}: {e}")).at(at))?;
    Ok(ResolvedClip::Imported {
        asset,
        data: Box::new(data),
    })
}
