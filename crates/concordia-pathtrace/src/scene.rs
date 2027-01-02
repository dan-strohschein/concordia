//! A scene the tracer can render: meshes (BVH plus corner normals), materials compiled to
//! closure programs, instances, lights by the engine's definitions, the sky, emitting triangles
//! and the camera. Backend-neutral: the CPU backend reads it now, the GPU backend in 4.1b3.

use std::collections::BTreeMap;

use concordia_assets::{
    AlphaMode, AssetRef, Material, MaterialParams, MeshData, TextureData, instance_block,
};
use concordia_core::math::{Mat3, Mat4, Vec2, Vec3, Vec4};
use concordia_material::uv::{UvPoint, sample_slot};
use concordia_material::{MaterialProgram, TextureSlot};
use concordia_material_graph::{
    INSTANCE_ROWS, SceneReads, ShaderIn, ShaderProgram, instance_rows_of,
};
use concordia_render_types::{
    Camera, DirectionalLight, Fog, HeightFog, LightScales, PointLight, Projection, SpotCone,
    SpotLight, Tonemap, candela, near_reach,
};

use crate::PathTraceError;
use crate::accel::{Accel, Instance};
use crate::bvh::Bvh;
use crate::env::EnvMap;
use crate::geometry::Triangle;
use crate::texture::SceneTexture;

/// A mesh added to a [`SceneBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeshId(u32);

/// A material added to a [`SceneBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaterialId(pub(crate) u32);

/// A light, in world space, by the engine's definitions (`concordia-render-types`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Light {
    /// Point light: intensity (cd × color), falloff windowed to zero at `range`.
    Point {
        /// Position.
        position: Vec3,
        /// Luminous intensity × color.
        intensity: Vec3,
        /// Range.
        range: f32,
        /// Radius of the emitting sphere (0: a point; M4 4.7d).
        radius: f32,
        /// What its shadows skip beside it (`LocalShadowSettings::ray_near`; M7).
        near: f32,
        /// The distance falloff's exponent (2: inverse square; M21 21.81).
        falloff: f32,
        /// Its indirect, specular and volumetric strengths (M21 21.81).
        scales: LightScales,
    },
    /// Spot light: a point light inside a cone around `axis`.
    Spot {
        /// Position.
        position: Vec3,
        /// Where the cone points (unit).
        axis: Vec3,
        /// Luminous intensity × color.
        intensity: Vec3,
        /// Range.
        range: f32,
        /// The cone.
        cone: SpotCone,
        /// Radius of the emitting sphere (0: a point; M4 4.7d).
        radius: f32,
        /// What its shadows skip beside it (`LocalShadowSettings::ray_near`; M7).
        near: f32,
        /// The distance falloff's exponent (2: inverse square; M21 21.81).
        falloff: f32,
        /// Its indirect, specular and volumetric strengths (M21 21.81).
        scales: LightScales,
    },
    /// The sun: parallel light travelling along `travel` (unit).
    Sun {
        /// Direction the light travels.
        travel: Vec3,
        /// Illuminance (lux) × color.
        illuminance: Vec3,
        /// Angular radius of the disc in radians (0: a hard sun; M4 4.7d).
        angular_radius: f32,
        /// Its indirect, specular and volumetric strengths (M21 21.81).
        scales: LightScales,
    },
}

impl Light {
    /// How far from it along `l` things cast no shadow (m; the sun: 0).
    pub(crate) fn near_reach(&self, l: Vec3) -> f32 {
        match *self {
            Self::Point { near, .. } => near_reach(near, l, Vec3::ZERO),
            Self::Spot { near, axis, .. } => near_reach(near, l, axis),
            Self::Sun { .. } => 0.0,
        }
    }

    /// The light's colour × intensity before distance and cone falloff, and whether it is
    /// directional (M21 21.16: what a light model sees as its colour).
    pub fn color(&self) -> (Vec3, bool) {
        match *self {
            Self::Point { intensity, .. } | Self::Spot { intensity, .. } => (intensity, false),
            Self::Sun { illuminance, .. } => (illuminance, true),
        }
    }

