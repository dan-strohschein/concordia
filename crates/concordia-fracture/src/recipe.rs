//! `.breakable.ron`: the fracture recipe, the source of truth (the pieces are derived data).

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{Pattern, StructureSpec};

/// A breakable's file extension.
pub const EXTENSION: &str = ".breakable.ron";

/// Bumped when the cutter's output changes (part of the pieces' cache key).
pub const FRACTURE_VERSION: u32 = 1;

/// How to break a mesh: written by `fracture.generate`, read back to rebuild its pieces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Breakable {
    /// The source mesh ("asset:<id>#mesh/…").
    pub source: String,
    /// How it is divided.
    pub pattern: Pattern,
    /// The pattern's seed.
    pub seed: u64,
    /// Metres per UV unit on interior faces.
    pub metres_per_tile: f32,
    /// The interior faces' material ("asset:<id>" or "builtin:material/…"); none uses the source's.
    pub interior_material: Option<String>,
    /// What holds the pieces together: density, bond strength, cluster levels and overrides.
    pub structure: StructureSpec,
    /// Recorded collapses by name (ADR-0181); not part of the recipe's hash or pieces' key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub caches: BTreeMap<String, CacheEntry>,
}

/// A recorded collapse of this breakable: the binary is in the DDC under `key` (ADR-0181).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CacheEntry {
    /// The cache's DDC key (hex).
    pub key: String,
    /// The recipe hash it was recorded with ([`recipe_hash`]); another means it is stale.
    pub recipe: String,
    /// Ticks recorded.
    pub ticks: u32,
    /// The tick rate it was recorded at.
    pub rate_hz: u32,
    /// Ticks between keyframes (velocities and fragment state).
    pub checkpoint_every: u32,
    /// The replay recorded alongside it, which rebuilds it when the DDC lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<CacheReplay>,
    /// A committed copy (`destruction.export`), read when the DDC lacks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// Where in a replay a cache was recorded, so running the replay rebuilds it (ADR-0181).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CacheReplay {
    /// The replay file.
    pub path: String,
    /// The breakable recorded.
    pub entity: concordia_core::id::EntityId,
    /// The play clock's tick at the first sample.
    pub tick: u64,
}

/// The BLAKE3 (hex) of `recipe`'s canonical text, caches left out.
pub fn recipe_hash(recipe: &Breakable) -> Result<String, crate::FractureError> {
    Ok(blake3::hash(recipe_text(recipe)?.as_bytes())
        .to_hex()
        .to_string())
}

/// `recipe`'s canonical text without its caches: what its pieces and caches derive from.
pub(crate) fn recipe_text(recipe: &Breakable) -> Result<String, crate::FractureError> {
    let bare = Breakable {
        caches: BTreeMap::new(),
        ..recipe.clone()
    };
    concordia_scene::write_document(&bare)
        .map_err(|e| crate::FractureError::InvalidParameter(e.to_string()))
}
