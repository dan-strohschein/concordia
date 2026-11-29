//! A worn garment seen from one world (M8 8.10c): its recipe, simulation mesh, the wearer's
//! frame, and where each simulation vertex is skinned and now, in the world.

use concordia_api::{ApiError, Engine, WorldSel};
use concordia_assets::{AssetDb, ClothRenderer, MeshData, Skinned};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_scene::builtin::world_transform;

use crate::methods::{invalid, read, store};
use crate::play::{pose_owner, skin, skinnable, world_palette};
use crate::{Garment, WornGarment};

/// A worn garment in one world.
pub(crate) struct WornView {
    /// The garment file.
    pub path: String,
    /// Its recipe.
    pub garment: Garment,
    /// Its simulation mesh (bind space; positions, skin and triangles).
    pub sim: MeshData,
    /// The pose owner's world matrix (the wearer's frame: its x = 0 plane splits left and right).
    pub frame: Mat4,
    /// Each simulation vertex skinned, in the world.
    pub skinned: Vec<Vec3>,
    /// Each simulation vertex now: simulated in play, else skinned.
    pub positions: Vec<Vec3>,
}

/// What a world says about a wearer before anything is loaded.
struct Wearer {
    worn: WornGarment,
    skin: concordia_assets::AssetRef,
    pose: Option<concordia_anim::Pose>,
    frame: Mat4,
    drawn: Option<(ClothRenderer, Mat4)>,
}

/// `entity`'s garment as `world` has it (`InvalidParams` at `/entity` when it wears none).
pub(crate) fn worn_view(
    engine: &mut Engine,
    world: WorldSel,
    entity: EntityId,
) -> Result<WornView, ApiError> {
    let wearer = wearer(engine, world, entity)?;
    let path = wearer.worn.garment.clone();
    let garment = read(engine, &path).map_err(|e| e.at("/entity"))?;
    let stored = store(engine, &garment).map_err(|e| invalid(e.to_string()).at("/entity"))?;
    let sim = skinnable(stored.derived.sim);
    let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
    let db = db.ok_or_else(|| invalid("cloth needs [assets]"))?;
    let skeleton = concordia_anim::load_skeleton(db, registry, &wearer.skin)
        .map_err(|e| invalid(format!("{}: {e}", wearer.skin)).at("/entity"))?;
    let rest = skeleton.rest_pose();
    let pose = wearer.pose.as_ref().unwrap_or(&rest);
    let palette = world_palette(&skeleton, pose, wearer.frame).map_err(invalid)?;
    let skinned = skin(&sim, &palette).map_err(invalid)?;
    let positions = match &wearer.drawn {
        Some((d, at)) if d.positions.len() == skinned.len() => d
            .positions
            .iter()
            .map(|p| at.transform_point3(*p))
            .collect(),
        _ => skinned.clone(),
    };
    Ok(WornView {
        path,
        garment,
        sim,
        frame: wearer.frame,
        skinned,
        positions,
    })
}

/// The wearer's garment, skin, pose owner's pose and frame, and its drawn cloth, from `world`.
fn wearer(engine: &Engine, world: WorldSel, entity: EntityId) -> Result<Wearer, ApiError> {
    let w = engine.world(world)?;
    let worn = w
        .get::<WornGarment>(entity)
        .cloned()
        .ok_or_else(|| invalid(format!("{entity} wears no garment")).at("/entity"))?;
    let skin = w
        .get::<Skinned>(entity)
        .map(|s| s.skin.clone())
        .ok_or_else(|| invalid(format!("{entity} has no Skinned mesh")).at("/entity"))?;
    let owner = pose_owner(w, entity, &skin);
    let drawn = w.get::<ClothRenderer>(entity).cloned().map(|d| {
        let at = d
            .space
            .and_then(|s| world_transform(w, s))
            .unwrap_or(Mat4::IDENTITY);
        (d, at)
    });
    Ok(Wearer {
        worn,
        skin,
        pose: w.get::<concordia_anim::Pose>(owner).cloned(),
        frame: world_transform(w, owner).unwrap_or(Mat4::IDENTITY),
        drawn,
    })
}