    /// Its indirect, specular and volumetric strengths (M21 21.81; Unreal's Indirect Lighting
    /// Intensity, Specular Scale and Volumetric Scattering Intensity).
    pub fn scales(&self) -> LightScales {
        match *self {
            Self::Point { scales, .. } | Self::Spot { scales, .. } | Self::Sun { scales, .. } => {
                scales
            }
        }
    }
}

/// An instance as added: placement, material, random value, per-instance rows and whether it
/// takes decals.
type PendingInstance = (Instance, u32, f32, [[f32; 4]; INSTANCE_ROWS], bool, Vec4);

/// A material as the tracer uses it.
#[derive(Debug, Clone)]
pub struct SceneMaterial {
    /// The material as authored (the GPU backend encodes it as shader rows).
    pub source: Material,
    /// The closure program (`concordia-material`).
    pub program: MaterialProgram,
    /// Alpha handling.
    pub alpha: AlphaMode,
    /// Unlit: shows its albedo and emission, reflects nothing.
    pub unlit: bool,
    /// Emission in nits (ADR-0102), as the renderer reads it.
    pub emission: Vec3,
    /// GGX alphas of its slabs (for sampling directions).
    pub lobes: Vec<f32>,
    /// Whether shading applies textures at each hit (`MaterialProgram::samples_textures`).
    pub textured: bool,
    /// What its shader graph reads of the scene behind it (M21 21.15; translucent materials only,
    /// as the renderer gives no other a scene).
    pub scene_reads: SceneReads,
}

/// One emitting triangle in world space, for light sampling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Emitter {
    /// Corners.
    pub v: [Vec3; 3],
    /// Area.
    pub area: f32,
    /// Instance it belongs to.
    pub instance: u32,
    /// Triangle of the instance's mesh (for its texture coordinates).
    pub prim: u32,
}

/// The camera: world placement (scale removed), projection, exposure and tone mapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraSetup {
    /// Camera → world.
    pub world: Mat4,
    /// Projection.
    pub projection: Projection,
    /// Multiplier from radiance to display (`Camera::exposure`).
    pub exposure: f32,
    /// Tone mapping.
    pub tonemap: Tonemap,
    /// What camera rays that miss show when the sky isn't drawn (display-referred, linear).
    pub clear: Vec3,
}

/// What shader graphs read of the camera and the image, as the renderer's `Frame` holds it: the
/// view, its inverse, the projection and its inverse, and the viewport in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewInputs {
    /// World to view.
    pub view: Mat4,
    /// View to world.
    pub inv_view: Mat4,
    /// View to clip (reverse-Z).
    pub projection: Mat4,
    /// Clip to view.
    pub inv_projection: Mat4,
    /// The image's size in pixels.
    pub viewport: [f32; 2],
}

impl ViewInputs {
    /// `camera` drawn at `viewport` pixels (each at least 1; a projection that can't be made
    /// reads as the identity).
    pub fn of(camera: &CameraSetup, viewport: [u32; 2]) -> Self {
        let [w, h] = viewport.map(|v| v.max(1) as f32);
        let view = concordia_render_types::view_matrix(&camera.world);
        let projection = camera.projection.matrix(w / h).unwrap_or(Mat4::IDENTITY);
        Self {
            view,
            inv_view: view.inverse(),
            projection,
            inv_projection: projection.inverse(),
            viewport: [w, h],
        }
    }

    /// `input` with these and an instance's `model` matrix and `normals` (its normal matrix).
    pub fn fill(&self, input: ShaderIn, model: Mat4, normals: Mat3) -> ShaderIn {
        ShaderIn {
            model: model.to_cols_array_2d(),
            model_normal: normals.to_cols_array_2d(),
            view_matrix: self.view.to_cols_array_2d(),
            inv_view_matrix: self.inv_view.to_cols_array_2d(),
            projection: self.projection.to_cols_array_2d(),
            inv_projection: self.inv_projection.to_cols_array_2d(),
            viewport: self.viewport,
            ..input
        }
    }
}

