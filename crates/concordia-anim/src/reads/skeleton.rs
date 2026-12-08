//! `anim.skeleton` (M20 20.2): a model's bones, in joint order, for the Skeleton Tree.

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::{AssetRef, load_prefab, prefab_skins};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::key_methods::invalid;
use crate::posing::euler_degrees;
use crate::preview::skin_skeleton;

/// List a model's skeleton: every bone with its parent and rest pose, in joint order (the animation editor's Skeleton Tree). Pass the model (asset:<id>) or one of its skins (asset:<id>#skin/0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimSkeleton;

/// `anim.skeleton` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SkeletonParams {
    /// The model (asset:<id>) or a skin (asset:<id>#skin/<n>).
    pub asset: String,
}

/// One bone at rest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SkeletonBone {
    /// Its name (clips bind by it).
    pub name: String,
    /// Its parent's index in `bones`, if any.
    pub parent: Option<u32>,
    /// Rest translation, relative to its parent.
    pub translation: [f32; 3],
    /// Rest rotation as Euler degrees about x, y and z.
    pub rotation: [f32; 3],
    /// Rest scale.
    pub scale: [f32; 3],
}

/// `anim.skeleton` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SkeletonResult {
    /// The skin read.
    pub skin: String,
    /// The bones in joint order.
    pub bones: Vec<SkeletonBone>,
}

impl Method for AnimSkeleton {
    const NAME: &'static str = "anim.skeleton";
    const MUTATES: bool = false;
    type Params = SkeletonParams;
    type Result = SkeletonResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: SkeletonParams,
    ) -> Result<SkeletonResult, ApiError> {
        let asset: AssetRef = p
            .asset
            .parse()
            .map_err(|e| invalid(format!("{}: {e}", p.asset)).at("/asset"))?;
        let skin = model_skin(engine, &asset)?;
        let skeleton = skin_skeleton(engine, &skin).map_err(|e| e.at("/asset"))?;
        let bones = skeleton
            .joints()
            .iter()
            .map(|j| SkeletonBone {
                name: j.name.clone(),
                parent: j.parent.and_then(|i| u32::try_from(i).ok()),
                translation: j.rest.translation.to_array(),
                rotation: euler_degrees(j.rest.rotation),
                scale: j.rest.scale.to_array(),
            })
            .collect();
        Ok(SkeletonResult {
            skin: skin.to_string(),
            bones,
        })
    }
}

/// The skin `asset` names: itself when it is a skin, else its model's first skinned mesh's.
pub fn model_skin(engine: &mut Engine, asset: &AssetRef) -> Result<AssetRef, ApiError> {
    if asset.sub_path().is_some_and(|s| s.starts_with("skin/")) {
        return Ok(asset.clone());
    }
    let model = match asset {
        AssetRef::Asset { id, .. } => AssetRef::Asset { id: *id, sub: None },
        other => other.clone(),
    };
    let prefab = load_prefab(engine, &model)?;
    prefab_skins(&prefab)
        .into_iter()
        .map(|(_, skin)| skin)
        .next()
        .ok_or_else(|| invalid(format!("{model} has no skinned mesh")).at("/asset"))
}
