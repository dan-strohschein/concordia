//! The render snapshot: what to draw, copied from the ECS once per frame.

use std::collections::VecDeque;
use std::sync::Arc;

use concordia_anim::{AnimLibrary, Pose, PoseSource, PresentedPose, Skeleton};
use concordia_assets::{AssetRef, ClothRenderer, MeshRenderer, PieceRenderer, Skinned};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_scene::builtin::{
    Activity, Follow, Hidden, Inactive, Parent, PresentedOffset, Transform, drawn_world_transform,
    drawn_world_transforms, is_drawn, is_simulated,
};
use concordia_terra::{SimLod, World};

use crate::{
    Camera, Decal, DirectionalLight, Environment, Fog, FogVolumeComponent as FogVolume, HeightFog,
    LodBias, NoDecals, PointLight, RenderError, SpotLight,
};

/// A mesh to draw. What it shares with others like it is in its [`DrawKind`], read as its own
/// fields (`draw.mesh`).
#[derive(Debug, Clone, PartialEq)]
pub struct DrawItem {
    /// The entity.
    pub entity: EntityId,
    /// World matrix.
    pub world: Mat4,
    /// What is drawn; equal kinds are one allocation where a [`DrawKinds`] made them.
    pub kind: Arc<DrawKind>,
    /// The entity whose pose deforms it (itself or an ancestor with the same skin), if any.
    pub skin: Option<EntityId>,
    /// Whose `representation` it has: its own, else its nearest ancestor's with the same skin.
    pub represented_by: Option<EntityId>,
    /// Drawn as its representation's cheaper mesh this frame (set by [`RenderWorld::represented`]).
    pub instanced: bool,
    /// Its simulation LOD level (its own `SimLod`, else its pose owner's; the `lod` view mode).
    pub sim_lod: Option<u8>,
    /// The garment deforming it on the GPU (a `ClothRenderer`; M8 8.10a), drawn unskinned.
    pub cloth: Option<crate::ClothDraw>,
    /// The instance of its entity's `InstancedMesh` it draws (M21 21.11), if it is one.
    pub instance: Option<crate::DrawInstance>,
}

impl std::ops::Deref for DrawItem {
    type Target = DrawKind;

    fn deref(&self) -> &DrawKind {
        &self.kind
    }
}

/// What a draw is, apart from which entity it is and where: a crowd's members share one (M7 7.7).
#[derive(Debug, Clone, PartialEq)]
pub struct DrawKind {
    /// Mesh.
    pub mesh: AssetRef,
    /// Material.
    pub material: AssetRef,
    /// Rendered into shadow maps.
    pub cast_shadows: bool,
    /// The shadow cache's hint (`MeshRenderer.mobility`, M4 4.7b).
    pub mobility: concordia_assets::Mobility,
    /// How it is drawn by distance from the camera, if it says (a character's parts follow the
    /// bind mesh; 2.4b.2).
    pub representation: Option<Arc<crate::Representation>>,
    /// Its per-instance material parameters (`MaterialParams`, M21 21.10), if it has any.
    pub params: Option<Arc<concordia_assets::MaterialParams>>,
    /// Decals project onto it (false with `NoDecals`; M21 21.18).
    pub receives_decals: bool,
    /// Its `LodBias` (1 without one; M21 21.89): how long its mesh keeps detail with distance.
    pub lod_bias: f32,
    /// Its `CullBounds` (M21 21.100), if it has a valid one.
    pub cull: Option<concordia_render_types::CullBounds>,
}

/// The kinds made lately, so equal ones are shared.
#[derive(Debug, Default)]
pub struct DrawKinds(std::collections::BTreeMap<(AssetRef, AssetRef), VecDeque<Arc<DrawKind>>>);

impl DrawKinds {
    /// Different kinds remembered for each mesh and material: entities with values of their own
    /// (material parameters) must not make every search long.
    const KEPT: usize = 8;

    /// Makes `draw`'s kind the shared one equal to it.
    fn share(&mut self, draw: &mut DrawItem) {
        let key = (draw.mesh.clone(), draw.material.clone());
        let like = self.0.entry(key).or_default();
        if let Some(kind) = like.iter().find(|k| ***k == *draw.kind) {
            draw.kind = kind.clone();
            return;
        }
        if like.len() == Self::KEPT {
            like.pop_front();
        }
        like.push_back(draw.kind.clone());
    }

    /// [`DrawKinds::share`] for each draw `items` places itself.
    pub(crate) fn share_items(&mut self, items: &mut EntityItems) {
        let draws = items.draw.iter_mut().chain(&mut items.overlay);
        draws.for_each(|d| self.share(d));
    }
}