/// Per-instance shading data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InstanceShading {
    /// Material index.
    pub material: u32,
    /// Object → world for normals (inverse transpose).
    pub normals: Mat3,
    /// The object's random number in [0, 1) (shader graphs' `input.random`).
    pub random: f32,
    /// Its per-instance block (custom data, then per-instance parameters; M21 21.10), zero when
    /// its material reads none.
    pub instance: [[f32; 4]; INSTANCE_ROWS],
    /// Decals project onto it (M21 21.18; false for a `NoDecals` entity or a translucent
    /// material).
    pub receives_decals: bool,
    /// Its instance colour, multiplying the vertex colour (an instanced mesh's; white
    /// otherwise, M21 21.11).
    pub color: Vec4,
}

/// A built scene.
#[derive(Debug, Clone)]
pub struct Scene {
    /// Geometry.
    pub accel: Accel,
    /// Corner normals per mesh, per triangle (object space).
    pub normals: Vec<Vec<[Vec3; 3]>>,
    /// Corner texture coordinates per mesh, per triangle (empty for a mesh without them).
    pub uvs: Vec<Vec<[Vec2; 3]>>,
    /// Corner second-set texture coordinates per mesh, per triangle (empty for a mesh without
    /// them: the first set stands in; M5 5.0).
    pub uv1s: Vec<Vec<[Vec2; 3]>>,
    /// Corner vertex colours per mesh, per triangle (empty for a mesh without them: white stands
    /// in; M21 21.13).
    pub colors: Vec<Vec<[Vec4; 3]>>,
    /// Textures, in the order materials' rows index them.
    pub textures: Vec<SceneTexture>,
    /// Each texture's index in `textures`.
    pub texture_ids: BTreeMap<AssetRef, u32>,
    /// Per instance.
    pub instances: Vec<InstanceShading>,
    /// Materials.
    pub materials: Vec<SceneMaterial>,
    /// Punctual lights and the sun.
    pub lights: Vec<Light>,
    /// Emitting triangles and their cumulative area weights (0 to 1).
    pub emitters: Vec<Emitter>,
    /// Cumulative selection weights of `emitters`.
    pub emitter_cdf: Vec<f32>,
    /// The sky, if any (with a sky material, the table baked from it: sampling only).
    pub environment: Option<EnvMap>,
    /// The sky material escaped rays see (M21 21.17), if any.
    pub sky: Option<crate::sky::SceneSky>,
    /// Whether camera rays that miss see the sky (`Environment::skybox`) or the clear color.
    pub sky_visible: bool,
    /// The camera.
    pub camera: CameraSetup,
    /// Fog between the camera and what it sees, if any (M9 9.8a2).
    pub fog: Option<Fog>,
    /// Height fog over what the camera sees (M21 21.44), if any.
    pub height_fog: Option<HeightFog>,
    /// A solid background camera rays that miss see instead of the sky (radiance; M21 21.44).
    pub background: Option<Vec3>,
    /// Simulated seconds (shader graphs' `input.time`).
    pub time: f32,
    /// What shader graphs read of the camera and the image (`SceneBuilder::viewport`).
    pub view: ViewInputs,
    /// Decals, lowest order first (M21 21.18).
    pub decals: Vec<crate::decal::SceneDecal>,
}

/// A mesh's BVH with its corner normals, both sets of texture coordinates and its vertex colours
/// per triangle.
type BuiltMesh = (Bvh, Vec<[Vec3; 3]>, [Vec<[Vec2; 3]>; 2], Vec<[Vec4; 3]>);

/// Collects a scene, validating as it goes.
#[derive(Debug, Default)]
pub struct SceneBuilder {
    meshes: Vec<BuiltMesh>,
    /// Each mesh's streams, for instances whose material offsets its vertices (M21 21.13).
    sources: Vec<MeshData>,
    textures: Vec<SceneTexture>,
    texture_ids: BTreeMap<AssetRef, u32>,
    materials: Vec<SceneMaterial>,
    instances: Vec<PendingInstance>,
    lights: Vec<Light>,
    environment: Option<(EnvMap, bool)>,
    /// The sky material, its intensity and whether it is seen behind everything (M21 21.17).
    sky: Option<(MaterialId, f32, bool)>,
    camera: Option<CameraSetup>,
    fog: Option<Fog>,
    height_fog: Option<HeightFog>,
    background: Option<Vec3>,
    time: f32,
    viewport: Option<[u32; 2]>,
    pub(crate) decals: Vec<crate::decal::SceneDecal>,
}

