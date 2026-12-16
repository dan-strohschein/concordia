//! Building a [`Scene`] from a world and its assets: what the renderer would draw, read the same
//! way (world transforms, entity order, the camera rule), without depending on the renderer.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::{AssetRef, AssetSource, InstancedMesh, MeshRenderer};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3, Vec4};
use concordia_material::MaterialProgram;
use concordia_render_types::generated::GeneratedSource;
use concordia_render_types::sprite::{SpriteItem, SpriteView, Sprites, TextLayout};
use concordia_render_types::{
    Camera, Decal, DirectionalLight, Environment, Fog, HeightFog, NoDecals, PointLight, Projection,
    SpotLight, pick_camera,
};
use concordia_scene::builtin::{Activity, world_transforms};
use concordia_terra::World;

use crate::env::EnvMap;
use crate::scene::{MaterialId, MeshId, SceneBuilder};
use crate::{PathTraceError, Scene};

/// Which viewpoint to render.
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    /// A camera entity (None: the highest priority, as the renderer chooses).
    Camera(Option<concordia_core::id::EntityId>),
    /// A free viewpoint; exposure and tone mapping come from the scene's chosen camera.
    Look {
        /// Eye.
        eye: Vec3,
        /// Point looked at.
        target: Vec3,
        /// Projection.
        projection: Projection,
    },
}

/// The scene `world` shows from `view`, its assets loaded from `assets` (shader graphs see a
/// 1×1 image; [`scene_from_world_at`] names the size).
pub fn scene_from_world(
    world: &World,
    assets: &mut dyn AssetSource,
    view: &View,
) -> Result<Scene, PathTraceError> {
    scene_from_world_at(world, assets, view, None)
}

/// [`scene_from_world`] for an image of `viewport` pixels (its aspect and size reach shader
/// graphs, as the renderer's do).
pub fn scene_from_world_at(
    world: &World,
    assets: &mut dyn AssetSource,
    view: &View,
    viewport: Option<[u32; 2]>,
) -> Result<Scene, PathTraceError> {
    scene_from_world_with(world, assets, view, viewport, None)
}

/// [`scene_from_world_at`] with 3D text laid out by `text` (the UI's; without one, text is left
/// out, as the renderer leaves it out). Billboards and text face the chosen view (M21 21.19).
pub fn scene_from_world_with(
    world: &World,
    assets: &mut dyn AssetSource,
    view: &View,
    viewport: Option<[u32; 2]>,
    text: Option<&dyn TextLayout>,
) -> Result<Scene, PathTraceError> {
    let transforms = world_transforms(world);
    let activity = Activity::of(world);
    let mut builder = SceneBuilder::new();
    if let Some([w, h]) = viewport {
        builder.viewport(w, h);
    }
    let mut reader = Reader {
        builder,
        meshes: BTreeMap::new(),
        materials: BTreeMap::new(),
        textures: BTreeSet::new(),
        cameras: Vec::new(),
        sky: None,
    };
    let mut fog: Option<Fog> = None;
    let mut height_fog: Option<HeightFog> = None;
    let mut sprites = Vec::new();
    for id in world.entity_ids_sorted() {
        if !activity.is_drawn(id) {
            continue;
        }
        if fog.is_none() {
            fog = world.get::<Fog>(id).cloned();
        }
        if height_fog.is_none() {
            height_fog = world.get::<HeightFog>(id).cloned();
        }
        if reader.sky.is_none()
            && let Some(env) = world.get::<Environment>(id)
        {
            reader.sky = Some((id, env.clone()));
        }
        let Some(&placed) = transforms.get(id) else {
            continue;
        };
        reader.entity(world, assets, id, placed)?;
        sprites.extend(SpriteItem::of(world, id, placed));
    }
    if let Some((id, sky)) = reader.sky.take() {
        reader.environment(assets, id, &sky)?;
    }
    if let Some(fog) = concordia_render_types::volumetric_fog(fog.as_ref(), height_fog.as_ref()) {
        reader.builder.fog(fog)?;
    }
    if let Some(h) = &height_fog {
        reader.builder.height_fog(h)?;
    }
    let facing = reader.camera(view)?;
    reader.sprites(assets, &sprites, &facing, text)?;
    let time = world
        .resource::<concordia_terra::SimClock>()
        .map_or(0.0, |c| c.time as f32);
    reader.builder.time(time);
    reader.builder.build()
}

/// Reads entities into a builder, sharing meshes and materials used more than once.
struct Reader {
    builder: SceneBuilder,
    meshes: BTreeMap<AssetRef, MeshId>,
    materials: BTreeMap<AssetRef, MaterialId>,
    textures: BTreeSet<AssetRef>,
    cameras: Vec<(EntityId, Mat4, Camera)>,
    sky: Option<(EntityId, Environment)>,
}