/// A decal in world space (M21 21.18).
#[derive(Debug, Clone, PartialEq)]
pub struct DecalView {
    /// The entity.
    pub entity: EntityId,
    /// World matrix (the box is `decal.size` around it).
    pub world: Mat4,
    /// The component.
    pub decal: Decal,
}

/// A fog volume in world space (M21 21.17).
#[derive(Debug, Clone, PartialEq)]
pub struct FogVolumeView {
    /// The entity.
    pub entity: EntityId,
    /// World matrix (the volume is `volume.size` around it, scaled by it).
    pub world: Mat4,
    /// The component.
    pub volume: FogVolume,
}

/// A posed character as extracted: its skeleton, pose and world matrix.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseView {
    /// The posed entity.
    pub entity: EntityId,
    /// World matrix of the posed entity (every draw it deforms is placed here).
    pub world: Mat4,
    /// The skeleton the pose belongs to.
    pub skeleton: Arc<Skeleton>,
    /// Each joint's local transform (shared: a frame's copies of the world don't copy it).
    pub pose: Arc<Pose>,
}

/// A posed character as drawn: its world matrix, joint palette (bind mesh space) and joints.
#[derive(Debug, Clone, PartialEq)]
pub struct SkinView {
    /// The posed entity.
    pub entity: EntityId,
    /// Its world matrix.
    pub world: Mat4,
    /// One skinning matrix per joint ([`Skeleton::palette`]).
    pub palette: Vec<Mat4>,
    /// Each joint's matrix in the entity's space ([`Skeleton::entity_space`]; the skeleton overlay).
    pub joints: Vec<Mat4>,
    /// The skeleton (joint names and parents); none for rigid pieces.
    pub skeleton: Option<Arc<Skeleton>>,
}

/// A light.
#[derive(Debug, Clone, PartialEq)]
pub struct LightView {
    /// The entity.
    pub entity: EntityId,
    /// Unit direction the light travels (the entity's -Z).
    pub direction: Vec3,
    /// The component.
    pub light: DirectionalLight,
}

/// Point or spot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PunctualKind {
    /// Omnidirectional.
    Point,
    /// Cone with inner and outer half-angles (radians).
    Spot {
        /// Full intensity inside.
        inner: f32,
        /// Zero outside.
        outer: f32,
        /// Godot's eased cone exponent instead of the inner one (M21 21.99; `SpotLight`'s).
        eased: Option<f32>,
    },
}

/// A point or spot light in world space.
#[derive(Debug, Clone, PartialEq)]
pub struct PunctualLight {
    /// The entity.
    pub entity: EntityId,
    /// World position.
    pub position: Vec3,
    /// Unit direction (the entity's -Z; spots only).
    pub direction: Vec3,
    /// Kind.
    pub kind: PunctualKind,
    /// Linear color.
    pub color: [f32; 3],
    /// Lumens.
    pub intensity_lumens: f32,
    /// Range.
    pub range: f32,
    /// Shadow settings (`None`: unshadowed; M4 4.7c).
    pub shadows: Option<concordia_render_types::LocalShadowSettings>,
    /// The emitting sphere's radius (M4 4.7d).
    pub source_radius: f32,
    /// The power of distance its brightness falls by (2: inverse square; M21 21.78).
    pub falloff_exponent: f32,
    /// Its indirect, specular and volumetric shares (M21 21.78).
    pub scales: concordia_render_types::LightScales,
}

/// A camera.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraView {
    /// The entity.
    pub entity: EntityId,
    /// World matrix.
    pub world: Mat4,
    /// The component.
    pub camera: Camera,
}

/// Everything the renderer needs from one world, in entity-id order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderWorld {
    /// Meshes.
    pub draws: Vec<DrawItem>,
    /// Directional lights.
    pub lights: Vec<LightView>,
    /// Point and spot lights.
    pub punctual: Vec<PunctualLight>,
    /// The first environment (sky light and background).
    pub environment: Option<Environment>,
    /// The first fog (M9 9.8a2).
    pub fog: Option<Fog>,
    /// The first height fog (M21 21.44).
    pub height_fog: Option<HeightFog>,
    /// Cameras.
    pub cameras: Vec<CameraView>,
    /// Posed characters as extracted, in entity-id order.
    pub poses: Vec<PoseView>,
    /// Posed characters as drawn (palettes), in entity-id order.
    pub skins: Vec<SkinView>,
    /// Rigid pieces' palettes (`PieceRenderer`), one per group, in group order.
    pub pieces: Vec<SkinView>,
    /// Particle effect instances in play, in entity-id order (M11 11.5).
    pub effects: Vec<concordia_sparx::engine::EffectInstance>,
    /// Decals, in entity-id order (M21 21.18).
    pub decals: Vec<DecalView>,
    /// Fog volumes, in entity-id order (M21 21.17).
    pub fog_volumes: Vec<FogVolumeView>,
    /// Simulated seconds (the world's `SimClock`; 0 without one): material shader graphs' time.
    pub time: f32,
    /// Billboards and 3D text, before facing a camera (M21 21.19), in entity-id order.
    pub sprites: Vec<concordia_render_types::sprite::SpriteItem>,
    /// Instanced meshes (M21 21.11), placed; the renderer expands what each view needs.
    pub instanced: Vec<crate::InstancedItems>,
    /// The clusters this frame expanded into draws (filled by the renderer; draws name them).
    pub instance_clusters: Vec<crate::InstanceCluster>,
}