impl SceneBuilder {
    /// An empty scene.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a triangle mesh (positions and indices; missing normals are flat).
    pub fn mesh(&mut self, mesh: &MeshData) -> Result<MeshId, PathTraceError> {
        self.meshes.push(built(mesh)?);
        self.sources.push(crate::displace::traced_streams(mesh));
        Ok(MeshId(self.meshes.len() as u32 - 1))
    }

    /// Adds texture `r` for materials to sample.
    pub fn texture(&mut self, r: AssetRef, data: &TextureData) -> Result<(), PathTraceError> {
        let texture =
            SceneTexture::new(data).map_err(|e| PathTraceError::Texture(format!("{r}: {e}")))?;
        match self.texture_ids.get(&r) {
            Some(&i) => self.textures[i as usize] = texture,
            None => {
                self.texture_ids.insert(r, self.textures.len() as u32);
                self.textures.push(texture);
            }
        }
        Ok(())
    }

    /// Adds a material.
    pub fn material(&mut self, material: &Material) -> Result<MaterialId, PathTraceError> {
        let program = MaterialProgram::compile(material)
            .map_err(|e| PathTraceError::Material(e.to_string()))?;
        let lobes = lobes(&program);
        let emission = program.unlit().emissive;
        let textured = program.samples_textures();
        let scene_reads = match material.alpha_mode.is_translucent() {
            true => program.shader().map(ShaderProgram::scene_reads),
            false => None,
        }
        .unwrap_or_default();
        self.materials.push(SceneMaterial {
            source: material.clone(),
            program,
            alpha: material.alpha_mode,
            unlit: material.unlit,
            emission,
            lobes,
            textured,
            scene_reads,
        });
        Ok(MaterialId(self.materials.len() as u32 - 1))
    }

    /// Places `mesh` at `world` with `material`.
    pub fn instance(&mut self, mesh: MeshId, world: Mat4, material: MaterialId) {
        self.instance_with(mesh, world, material, 0.0);
    }

    /// [`Self::instance`] with the object's random number (`object_random` of its entity).
    pub fn instance_with(&mut self, mesh: MeshId, world: Mat4, material: MaterialId, random: f32) {
        self.instance_with_params(mesh, world, material, random, None);
    }

    /// [`Self::instance_with`] with the entity's per-instance material parameters (M21 21.10;
    /// values that don't fit the material keep its defaults, as the renderer draws them).
    pub fn instance_with_params(
        &mut self,
        mesh: MeshId,
        world: Mat4,
        material: MaterialId,
        random: f32,
        params: Option<&MaterialParams>,
    ) {
        let block = self
            .materials
            .get(material.0 as usize)
            .and_then(|m| m.program.shader())
            .map(|program| instance_block(params, program))
            .unwrap_or_default();
        self.instances.push((
            Instance {
                mesh: mesh.0,
                world,
            },
            material.0,
            random,
            instance_rows_of(&block),
            true,
            Vec4::ONE,
        ));
    }

    /// Gives the last instance added an instance colour (an instanced mesh's, M21 21.11).
    pub fn tint_last(&mut self, color: Vec4) {
        if let Some(last) = self.instances.last_mut() {
            last.5 = color;
        }
    }

    /// Keeps decals off the last instance added (`NoDecals`, M21 21.18).
    pub fn without_decals(&mut self) {
        if let Some(last) = self.instances.last_mut() {
            last.4 = false;
        }
    }

    /// Material `id`, if added.
    pub(crate) fn material_of(&self, id: MaterialId) -> Option<&SceneMaterial> {
        self.materials.get(id.0 as usize)
    }

    /// Sets the simulated seconds shader graphs see.
    pub fn time(&mut self, seconds: f32) {
        self.time = if seconds.is_finite() { seconds } else { 0.0 };
    }

    /// Sets the image size shader graphs see (their projection's aspect and viewport; 1×1
    /// unless set). Set it to the size the scene is rendered at.
    pub fn viewport(&mut self, width: u32, height: u32) {
        self.viewport = Some([width, height]);
    }

    /// A point light at `position`.
    pub fn point_light(&mut self, position: Vec3, light: &PointLight) {
        self.lights.push(Light::Point {
            position,
            intensity: Vec3::from_array(light.color) * candela(light.intensity_lumens),
            range: light.range,
            radius: light.source_radius.max(0.0),
            near: light.shadows.map_or(0.0, |s| s.ray_near(None)),
            falloff: light.falloff_exponent,
            scales: light.scales,
        });
    }