impl Reader {
    /// What entity `id`, placed at `world`, adds: its mesh, lights and camera.
    fn entity(
        &mut self,
        w: &World,
        assets: &mut dyn AssetSource,
        id: EntityId,
        world: Mat4,
    ) -> Result<(), PathTraceError> {
        if let Some(draw) = w
            .get::<MeshRenderer>(id)
            .filter(|d| !concordia_assets::is_no_mesh(&d.mesh))
        {
            let mesh = self.mesh(assets, id, &draw.mesh)?;
            let material = self.material(assets, id, &draw.material)?;
            let random = concordia_material_graph::noise::object_random(id.as_uuid().as_u128());
            let params = w.get::<concordia_assets::MaterialParams>(id);
            self.builder
                .instance_with_params(mesh, world, material, random, params);
            if w.get::<NoDecals>(id).is_some() {
                self.builder.without_decals();
            }
        }
        if let Some(instanced) = w.get::<InstancedMesh>(id) {
            self.instances(w, assets, id, world, instanced)?;
        }
        if let Some(decal) = w.get::<Decal>(id) {
            let material = self.material(assets, id, &decal.material)?;
            self.builder.decal(world, decal, material)?;
        }
        let at = world.transform_point3(Vec3::ZERO);
        let forward = world.transform_vector3(Vec3::NEG_Z);
        if let Some(light) = w.get::<PointLight>(id) {
            self.builder.point_light(at, light);
        }
        if let Some(light) = w.get::<SpotLight>(id) {
            self.builder.spot_light(at, forward, light);
        }
        if let Some(light) = w.get::<DirectionalLight>(id) {
            self.builder.sun(forward, light);
        }
        if let Some(camera) = w.get::<Camera>(id) {
            self.cameras.push((id, world, camera.clone()));
        }
        Ok(())
    }

    /// An `InstancedMesh`'s drawn instances (M21 21.11), each placed, seeded, given its custom
    /// data and tinted as the renderer draws it; nothing for an invalid one (the renderer skips
    /// it too).
    fn instances(
        &mut self,
        w: &World,
        assets: &mut dyn AssetSource,
        id: EntityId,
        world: Mat4,
        instanced: &InstancedMesh,
    ) -> Result<(), PathTraceError> {
        if instanced.validate().is_err() {
            return Ok(());
        }
        let mesh = self.mesh(assets, id, &instanced.mesh)?;
        let material = self.material(assets, id, &instanced.material)?;
        let entity = id.as_uuid().as_u128();
        let own = w.get::<concordia_assets::MaterialParams>(id);
        let no_decals = w.get::<NoDecals>(id).is_some();
        for (k, inst) in instanced.drawn().iter().enumerate() {
            let seed = concordia_assets::instance_seed(entity, k as u32);
            let random = concordia_material_graph::noise::object_random(seed);
            let params = match own {
                Some(p) => concordia_assets::MaterialParams {
                    custom: inst.custom,
                    ..p.clone()
                },
                None => concordia_assets::MaterialParams {
                    custom: inst.custom,
                    ..Default::default()
                },
            };
            self.builder.instance_with_params(
                mesh,
                world * inst.matrix(),
                material,
                random,
                Some(&params),
            );
            self.builder.tint_last(Vec4::from_array(inst.color));
            if no_decals {
                self.builder.without_decals();
            }
        }
        Ok(())
    }

    fn mesh(
        &mut self,
        assets: &mut dyn AssetSource,
        id: EntityId,
        r: &AssetRef,
    ) -> Result<MeshId, PathTraceError> {
        if let Some(m) = self.meshes.get(r) {
            return Ok(*m);
        }
        let data = assets
            .mesh(r)
            .map_err(|e| PathTraceError::Mesh(format!("entity {id}: {r}: {e}")))?;
        let m = self
            .builder
            .mesh(&data)
            .map_err(|e| PathTraceError::Mesh(format!("entity {id}: {r}: {e}")))?;
        self.meshes.insert(r.clone(), m);
        Ok(m)
    }