impl RenderWorld {
    /// Copies render components and world transforms out of `world`.
    pub fn extract(world: &World) -> Self {
        Self::extract_with(world, None)
    }

    /// [`RenderWorld::extract`] asking `poses` for the poses of characters `world` doesn't pose
    /// (edit views, M12 12.6a).
    pub fn extract_with(world: &World, poses: Option<&dyn PoseSource>) -> Self {
        let activity = Activity::of(world);
        let mut kinds = DrawKinds::default();
        let mut out = Assembly::default();
        for (entity, matrix) in placements(world, &activity) {
            let drawn = activity.is_drawn(entity);
            let mut items = EntityItems::extract_shown(world, entity, matrix, poses, drawn);
            kinds.share_items(&mut items);
            out.push(&items);
        }
        let mut out = out.finish();
        out.time = world
            .resource::<concordia_terra::SimClock>()
            .map_or(0.0, |c| c.time as f32);
        out
    }

    /// Joins per-entity items (in entity-id order) into a render world (palettes are built per
    /// frame by [`RenderWorld::represented`]).
    pub fn assemble<'a>(items: impl IntoIterator<Item = &'a EntityItems>) -> Self {
        let mut out = Assembly::default();
        for item in items {
            out.push(item);
        }
        out.finish()
    }

    /// Draws whose posed entity isn't extracted (removed) use their bind mesh.
    fn drop_missing_poses(&mut self) {
        let (poses, pieces) = (&self.poses, &self.pieces);
        let draws = self.draws.iter_mut().filter(|d| d.skin.is_some());
        draws.for_each(|draw| keep_posed(draw, poses, pieces));
    }

    /// Where the next entity's items would go.
    pub(crate) fn rows(&self) -> Rows {
        Rows {
            draws: self.draws.len(),
            lights: self.lights.len(),
            punctual: self.punctual.len(),
            cameras: self.cameras.len(),
            poses: self.poses.len(),
            effects: self.effects.len(),
            sprites: self.sprites.len(),
            decals: self.decals.len(),
            fog_volumes: self.fog_volumes.len(),
        }
    }

    /// Puts an entity's items where it had as many of each ([`EntityItems::takes`]).
    pub(crate) fn put(&mut self, at: Rows, items: EntityItems) {
        fn put<T>(list: &mut [T], at: usize, items: impl IntoIterator<Item = T>) {
            let places = list.get_mut(at..).into_iter().flatten();
            places.zip(items).for_each(|(place, item)| *place = item);
        }
        put(&mut self.poses, at.poses, items.pose);
        let (poses, pieces) = (&self.poses, &self.pieces);
        let draws = items.draw.into_iter().chain(items.overlay);
        let draws = draws.map(|mut draw| {
            keep_posed(&mut draw, poses, pieces);
            draw
        });
        put(&mut self.draws, at.draws, draws);
        put(&mut self.lights, at.lights, items.light);
        put(&mut self.punctual, at.punctual, items.punctual);
        put(&mut self.cameras, at.cameras, items.camera);
        put(&mut self.effects, at.effects, items.effect);
        put(&mut self.sprites, at.sprites, items.sprites);
        put(&mut self.decals, at.decals, items.decal);
        put(&mut self.fog_volumes, at.fog_volumes, items.fog_volume);
    }

    /// The requested camera, or the highest-priority one (ties: lowest id).
    pub fn camera(&self, requested: Option<EntityId>) -> Result<&CameraView, RenderError> {
        crate::pointer::choose_camera(&self.cameras, requested)
    }
}

/// A draw whose posed entity isn't extracted (removed) uses its bind mesh.
fn keep_posed(draw: &mut DrawItem, poses: &[PoseView], pieces: &[SkinView]) {
    if let Some(owner) = draw.skin
        && poses.binary_search_by_key(&owner, |p| p.entity).is_err()
        && pieces.binary_search_by_key(&owner, |p| p.entity).is_err()
    {
        draw.skin = None;
    }
}

/// A place in each of a [`RenderWorld`]'s lists that hold entities' items, or how many of each.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Rows {
    pub(crate) draws: usize,
    lights: usize,
    punctual: usize,
    cameras: usize,
    poses: usize,
    effects: usize,
    sprites: usize,
    decals: usize,
    fog_volumes: usize,
}