    /// A spot light at `position` pointing along `axis`.
    pub fn spot_light(&mut self, position: Vec3, axis: Vec3, light: &SpotLight) {
        self.lights.push(Light::Spot {
            position,
            axis: axis.normalize_or(Vec3::NEG_Z),
            intensity: Vec3::from_array(light.color) * candela(light.intensity_lumens),
            range: light.range,
            cone: SpotCone::of(
                light.inner_angle,
                light.outer_angle,
                light.angle_attenuation,
            ),
            radius: light.source_radius.max(0.0),
            near: light
                .shadows
                .map_or(0.0, |s| s.ray_near(Some(light.outer_angle))),
            falloff: light.falloff_exponent,
            scales: light.scales,
        });
    }

    /// The sun, its light travelling along `travel`.
    pub fn sun(&mut self, travel: Vec3, light: &DirectionalLight) {
        self.lights.push(Light::Sun {
            travel: travel.normalize_or(Vec3::NEG_Y),
            illuminance: Vec3::from_array(light.color) * light.illuminance_lux,
            angular_radius: light.angular_radius.max(0.0),
            scales: light.scales,
        });
    }

    /// The sky, also seen behind everything.
    pub fn environment(&mut self, environment: EnvMap) {
        self.environment_with_background(environment, true);
    }

    /// The sky; `visible` false lights the scene but shows the camera's clear color behind it.
    pub fn environment_with_background(&mut self, environment: EnvMap, visible: bool) {
        self.environment = Some((environment, visible));
    }

    /// A Sky-domain material as the sky (M21 21.17), scaled by `intensity`; `visible` as for
    /// [`Self::environment_with_background`]. It replaces any environment map: build bakes its
    /// sampling table.
    pub fn sky_material(
        &mut self,
        material: MaterialId,
        intensity: f32,
        visible: bool,
    ) -> Result<(), PathTraceError> {
        if !(intensity.is_finite() && intensity >= 0.0) {
            return Err(PathTraceError::Environment(format!(
                "sky intensity {intensity}"
            )));
        }
        if self.materials.get(material.0 as usize).is_none() {
            return Err(PathTraceError::Material(format!(
                "sky material {} is not in the scene",
                material.0
            )));
        }
        self.sky = Some((material, intensity, visible));
        Ok(())
    }

    /// Fog between the camera and what it sees (refused when out of range).
    pub fn fog(&mut self, fog: &Fog) -> Result<(), PathTraceError> {
        fog.validate().map_err(PathTraceError::Fog)?;
        self.fog = Some(fog.clone());
        Ok(())
    }

    /// Height fog over what the camera sees (M21 21.44; refused when out of range).
    pub fn height_fog(&mut self, fog: &HeightFog) -> Result<(), PathTraceError> {
        fog.validate().map_err(PathTraceError::Fog)?;
        self.height_fog = Some(fog.clone());
        Ok(())
    }

    /// A solid background radiance camera rays that miss see instead of the sky (M21 21.44).
    pub fn background(&mut self, radiance: Vec3) {
        self.background = Some(radiance);
    }

    /// The camera at `world` (its −Z looks into the scene; scale is ignored).
    pub fn camera(&mut self, world: Mat4, camera: &Camera) {
        let (_, rotation, translation) = world.to_scale_rotation_translation();
        self.camera = Some(CameraSetup {
            world: Mat4::from_rotation_translation(rotation, translation),
            projection: camera.projection,
            exposure: camera.exposure(),
            tonemap: camera.tonemap,
            clear: Vec3::new(camera.clear[0], camera.clear[1], camera.clear[2]),
        });
    }