    fn material(
        &mut self,
        assets: &mut dyn AssetSource,
        id: EntityId,
        r: &AssetRef,
    ) -> Result<MaterialId, PathTraceError> {
        if let Some(m) = self.materials.get(r) {
            return Ok(*m);
        }
        let data = assets
            .material(r)
            .map_err(|e| PathTraceError::Material(format!("entity {id}: {r}: {e}")))?;
        let m = self
            .builder
            .material(&data)
            .map_err(|e| PathTraceError::Material(format!("entity {id}: {r}: {e}")))?;
        self.materials.insert(r.clone(), m);
        let program = MaterialProgram::compile(&data)
            .map_err(|e| PathTraceError::Material(format!("entity {id}: {r}: {e}")))?;
        for t in program.sampled_textures().chain(program.ramp_textures()) {
            self.texture(assets, id, r, t)?;
        }
        Ok(m)
    }

    /// The environment: its map lights, or its Sky-domain material is the sky (M21 21.17).
    /// With both, the material is what escaped rays see and the map is left out (the renderer
    /// draws the material and lights with the map: the tracer has one sky).
    fn environment(
        &mut self,
        assets: &mut dyn AssetSource,
        id: EntityId,
        sky: &Environment,
    ) -> Result<(), PathTraceError> {
        if let Some(r) = sky.sky_material() {
            let material = self.material(assets, id, r)?;
            self.background(sky);
            return self
                .builder
                .sky_material(material, sky.intensity, sky.skybox);
        }
        let texture = assets
            .texture(&sky.map)
            .map_err(|e| PathTraceError::Environment(format!("{}: {e}", sky.map)))?;
        let pixels = texture
            .linear_rgb()
            .map_err(|e| PathTraceError::Environment(format!("{}: {e}", sky.map)))?;
        let map = EnvMap::new(texture.width, texture.height, &pixels, sky.intensity)?;
        self.builder.environment_with_background(map, sky.skybox);
        self.background(sky);
        Ok(())
    }

    /// A solid background drawn instead of the sky (M21 21.44), in radiance.
    fn background(&mut self, sky: &Environment) {
        if let Some(c) = sky.background {
            self.builder
                .background(concordia_core::math::Vec3::from_array(c) * sky.intensity);
        }
    }

    /// Adds texture `t` of material `material` (once).
    fn texture(
        &mut self,
        assets: &mut dyn AssetSource,
        id: EntityId,
        material: &AssetRef,
        t: &AssetRef,
    ) -> Result<(), PathTraceError> {
        if !self.textures.insert(t.clone()) {
            return Ok(());
        }
        let what = |e: &dyn std::fmt::Display| {
            PathTraceError::Texture(format!("entity {id}: {material}: {t}: {e}"))
        };
        let data = assets.texture(t).map_err(|e| what(&e))?;
        self.builder.texture(t.clone(), &data).map_err(|e| what(&e))
    }

    /// `items` as instances facing `view`, their generated assets in front of `assets`; invalid
    /// ones (and text without a layout) are left out, as the renderer leaves them out.
    fn sprites(
        &mut self,
        assets: &mut dyn AssetSource,
        items: &[SpriteItem],
        view: &SpriteView,
        text: Option<&dyn TextLayout>,
    ) -> Result<(), PathTraceError> {
        let mut placed = Sprites::default();
        for item in items {
            // Left out as the renderer leaves it out (it logs why).
            let _ = placed.add(item, view, text);
        }
        let mut source = GeneratedSource {
            generated: &placed.generated,
            inner: assets,
        };
        for d in &placed.draws {
            let mesh = self.mesh(&mut source, d.entity, &d.mesh)?;
            let material = self.material(&mut source, d.entity, &d.material)?;
            let random =
                concordia_material_graph::noise::object_random(d.entity.as_uuid().as_u128());
            self.builder
                .instance_with_params(mesh, d.world, material, random, None);
        }
        Ok(())
    }

    /// Sets the builder's camera from `view` (the renderer's rule for which camera); returns the
    /// view sprites face.
    fn camera(&mut self, view: &View) -> Result<SpriteView, PathTraceError> {
        let requested = match view {
            View::Camera(id) => *id,
            View::Look { .. } => None,
        };
        let keys = self.cameras.iter().map(|(id, _, c)| (*id, c.priority));
        let chosen =
            pick_camera(keys, requested).and_then(|id| self.cameras.iter().find(|c| c.0 == id));
        let (world, camera) = match (view, chosen) {
            (View::Camera(_), Some((_, world, camera))) => (*world, camera.clone()),
            (View::Camera(_), None) => return Err(PathTraceError::NoCamera),
            (
                View::Look {
                    eye,
                    target,
                    projection,
                },
                scene,
            ) => {
                let mut camera = scene.map(|c| c.2.clone()).unwrap_or_default();
                camera.projection = *projection;
                (look(*eye, *target)?, camera)
            }
        };
        self.builder.camera(world, &camera);
        Ok(SpriteView {
            camera: world,
            perspective: matches!(camera.projection, Projection::Perspective { .. }),
        })
    }
}