/// A [`RenderWorld`] being joined from per-entity items, in entity-id order.
#[derive(Default)]
pub(crate) struct Assembly {
    world: RenderWorld,
    parts: Vec<crate::PieceItems>,
}

impl Assembly {
    /// Adds the next entity's items; returns where they went (its draws may move while rigid
    /// pieces are joined).
    pub(crate) fn push(&mut self, item: &EntityItems) -> Rows {
        let out = &mut self.world;
        let rows = out.rows();
        out.poses.extend(item.pose.clone());
        out.draws.extend(item.draw.clone());
        out.draws.extend(item.overlay.clone());
        if let Some(mut instanced) = item.instanced.clone() {
            instanced.ensure_placed();
            out.instanced.push(instanced);
        }
        self.parts.extend(item.pieces.clone());
        out.lights.extend(item.light.clone());
        out.punctual.extend_from_slice(&item.punctual);
        if out.environment.is_none() {
            out.environment.clone_from(&item.environment);
        }
        if out.fog.is_none() {
            out.fog.clone_from(&item.fog);
        }
        if out.height_fog.is_none() {
            out.height_fog.clone_from(&item.height_fog);
        }
        out.cameras.extend(item.camera.clone());
        out.effects.extend(item.effect.clone());
        out.sprites.extend_from_slice(&item.sprites);
        out.decals.extend(item.decal.clone());
        out.fog_volumes.extend(item.fog_volume.clone());
        rows
    }

    /// The world joined from everything added.
    pub(crate) fn finish(self) -> RenderWorld {
        let Self {
            world: mut out,
            parts,
        } = self;
        let (draws, pieces) = crate::pieces::join(parts);
        if !draws.is_empty() {
            out.draws.extend(draws);
            out.draws.sort_by_key(|d| d.entity);
        }
        out.pieces = pieces;
        out.drop_missing_poses();
        out
    }
}

/// The components extraction reads of an entity beside its `Transform`, as the scene cache
/// follows them ([`World::changes_for`]). One missing here would draw stale: whatever
/// [`EntityItems::extract_with`] or [`placement`] reads must be listed. Not `SimLod`, rewritten
/// every tick: only its level is read, and a new level is a change of the entity itself.
pub(crate) fn inputs() -> [&'static str; 31] {
    fn of<T: concordia_reflect::Reflect>() -> &'static str {
        T::type_info().name
    }
    [
        of::<Parent>(),
        of::<Follow>(),
        of::<PresentedOffset>(),
        of::<Hidden>(),
        of::<Inactive>(),
        of::<Environment>(),
        of::<Fog>(),
        of::<HeightFog>(),
        of::<FogVolume>(),
        of::<Camera>(),
        of::<DirectionalLight>(),
        of::<PointLight>(),
        of::<SpotLight>(),
        of::<Decal>(),
        of::<NoDecals>(),
        of::<LodBias>(),
        of::<concordia_render_types::CullBounds>(),
        of::<crate::Representation>(),
        of::<MeshRenderer>(),
        of::<PieceRenderer>(),
        of::<ClothRenderer>(),
        of::<concordia_assets::InstancedMesh>(),
        of::<concordia_assets::MaterialParams>(),
        of::<concordia_assets::MaterialOverlay>(),
        of::<Skinned>(),
        of::<Pose>(),
        of::<PresentedPose>(),
        of::<crate::Billboard>(),
        of::<crate::TextRender>(),
        of::<concordia_sparx::engine::VfxEffect>(),
        of::<concordia_sparx::engine::VfxRuntime>(),
    ]
}

/// The [`inputs`] that place an entity by more than its own `Transform`.
pub(crate) fn placed_by() -> [&'static str; 3] {
    let [parent, follow, offset, ..] = inputs();
    [parent, follow, offset]
}

/// One entity's share of a [`RenderWorld`], plus its parent (for incremental updates).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EntityItems {
    /// Its mesh.
    pub draw: Option<DrawItem>,
    /// Its mesh again with its overlay material (`MaterialOverlay`, M21 21.39), drawn after it.
    pub overlay: Option<DrawItem>,
    /// Its directional light.
    pub light: Option<LightView>,
    /// Its point and spot lights.
    pub punctual: Vec<PunctualLight>,
    /// Its environment.
    pub environment: Option<Environment>,
    /// Its fog.
    pub fog: Option<Fog>,
    /// Its height fog (M21 21.44).
    pub height_fog: Option<HeightFog>,
    /// Its camera.
    pub camera: Option<CameraView>,
    /// Its pose, when it is a posed character.
    pub pose: Option<PoseView>,
    /// Its rigid pieces, when it has a `PieceRenderer` showing any.
    pub pieces: Option<crate::PieceItems>,
    /// Its particle effect instance, in play (M11 11.5).
    pub effect: Option<concordia_sparx::engine::EffectInstance>,
    /// Its billboard and 3D text (M21 21.19).
    pub sprites: Vec<concordia_render_types::sprite::SpriteItem>,
    /// Its decal (M21 21.18).
    pub decal: Option<DecalView>,
    /// Its fog volume (M21 21.17).
    pub fog_volume: Option<FogVolumeView>,
    /// Its instanced mesh (M21 21.11).
    pub instanced: Option<crate::InstancedItems>,
    /// Its `Parent`, if any.
    pub parent: Option<EntityId>,
}