    /// The scene.
    pub fn build(mut self) -> Result<Scene, PathTraceError> {
        let camera = self.camera.ok_or(PathTraceError::NoCamera)?;
        let view = ViewInputs::of(&camera, self.viewport.unwrap_or([1, 1]));
        self.displace(camera.world.w_axis.truncate(), view)?;
        let sky = self.bake_sky(camera.world.w_axis.truncate())?;
        let (mut bvhs, mut normals, mut uvs, mut uv1s, mut colors) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (bvh, n, [uv0, uv1], color) in self.meshes {
            bvhs.push(bvh);
            normals.push(n);
            uvs.push(uv0);
            uv1s.push(uv1);
            colors.push(color);
        }
        let instances: Vec<Instance> = self.instances.iter().map(|(i, ..)| *i).collect();
        let shading: Vec<InstanceShading> = self
            .instances
            .iter()
            .map(
                |(i, m, random, instance, receives, color)| InstanceShading {
                    color: *color,
                    material: *m,
                    normals: Mat3::from_mat4(i.world).inverse().transpose(),
                    random: *random,
                    instance: *instance,
                    receives_decals: *receives && self.materials[*m as usize].alpha.takes_decals(),
                },
            )
            .collect();
        let emitters = emitters(&bvhs, &instances, &shading, &self.materials);
        let emitter_cdf = cumulative(emitters.iter().map(|e| e.area));
        Ok(Scene {
            accel: Accel::build(bvhs, instances),
            normals,
            uvs,
            uv1s,
            colors,
            textures: self.textures,
            texture_ids: self.texture_ids,
            instances: shading,
            materials: self.materials,
            lights: self.lights,
            emitters,
            emitter_cdf,
            sky_visible: self.environment.as_ref().is_some_and(|(_, v)| *v),
            environment: self.environment.map(|(e, _)| e),
            sky,
            camera,
            fog: self.fog,
            height_fog: self.height_fog,
            background: self.background,
            time: self.time,
            view,
            decals: self.decals,
        })
    }
}

impl SceneBuilder {
    /// The sky material seen from `eye` and the environment table baked from it.
    fn bake_sky(&mut self, eye: Vec3) -> Result<Option<crate::sky::SceneSky>, PathTraceError> {
        let Some((material, intensity, visible)) = self.sky else {
            return Ok(None);
        };
        let sky = crate::sky::SceneSky {
            material,
            input: crate::sky::sky_input(&self.lights, eye, self.time),
            intensity,
        };
        let (textures, ids) = (&self.textures, &self.texture_ids);
        let table = crate::sky::sky_table(&self.materials[material.0 as usize], &sky, &|r| {
            ids.get(r).map(|&i| textures[i as usize].clone())
        })?;
        self.environment = Some((table, visible));
        Ok(Some(sky))
    }

    /// Gives each instance whose material offsets its vertices its own displaced mesh, at the
    /// scene's time (M21 21.13).
    fn displace(&mut self, eye: Vec3, view: ViewInputs) -> Result<(), PathTraceError> {
        for k in 0..self.instances.len() {
            let (instance, material, random, rows, ..) = self.instances[k];
            let program = &self.materials[material as usize].program;
            let at = crate::displace::OffsetInputs {
                time: self.time,
                random,
                instance: rows,
                eye,
                view,
            };
            let source = &self.sources[instance.mesh as usize];
            if let Some(moved) = crate::displace::displaced(source, instance.world, program, at) {
                self.meshes.push(built(&moved)?);
                self.instances[k].0.mesh = self.meshes.len() as u32 - 1;
            }
        }
        Ok(())
    }
}

/// A mesh's BVH, corner normals, corner UVs and corner colours (missing normals are flat).
fn built(mesh: &MeshData) -> Result<BuiltMesh, PathTraceError> {
    let bad = |m: String| Err(PathTraceError::Mesh(m));
    if !mesh.indices.len().is_multiple_of(3) {
        return bad(format!(
            "{} indices is not a triangle list",
            mesh.indices.len()
        ));
    }
    let n = mesh.positions.len();
    if mesh.indices.iter().any(|&i| i as usize >= n) {
        return bad(format!("an index is past the {n} positions"));
    }
    if mesh.positions.iter().flatten().any(|c| !c.is_finite()) {
        return bad("positions must be finite".into());
    }
    let smooth = mesh.normals.len() == n;
    let uvs = [&mesh.uv0, &mesh.uv1].map(|set| corners(set, &mesh.indices, n, Vec2::from_array));
    let colors = corners(&mesh.colors, &mesh.indices, n, Vec4::from_array);
    let (mut triangles, mut normals) = (Vec::new(), Vec::new());
    for t in mesh.indices.as_chunks::<3>().0 {
        let v = [0, 1, 2].map(|k| Vec3::from_array(mesh.positions[t[k] as usize]));
        let flat = (v[1] - v[0]).cross(v[2] - v[0]).normalize_or_zero();
        normals.push([0, 1, 2].map(|k| {
            if smooth {
                Vec3::from_array(mesh.normals[t[k] as usize]).normalize_or(flat)
            } else {
                flat
            }
        }));
        triangles.push(Triangle { v });
    }
    Ok((Bvh::build(&triangles), normals, uvs, colors))
}

