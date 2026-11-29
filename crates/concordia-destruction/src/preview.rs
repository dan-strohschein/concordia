//! `destruction.preview` (M8 8.10c): loads the edit world's breakables for the fracture debug
//! layers and sets how far apart their pieces are drawn.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, WorldSel};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::{Breakable, Loaded};

/// The most `explode` may be.
const MAX_EXPLODE: f32 = 10.0;

/// The edit world's breakables loaded for the fracture layers, and how far apart they are drawn.
#[derive(Debug, Default)]
pub(crate) struct Preview {
    /// How far apart the pieces are drawn.
    pub explode: f32,
    /// Each recipe loaded, by path.
    pub recipes: BTreeMap<String, Arc<Loaded>>,
}

/// Load every breakable's pieces in the edit world for the fracture debug layers (fracture_pieces, fracture_bonds, fracture_clusters) and push them apart from the breakable's centre by `explode` (0: as cut; 1: each piece twice as far from the centre). Call it again after a recipe changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct DestructionPreview;

/// `destruction.preview` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PreviewParams {
    /// How far apart the pieces are drawn (0 to 10).
    #[reflect(range(min = 0.0, max = 10.0))]
    pub explode: f32,
}

/// `destruction.preview` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PreviewResult {
    /// Breakables loaded.
    pub breakables: u32,
    /// Their pieces.
    pub pieces: u32,
}

impl Method for DestructionPreview {
    const NAME: &'static str = "destruction.preview";
    const MUTATES: bool = false;
    type Params = PreviewParams;
    type Result = PreviewResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: PreviewParams) -> Result<PreviewResult, ApiError> {
        if !(p.explode.is_finite() && (0.0..=MAX_EXPLODE).contains(&p.explode)) {
            let message = format!("explode {} must be from 0 to {MAX_EXPLODE}", p.explode);
            return Err(ApiError::new(ApiErrorKind::InvalidParams, message).at("/explode"));
        }
        let mut recipes = BTreeMap::new();
        for path in edit_recipes(engine)? {
            match load(engine, &path) {
                Ok(loaded) => {
                    recipes.insert(path, Arc::new(loaded));
                }
                Err(e) => {
                    tracing::warn!(target: "concordia::destruction", path, error = %e.message, "breakable not previewed")
                }
            }
        }
        let result = PreviewResult {
            breakables: recipes.len() as u32,
            pieces: recipes
                .values()
                .map(|l| l.fracture.pieces.len() as u32)
                .sum(),
        };
        let state = engine
            .state_mut::<crate::module::EngineState>()
            .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "[destruction] has no state"))?;
        state.preview = Preview {
            explode: p.explode,
            recipes,
        };
        Ok(result)
    }
}

/// The recipes the edit world's breakables name.
fn edit_recipes(engine: &Engine) -> Result<BTreeSet<String>, ApiError> {
    let world = engine.world(WorldSel::edit)?;
    Ok(world
        .entity_ids_sorted()
        .into_iter()
        .filter_map(|id| world.get::<Breakable>(id).map(|b| b.recipe.clone()))
        .collect())
}

/// A recipe's pieces and structure (not baked: the layers draw them).
fn load(engine: &mut Engine, path: &str) -> Result<Loaded, ApiError> {
    let (_, stored, structure) = crate::module::structured(engine, path)?;
    Ok(Loaded {
        fracture: stored.fracture,
        structure,
        looks: None,
    })
}