/// Every rendered entity's matrix as drawn, in id order (see [`placement`]); inactive ones are left out.
pub(crate) fn placements(
    world: &World,
    activity: &Activity,
) -> std::collections::BTreeMap<EntityId, Mat4> {
    let mut placed: std::collections::BTreeMap<EntityId, Mat4> = drawn_world_transforms(world)
        .iter()
        .map(|(&entity, &matrix)| (entity, matrix))
        .collect();
    for id in world.entity_ids_sorted() {
        if is_world_wide(world, id) {
            placed.entry(id).or_insert(Mat4::IDENTITY);
        }
    }
    if !activity.is_empty() {
        placed.retain(|&id, _| activity.is_simulated(id));
    }
    placed
}

/// Where `id` is drawn from: its world matrix, or the origin for an `Environment` without a
/// `Transform` (it has no position); `None` when it is not rendered or inactive.
pub(crate) fn placement(world: &World, id: EntityId) -> Option<Mat4> {
    if !is_simulated(world, id) {
        return None;
    }
    match world.get::<Transform>(id) {
        Some(_) => drawn_world_transform(world, id),
        None => is_world_wide(world, id).then_some(Mat4::IDENTITY),
    }
}

/// Whether `id` holds a component with no position (environment, fog, height fog).
fn is_world_wide(world: &World, id: EntityId) -> bool {
    world.get::<Environment>(id).is_some()
        || world.get::<Fog>(id).is_some()
        || world.get::<HeightFog>(id).is_some()
}

/// `entity`'s `Representation` and whose it is: its own, else the nearest ancestor's whose
/// `Skinned` names the same skin.
fn representation_of(
    world: &World,
    entity: EntityId,
) -> Option<(EntityId, Arc<crate::Representation>)> {
    if let Some(own) = world.get::<crate::Representation>(entity) {
        return Some((entity, Arc::new(own.clone())));
    }
    let skin = &world.get::<Skinned>(entity)?.skin;
    let mut seen = std::collections::BTreeSet::from([entity]);
    let mut at = world.get::<Parent>(entity).map(|p| p.0);
    while let Some(id) = at.filter(|id| seen.insert(*id)) {
        if world.get::<Skinned>(id).is_none_or(|s| s.skin != *skin) {
            return None;
        }
        if let Some(r) = world.get::<crate::Representation>(id) {
            return Some((id, Arc::new(r.clone())));
        }
        at = world.get::<Parent>(id).map(|p| p.0);
    }
    None
}

/// `entity`'s simulation LOD level: its own `SimLod`, else its pose owner's.
fn sim_lod_of(world: &World, entity: EntityId, poses: Option<&dyn PoseSource>) -> Option<u8> {
    let own = world.get::<SimLod>(entity);
    own.or_else(|| world.get::<SimLod>(pose_owner(world, entity, poses)?))
        .map(|l| l.level)
}

impl SkinView {
    /// The palette of `pose`, or `None` when the pose doesn't fit its skeleton.
    pub(crate) fn of(pose: &PoseView) -> Option<Self> {
        let joints = pose.skeleton.entity_space(&pose.pose).ok()?;
        Some(Self {
            entity: pose.entity,
            world: pose.world,
            palette: pose.skeleton.skin_matrices(&joints),
            joints,
            skeleton: Some(pose.skeleton.clone()),
        })
    }
}

/// The skeleton of `skin` in the world's animation library (play worlds only, ADR-0074).
fn skeleton_of(world: &World, skin: &AssetRef) -> Option<Arc<Skeleton>> {
    world.resource::<Arc<AnimLibrary>>()?.shared_skeleton(skin)
}

/// `entity`'s pose, when it is a posed character: its own with a known skeleton, else the one
/// `poses` gives it.
fn pose_view(
    world: &World,
    entity: EntityId,
    matrix: Mat4,
    poses: Option<&dyn PoseSource>,
) -> Option<PoseView> {
    let (skeleton, pose) = own_pose(world, entity).or_else(|| {
        world.get::<Skinned>(entity)?;
        let sourced = poses?.pose(world, entity)?;
        Some((sourced.skeleton, sourced.pose))
    })?;
    Some(PoseView {
        entity,
        world: matrix,
        skeleton,
        pose: Arc::new(pose),
    })
}