/// GGX alphas of a program's slabs (roughness clamped like the shader's).
pub(crate) fn lobes(program: &MaterialProgram) -> Vec<f32> {
    program
        .slabs()
        .iter()
        .map(|(_, s)| {
            let r = s.roughness.clamp(0.045, 1.0);
            r * r
        })
        .collect()
}

impl Scene {
    /// Whether some material reads the scene behind it (M21 21.15; only the CPU tracer traces
    /// what is behind, so `render` takes such scenes there).
    pub fn reads_scene(&self) -> bool {
        self.materials.iter().any(|m| m.scene_reads.any())
    }

    /// Whether the scene needs the CPU tracer for M21 21.44's raster-style terms (height fog
    /// composited over the camera's view, a solid background): the GPU kernel has neither.
    pub fn needs_cpu_view_terms(&self) -> bool {
        self.height_fog.is_some() || self.background.is_some()
    }

    /// The fog, when it has any density.
    pub fn active_fog(&self) -> Option<&Fog> {
        self.fog.as_ref().filter(|f| f.density > 0.0)
    }

    /// Texture coordinates on triangle `prim` of mesh `mesh` at barycentrics (u, w) of corners 1
    /// and 2 (zero for a mesh without them).
    pub fn uv(&self, mesh: u32, prim: u32, u: f32, w: f32) -> Vec2 {
        interpolate(&self.uvs, mesh, prim, u, w).unwrap_or(Vec2::ZERO)
    }

    /// The second set's coordinates at the same point (the first set's for a mesh without it).
    pub fn uv1(&self, mesh: u32, prim: u32, u: f32, w: f32) -> Vec2 {
        interpolate(&self.uv1s, mesh, prim, u, w).unwrap_or_else(|| self.uv(mesh, prim, u, w))
    }

    /// The vertex colour at the same point (white for a mesh without colours; M21 21.13).
    pub fn color(&self, mesh: u32, prim: u32, u: f32, w: f32) -> Vec4 {
        interpolate(&self.colors, mesh, prim, u, w).unwrap_or(Vec4::ONE)
    }

    /// Where instance `instance`'s triangle `prim` is at barycentrics (u, w), for reading its
    /// textures: both UV sets, and position and normal in world and object space (M5 5.0).
    pub fn uv_point(&self, instance: u32, prim: u32, u: f32, w: f32) -> UvPoint {
        let placed = &self.accel.instances()[instance as usize];
        let mesh = placed.mesh;
        let tri = self.accel.meshes()[mesh as usize].triangles()[prim as usize];
        let b = [1.0 - u - w, u, w];
        let object = tri.v[0] * b[0] + tri.v[1] * b[1] + tri.v[2] * b[2];
        let corners = self.normals[mesh as usize][prim as usize];
        let object_normal = corners[0] * b[0] + corners[1] * b[1] + corners[2] * b[2];
        UvPoint {
            uv0: self.uv(mesh, prim, u, w),
            uv1: self.uv1(mesh, prim, u, w),
            world: placed.world.transform_point3(object),
            world_normal: self.instances[instance as usize].normals * object_normal,
            object,
            object_normal,
            color: self.color(mesh, prim, u, w) * self.instances[instance as usize].color,
        }
    }

    /// Texture `r` at `uv` (None if the scene doesn't have it: the factor alone applies).
    pub fn texel(&self, r: &AssetRef, uv: Vec2) -> Option<[f32; 4]> {
        let i = *self.texture_ids.get(r)?;
        Some(self.textures[i as usize].sample(uv))
    }