/// Camera → world for an eye looking at `target` (Y up; −Z forward).
fn look(eye: Vec3, target: Vec3) -> Result<Mat4, PathTraceError> {
    let forward = (target - eye).normalize_or_zero();
    if forward == Vec3::ZERO || !eye.is_finite() {
        return Err(PathTraceError::Settings(format!(
            "view eye {eye} and target {target} must differ"
        )));
    }
    let up = if forward.y.abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let right = forward.cross(up).normalize();
    Ok(Mat4::from_cols(
        right.extend(0.0),
        right.cross(forward).extend(0.0),
        (-forward).extend(0.0),
        eye.extend(1.0),
    ))
}

/// Every asset `world` draws with: meshes, materials (decals' too) and sky textures (sorted, no
/// repeats).
pub fn asset_refs(world: &World) -> Vec<(AssetKind, AssetRef)> {
    let mut refs = std::collections::BTreeSet::new();
    for id in world.entity_ids_sorted() {
        if let Some(draw) = world.get::<MeshRenderer>(id) {
            refs.insert((AssetKind::Mesh, draw.mesh.clone()));
            refs.insert((AssetKind::Material, draw.material.clone()));
        }
        if let Some(env) = world.get::<Environment>(id) {
            refs.insert((AssetKind::Texture, env.map.clone()));
            if let Some(m) = env.sky_material() {
                refs.insert((AssetKind::Material, m.clone()));
            }
        }
        for item in SpriteItem::of(world, id, Mat4::IDENTITY) {
            refs.extend(item.sourced_refs().into_iter().filter_map(|(kind, r)| {
                let kind = match kind {
                    concordia_assets::AssetKind::Mesh => AssetKind::Mesh,
                    concordia_assets::AssetKind::Material => AssetKind::Material,
                    concordia_assets::AssetKind::Texture => AssetKind::Texture,
                    _ => return None,
                };
                Some((kind, r))
            }));
        }
        if let Some(decal) = world.get::<Decal>(id) {
            refs.insert((AssetKind::Material, decal.material.clone()));
        }
    }
    refs.into_iter().collect()
}

/// The kind of an asset a world draws with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AssetKind {
    /// A mesh.
    Mesh,
    /// A material.
    Material,
    /// A texture.
    Texture,
}

/// Assets loaded ahead of time (so a world and the asset database needn't be borrowed together).
#[derive(Debug, Default)]
pub struct LoadedAssets {
    meshes: BTreeMap<AssetRef, Result<concordia_assets::MeshData, String>>,
    materials: BTreeMap<AssetRef, Result<concordia_assets::Material, String>>,
    textures: BTreeMap<AssetRef, Result<concordia_assets::TextureData, String>>,
}

impl LoadedAssets {
    /// Loads `refs` from `source`, keeping each failure to report when the scene asks for it.
    pub fn load(refs: &[(AssetKind, AssetRef)], source: &mut dyn AssetSource) -> Self {
        let mut out = Self::default();
        let mut sampled = Vec::new();
        for (kind, r) in refs {
            match kind {
                AssetKind::Mesh => {
                    out.meshes.insert(r.clone(), source.mesh(r));
                }
                AssetKind::Material => {
                    let material = source.material(r);
                    if let Ok(Ok(program)) = material.as_ref().map(MaterialProgram::compile) {
                        sampled.extend(
                            program
                                .sampled_textures()
                                .chain(program.ramp_textures())
                                .cloned(),
                        );
                    }
                    out.materials.insert(r.clone(), material);
                }
                AssetKind::Texture => {
                    out.textures.insert(r.clone(), source.texture(r));
                }
            }
        }
        for t in sampled {
            if let std::collections::btree_map::Entry::Vacant(slot) = out.textures.entry(t) {
                let data = source.texture(slot.key());
                slot.insert(data);
            }
        }
        out
    }
}

fn loaded<T: Clone>(
    map: &BTreeMap<AssetRef, Result<T, String>>,
    r: &AssetRef,
) -> Result<T, String> {
    map.get(r)
        .cloned()
        .unwrap_or_else(|| Err(format!("{r} was not loaded")))
}

impl AssetSource for LoadedAssets {
    fn mesh(&mut self, r: &AssetRef) -> Result<concordia_assets::MeshData, String> {
        loaded(&self.meshes, r)
    }
    fn material(&mut self, r: &AssetRef) -> Result<concordia_assets::Material, String> {
        loaded(&self.materials, r)
    }
    fn texture(&mut self, r: &AssetRef) -> Result<concordia_assets::TextureData, String> {
        loaded(&self.textures, r)
    }
}