/// `entity`'s own pose (its `PresentedPose`, else its `Pose`; M12 R2) and its skeleton from the
/// world's animation library.
fn own_pose(world: &World, entity: EntityId) -> Option<(Arc<Skeleton>, Pose)> {
    let pose = match world.get::<PresentedPose>(entity) {
        Some(presented) => Pose::from(presented),
        None => world.get::<Pose>(entity)?.clone(),
    };
    let skeleton = skeleton_of(world, &world.get::<Skinned>(entity)?.skin)?;
    Some((skeleton, pose))
}

/// Whether `id` has a pose of its own (presented or simulated).
fn has_own_pose(world: &World, id: EntityId) -> bool {
    world.get::<PresentedPose>(id).is_some() || world.get::<Pose>(id).is_some()
}

/// Whether `id` is posed: it has a pose with a known skeleton, or `poses` gives it one.
fn is_posed(world: &World, id: EntityId, poses: Option<&dyn PoseSource>) -> bool {
    let own = has_own_pose(world, id)
        && world
            .get::<Skinned>(id)
            .is_some_and(|s| skeleton_of(world, &s.skin).is_some());
    own || poses.is_some_and(|p| p.pose(world, id).is_some())
}

/// The entity whose pose deforms `entity`: itself or its nearest posed ancestor with the same
/// skin (an import's extra mesh parts are children of the posed entity).
fn pose_owner(world: &World, entity: EntityId, poses: Option<&dyn PoseSource>) -> Option<EntityId> {
    let skin = &world.get::<Skinned>(entity)?.skin;
    if poses.is_none() {
        skeleton_of(world, skin)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut at = Some(entity);
    while let Some(id) = at.filter(|id| seen.insert(*id)) {
        let same = world.get::<Skinned>(id).is_some_and(|s| s.skin == *skin);
        if same && is_posed(world, id, poses) {
            return Some(id);
        }
        at = world.get::<Parent>(id).map(|p| p.0);
    }
    None
}

/// `entity`'s per-instance material parameters (M21 21.10).
fn material_params(
    world: &World,
    entity: EntityId,
) -> Option<Arc<concordia_assets::MaterialParams>> {
    world
        .get::<concordia_assets::MaterialParams>(entity)
        .map(|p| Arc::new(p.clone()))
}

/// The draw of one of `entity`'s piece meshes, deformed by its pieces' palette.
fn piece_draw(
    world: &World,
    entity: EntityId,
    matrix: Mat4,
    m: &MeshRenderer,
    poses: Option<&dyn PoseSource>,
) -> DrawItem {
    DrawItem {
        entity,
        world: matrix,
        kind: Arc::new(DrawKind {
            mesh: m.mesh.clone(),
            material: m.material.clone(),
            cast_shadows: m.cast_shadows,
            mobility: m.mobility,
            representation: None,
            params: material_params(world, entity),
            receives_decals: receives_decals(world, entity),
            lod_bias: lod_bias(world, entity),
            cull: cull_bounds(world, entity),
        }),
        skin: Some(entity),
        represented_by: None,
        instanced: false,
        sim_lod: sim_lod_of(world, entity, poses),
        cloth: None,
        instance: None,
    }
}

/// `entity`'s instanced mesh at `matrix` (M21 21.11), if it has a valid one.
fn instanced_items(world: &World, entity: EntityId, matrix: Mat4) -> Option<crate::InstancedItems> {
    let m = world.get::<concordia_assets::InstancedMesh>(entity)?;
    let template = DrawItem {
        entity,
        world: matrix,
        kind: Arc::new(DrawKind {
            mesh: m.mesh.clone(),
            material: m.material.clone(),
            cast_shadows: m.cast_shadows,
            mobility: m.mobility,
            representation: None,
            params: material_params(world, entity),
            receives_decals: receives_decals(world, entity),
            lod_bias: lod_bias(world, entity),
            cull: cull_bounds(world, entity),
        }),
        skin: None,
        represented_by: None,
        instanced: false,
        sim_lod: None,
        cloth: None,
        instance: None,
    };
    crate::InstancedItems::of(entity, m, template)
}

/// Whether decals project onto `entity`'s meshes (M21 21.18).
fn receives_decals(world: &World, entity: EntityId) -> bool {
    world.get::<NoDecals>(entity).is_none()
}

/// `entity`'s culling bounds (none without a valid `CullBounds`, M21 21.100).
fn cull_bounds(world: &World, entity: EntityId) -> Option<concordia_render_types::CullBounds> {
    world
        .get::<concordia_render_types::CullBounds>(entity)
        .filter(|c| c.validate().is_ok())
        .copied()
}

/// `entity`'s LOD bias (1 without a `LodBias`; an invalid one is neutral, M21 21.89).
fn lod_bias(world: &World, entity: EntityId) -> f32 {
    world
        .get::<LodBias>(entity)
        .filter(|b| b.validate().is_ok())
        .map_or(1.0, |b| b.bias)
}

/// `entity`'s garment draw: its `ClothRenderer`'s mesh deformed by its cloth, placed in the
/// space its positions are in (else its own), unskinned; `None` without one it can draw.
fn cloth_draw(
    world: &World,
    entity: EntityId,
    matrix: Mat4,
    poses: Option<&dyn PoseSource>,
) -> Option<DrawItem> {
    let r = world.get::<ClothRenderer>(entity)?;
    let cloth = crate::ClothDraw::of(r)?;
    let space = r.space.and_then(|s| drawn_world_transform(world, s));
    let representation = representation_of(world, entity);
    Some(DrawItem {
        entity,
        world: space.unwrap_or(matrix),
        represented_by: representation.as_ref().map(|(by, _)| *by),
        kind: Arc::new(DrawKind {
            mesh: r.mesh.mesh.clone(),
            material: r.mesh.material.clone(),
            cast_shadows: r.mesh.cast_shadows,
            mobility: r.mesh.mobility,
            representation: representation.map(|(_, r)| r),
            params: material_params(world, entity),
            receives_decals: receives_decals(world, entity),
            lod_bias: lod_bias(world, entity),
            cull: cull_bounds(world, entity),
        }),
        skin: None,
        instanced: false,
        sim_lod: sim_lod_of(world, entity, poses),
        cloth: Some(cloth),
        instance: None,
    })
}

impl EntityItems {
    /// Whether moving the entity only moves its draws: it has nothing else that is placed.
    pub(crate) fn only_draws(&self) -> bool {
        let Self {
            draw,
            overlay: _,
            light,
            punctual,
            environment,
            fog,
            height_fog,
            camera,
            pose,
            pieces,
            effect,
            sprites,
            decal,
            fog_volume,
            instanced,
            parent,
        } = self;
        draw.as_ref().is_none_or(|d| d.cloth.is_none())
            && light.is_none()
            && punctual.is_empty()
            && (environment.is_none() && fog.is_none() && height_fog.is_none())
            && (camera.is_none() && pose.is_none() && pieces.is_none())
            && (effect.is_none() && sprites.is_empty() && decal.is_none())
            && (fog_volume.is_none() && instanced.is_none() && parent.is_none())
    }

    /// How many of each it puts in a [`RenderWorld`]; `None` when it can't be put in place: its
    /// share is joined with others' (rigid pieces), chosen among them (environment, fog), or held
    /// for editing (instances).
    pub(crate) fn takes(&self) -> Option<Rows> {
        let shared = self.pieces.is_some()
            || self.instanced.is_some()
            || (self.environment.is_some() || self.fog.is_some() || self.height_fog.is_some());
        let one = |held: bool| usize::from(held);
        (!shared).then(|| Rows {
            draws: one(self.draw.is_some()) + one(self.overlay.is_some()),
            lights: one(self.light.is_some()),
            punctual: self.punctual.len(),
            cameras: one(self.camera.is_some()),
            poses: one(self.pose.is_some()),
            effects: one(self.effect.is_some()),
            sprites: self.sprites.len(),
            decals: one(self.decal.is_some()),
            fog_volumes: one(self.fog_volume.is_some()),
        })
    }

    /// Places its draws at `matrix`.
    pub(crate) fn place_draws(&mut self, matrix: Mat4) {
        let draws = self.draw.iter_mut().chain(&mut self.overlay);
        draws.for_each(|d| d.world = matrix);
    }

    /// The render items of `entity`, whose world matrix is `matrix`.
    pub fn extract(world: &World, entity: EntityId, matrix: Mat4) -> Self {
        Self::extract_with(world, entity, matrix, None)
    }

    /// [`EntityItems::extract`] asking `poses` for poses the world doesn't hold (edit views).
    pub fn extract_with(
        world: &World,
        entity: EntityId,
        matrix: Mat4,
        poses: Option<&dyn PoseSource>,
    ) -> Self {
        Self::extract_shown(world, entity, matrix, poses, is_drawn(world, entity))
    }

    /// The items of `entity`; a hidden one (`drawn` false) keeps only its camera and parent.
    pub(crate) fn extract_shown(
        world: &World,
        entity: EntityId,
        matrix: Mat4,
        poses: Option<&dyn PoseSource>,
        drawn: bool,
    ) -> Self {
        if !drawn {
            return Self {
                camera: camera_view(world, entity, matrix),
                parent: world.get::<Parent>(entity).map(|p| p.0),
                ..Self::default()
            };
        }
        let position = matrix.transform_point3(Vec3::ZERO);
        let forward = matrix
            .transform_vector3(Vec3::NEG_Z)
            .normalize_or(Vec3::NEG_Z);
        let mut punctual = Vec::new();
        if let Some(p) = world.get::<PointLight>(entity) {
            punctual.push(PunctualLight {
                entity,
                position,
                direction: forward,
                kind: PunctualKind::Point,
                color: p.color,
                intensity_lumens: p.intensity_lumens,
                range: p.range,
                shadows: p.shadows,
                source_radius: p.source_radius,
                falloff_exponent: p.falloff_exponent,
                scales: p.scales,
            });
        }
        if let Some(s) = world.get::<SpotLight>(entity) {
            punctual.push(PunctualLight {
                entity,
                position,
                direction: forward,
                kind: PunctualKind::Spot {
                    inner: s.inner_angle.min(s.outer_angle),
                    outer: s.outer_angle,
                    eased: s.angle_attenuation,
                },
                color: s.color,
                intensity_lumens: s.intensity_lumens,
                range: s.range,
                shadows: s.shadows,
                source_radius: s.source_radius,
                falloff_exponent: s.falloff_exponent,
                scales: s.scales,
            });
        }
        let draw = cloth_draw(world, entity, matrix, poses).or_else(|| {
            world
                .get::<MeshRenderer>(entity)
                .filter(|r| !concordia_assets::is_no_mesh(&r.mesh))
                .map(|r| {
                    let representation = representation_of(world, entity);
                    DrawItem {
                        entity,
                        world: matrix,
                        represented_by: representation.as_ref().map(|(by, _)| *by),
                        kind: Arc::new(DrawKind {
                            mesh: r.mesh.clone(),
                            material: r.material.clone(),
                            cast_shadows: r.cast_shadows,
                            mobility: r.mobility,
                            representation: representation.map(|(_, r)| r),
                            params: material_params(world, entity),
                            receives_decals: receives_decals(world, entity),
                            lod_bias: lod_bias(world, entity),
                            cull: cull_bounds(world, entity),
                        }),
                        skin: pose_owner(world, entity, poses),
                        instanced: false,
                        sim_lod: sim_lod_of(world, entity, poses),
                        cloth: None,
                        instance: None,
                    }
                })
        });
        Self {
            overlay: draw.as_ref().and_then(|d| overlay_draw(world, d)),
            draw,
            instanced: instanced_items(world, entity, matrix),
            light: world
                .get::<DirectionalLight>(entity)
                .map(|light| LightView {
                    entity,
                    direction: forward,
                    light: light.clone(),
                }),
            punctual,
            environment: world.get::<Environment>(entity).cloned(),
            fog: world.get::<Fog>(entity).cloned(),
            height_fog: world.get::<HeightFog>(entity).cloned(),
            camera: camera_view(world, entity, matrix),
            pose: pose_view(world, entity, matrix, poses),
            pieces: world.get::<PieceRenderer>(entity).and_then(|r| {
                crate::PieceItems::of(entity, matrix, r, |m| {
                    piece_draw(world, entity, matrix, m, poses)
                })
            }),
            effect: concordia_sparx::engine::EffectInstance::extract(world, entity, matrix),
            sprites: concordia_render_types::sprite::SpriteItem::of(world, entity, matrix),
            decal: world.get::<Decal>(entity).map(|decal| DecalView {
                entity,
                world: matrix,
                decal: decal.clone(),
            }),
            fog_volume: world.get::<FogVolume>(entity).map(|volume| FogVolumeView {
                entity,
                world: matrix,
                volume: volume.clone(),
            }),
            parent: world.get::<Parent>(entity).map(|p| p.0),
        }
    }
}

/// `draw` again with its entity's overlay material (UE 5.1's Overlay Material): no shadow, no
/// decals; the entity's `MaterialParams` still feed it.
fn overlay_draw(world: &World, draw: &DrawItem) -> Option<DrawItem> {
    let overlay = world.get::<concordia_assets::MaterialOverlay>(draw.entity)?;
    let kind = DrawKind {
        material: overlay.material.clone(),
        cast_shadows: false,
        receives_decals: false,
        lod_bias: 1.0,
        cull: None,
        ..(*draw.kind).clone()
    };
    Some(DrawItem {
        kind: Arc::new(kind),
        ..draw.clone()
    })
}

/// `entity`'s camera at `matrix`, if it has one.
fn camera_view(world: &World, entity: EntityId, matrix: Mat4) -> Option<CameraView> {
    world.get::<Camera>(entity).map(|camera| CameraView {
        entity,
        world: matrix,
        camera: camera.clone(),
    })
}