    /// Whether any material has a shader graph (ADR-0386).
    pub fn has_shader_graphs(&self) -> bool {
        self.materials.iter().any(|m| m.program.shader().is_some())
    }

    /// Texture `k` of `m`'s shader graph at `uv` (white when missing, as on the GPU).
    pub fn shader_texel(&self, m: &SceneMaterial, k: usize, uv: [f32; 2]) -> [f32; 4] {
        m.program
            .shader_textures()
            .get(k)
            .and_then(|t| self.texture_ids.get(t))
            .map_or([1.0; 4], |&i| {
                self.textures[i as usize].sample(Vec2::from(uv))
            })
    }

    /// A ramp texture's linear RGB at `u` (v = 0.5), clamped to its edge texels as the
    /// renderer's clamped sampler reads it (white when missing; M21 21.16).
    pub fn ramp_texel(&self, r: &AssetRef, u: f32) -> Vec3 {
        let Some(&i) = self.texture_ids.get(r) else {
            return Vec3::ONE;
        };
        let texture = &self.textures[i as usize];
        let half = 0.5 / texture.width.max(1) as f32;
        let u = if u.is_finite() { u } else { 0.0 };
        let [r, g, b, _] = texture.sample(Vec2::new(u.clamp(half, 1.0 - half), 0.5));
        Vec3::new(r, g, b)
    }

    /// A material slot's texel at `at`: through its UV set and transform, or projected
    /// (`concordia_material::uv::sample_slot`, as the renderer reads it).
    pub fn slot_texel(&self, slot: &TextureSlot, at: &UvPoint) -> Option<[f32; 4]> {
        let i = *self.texture_ids.get(slot.texture)?;
        let texture = &self.textures[i as usize];
        Some(sample_slot(at, &slot.uv, slot.triplanar.as_ref(), &|uv| {
            texture.sample_filtered(uv, slot.uv.filter)
        }))
    }
}

/// A mesh's values in `set` (coordinates or colours) per triangle corner (empty unless every
/// vertex has one).
fn corners<T: Copy, V>(
    set: &[T],
    indices: &[u32],
    vertices: usize,
    into: impl Fn(T) -> V,
) -> Vec<[V; 3]> {
    if set.len() != vertices {
        return Vec::new();
    }
    let uv = |i: u32| into(set[i as usize]);
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(uv))
        .collect()
}

/// Per-corner values on triangle `prim` of mesh `mesh` at barycentrics (u, w).
fn interpolate<V>(uvs: &[Vec<[V; 3]>], mesh: u32, prim: u32, u: f32, w: f32) -> Option<V>
where
    V: Copy + std::ops::Mul<f32, Output = V> + std::ops::Add<Output = V>,
{
    let c = uvs.get(mesh as usize)?.get(prim as usize)?;
    Some(c[0] * (1.0 - u - w) + c[1] * u + c[2] * w)
}

/// Every triangle of an instance whose (lit) material emits, in world space.
fn emitters(
    meshes: &[Bvh],
    instances: &[Instance],
    shading: &[InstanceShading],
    materials: &[SceneMaterial],
) -> Vec<Emitter> {
    let mut out = Vec::new();
    for (i, (inst, sh)) in instances.iter().zip(shading).enumerate() {
        let m = &materials[sh.material as usize];
        if m.unlit || m.emission.max_element() <= 0.0 {
            continue;
        }
        for (prim, t) in meshes[inst.mesh as usize].triangles().iter().enumerate() {
            let v = t.v.map(|p| inst.world.transform_point3(p));
            let area = 0.5 * (v[1] - v[0]).cross(v[2] - v[0]).length();
            if area > 0.0 {
                out.push(Emitter {
                    v,
                    area,
                    instance: i as u32,
                    prim: prim as u32,
                });
            }
        }
    }
    out
}

/// Normalized cumulative sums (first entry 0, last 1); empty for no weights.
fn cumulative(weights: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut acc = vec![0.0f32];
    for w in weights {
        acc.push(acc.last().copied().unwrap_or(0.0) + w);
    }
    let total = acc.last().copied().unwrap_or(0.0);
    if acc.len() == 1 || total <= 0.0 {
        return Vec::new();
    }
    acc.iter().map(|a| a / total).collect()
}
