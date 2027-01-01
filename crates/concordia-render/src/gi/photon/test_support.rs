//! Shared by Photon's lighting tests: a technique keeping Photon's scene and a lit surface cache,
//! and the scene building and frames they render.

use concordia_assets::{AssetRef, Material, MaterialNode, MeshData, MeshRenderer, Slab};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Mat4, Quat, Vec3, Vec4};
use concordia_photon::clipmap::ClipmapSettings;
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use super::card_light::{CardLightInputs, CardLightSettings, CardLighting};
use super::scene::PhotonScene;
use super::surface_cache::{SurfaceCache, SurfaceCacheSettings};
use crate::gi::technique::{GiFrame, Prepared, ScreenInputs, Technique};
use crate::gi::{GiLight, GiSun};
use crate::{MemoryAssets, RenderError, RenderRequest, RenderWorld, Renderer, View};

/// `concordia_tests::known_gap` (the tests crate isn't a dependency): gates' known gaps, for the
/// open-sky and view-golden tests.
#[path = "../../../../../tests/src/known_gap.rs"]
#[allow(dead_code)]
pub(super) mod known_gap;

/// A technique that keeps Photon's scene and a lit surface cache.
pub(super) struct Lit {
    scene: PhotonScene,
    cache: SurfaceCache,
    lighting: CardLighting,
    /// The sky its missed rays see in place of the world's (tests without an environment).
    sky: Option<[Vec3; 9]>,
}

impl Technique for Lit {
    fn name(&self) -> &'static str {
        "photon-test"
    }
    fn configure(&mut self, _: &crate::gi::GiSettings) {}
    fn holds_mesh(&self, reference: &AssetRef) -> bool {
        self.cache.holds(reference) && self.scene.holds(reference)
    }
    fn forget_mesh(&mut self, _: &AssetRef) {}

    fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), RenderError> {
        self.cache.add_mesh(reference, mesh)?;
        self.scene.add_mesh(reference, mesh)
    }
    fn add_material(&mut self, _: &AssetRef, _: &Material) {}
    fn prepare(&mut self, frame: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
        let sdf = self.scene.prepare(
            frame.device,
            (frame.world, frame.kinds),
            frame.camera.w_axis.truncate(),
            None,
            super::scene::Field::Always,
        )?;
        let inputs = CardLightInputs {
            sun: GiSun::of(frame.world),
            lights: frame
                .world
                .punctual
                .iter()
                .map(GiLight::from_punctual)
                .collect(),
            sky: self.sky.or_else(|| {
                frame
                    .sky
                    .map(|(sh, intensity)| sh.map(|c| Vec3::from(c) * intensity))
            }),
            clip: self.scene.clip_refs(),
            eye: frame.camera.w_axis.truncate(),
            rays: self.scene.rays(),
            radiance: None,
            far: self.scene.far_field(),
        };
        let light = self
            .lighting
            .record(frame.device, &mut self.cache, &inputs)?;
        self.cache.set_lighting(light);
        Ok(Some(Prepared {
            passes: vec![("gi.sdf", sdf)],
            params: None,
            screen_gi: None,
            screen_reflection: [None; 3],
            view: None,
            radiance: None,
        }))
    }
    fn ray_queries(&self) -> bool {
        false
    }
    fn needs(&self) -> ScreenInputs {
        ScreenInputs::default()
    }
    fn surface_cache(&mut self) -> Option<&mut SurfaceCache> {
        Some(&mut self.cache)
    }
}

/// A renderer running [`Lit`] with `radiosity` and a cache capturing everything at once, or
/// `None` without a device.
pub(super) fn renderer(radiosity: CardLightSettings) -> Option<Renderer> {
    renderer_with_sky(radiosity, None)
}

/// [`renderer`] whose missed rays see `sky` (SH9 irradiance, physical).
pub(super) fn renderer_with_sky(
    radiosity: CardLightSettings,
    sky: Option<[Vec3; 9]>,
) -> Option<Renderer> {
    let clip = ClipmapSettings {
        levels: 2,
        ..ClipmapSettings::default()
    };
    renderer_with_clip(radiosity, sky, clip)
}

/// [`renderer_with_sky`] over a clipmap of `clip`.
pub(super) fn renderer_with_clip(
    radiosity: CardLightSettings,
    sky: Option<[Vec3; 9]>,
    clip: ClipmapSettings,
) -> Option<Renderer> {
    renderer_on(crate::test_gpu::device()?, radiosity, sky, clip)
}

/// [`renderer_with_clip`] on `device`.
pub(super) fn renderer_on(
    device: std::sync::Arc<dyn concordia_rhi::Device>,
    radiosity: CardLightSettings,
    sky: Option<[Vec3; 9]>,
    clip: ClipmapSettings,
) -> Option<Renderer> {
    let compiler = crate::test_gpu::compiler;
    let cache = SurfaceCacheSettings {
        budget: u64::MAX,
        ..SurfaceCacheSettings::default()
    };
    let technique = Lit {
        scene: PhotonScene::new(device.as_ref(), &compiler(), clip, 16).unwrap(),
        cache: SurfaceCache::new(device.as_ref(), cache).unwrap(),
        lighting: CardLighting::new(device.as_ref(), &compiler(), radiosity).unwrap(),
        sky,
    };
    let mut renderer = Renderer::new(device, Box::new(compiler())).unwrap();
    renderer.plug_gi_technique(Box::new(technique));
    Some(renderer)
}

/// A world of boxes.
pub(super) struct Boxes {
    pub world: World,
    pub ids: DeterministicIdGen,
    pub assets: MemoryAssets,
}

impl Boxes {
    pub(super) fn new() -> Self {
        Self {
            world: World::new(),
            ids: DeterministicIdGen::new(7),
            assets: MemoryAssets::default(),
        }
    }

    /// A fully rough material of `albedo` emitting `emission` nits.
    pub(super) fn material(&mut self, name: &str, albedo: f32, emission: f32) -> AssetRef {
        let slab = Slab {
            base_color: [albedo, albedo, albedo, 1.0],
            emissive: [emission; 3],
            roughness: 1.0,
            ..Slab::default()
        };
        self.assets.insert_material(
            name,
            Material {
                nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
                root: "s".to_owned(),
                ..Material::default()
            },
        )
    }

    /// A camera pinned post-off (`Camera::reference`, ADR-0345): free views take its post
    /// settings, so they render as before M16's defaults turned bloom and auto-exposure on.
    pub(super) fn reference_camera(&mut self) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        self.world.insert(id, Transform::default()).unwrap();
        self.world.insert(id, crate::Camera::reference()).unwrap();
        id
    }

    /// A box of `size` centred at `at`.
    pub(super) fn block(&mut self, material: &AssetRef, at: Vec3, size: Vec3) -> EntityId {
        self.shape("builtin:mesh/cube", material, at, size)
    }

    /// Built-in mesh `mesh` (1 m across) scaled to `size`, centred at `at`.
    pub(super) fn shape(
        &mut self,
        mesh: &str,
        material: &AssetRef,
        at: Vec3,
        size: Vec3,
    ) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: at,
            rotation: Quat::IDENTITY,
            scale: size,
        };
        self.world.insert(id, t).unwrap();
        let mesh = MeshRenderer {
            mesh: mesh.parse().unwrap(),
            material: material.clone(),
            ..Default::default()
        };
        self.world.insert(id, mesh).unwrap();
        id
    }

    /// Any component on a new entity at `at` (lights).
    pub(super) fn spawn_at(&mut self, at: Vec3, rotation: Quat) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: at,
            rotation,
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
        id
    }

    /// One 64 × 64 frame seen from `eye`.
    pub(super) fn frame(&mut self, renderer: &mut Renderer, eye: Vec3, target: Vec3) {
        let view = View {
            eye,
            target,
            projection: Default::default(),
        };
        self.image(renderer, view, crate::ViewMode::default(), (64, 64));
    }

    /// One frame of `view` in `mode` at `size`, read back.
    pub(super) fn image(
        &mut self,
        renderer: &mut Renderer,
        view: View,
        mode: crate::ViewMode,
        (width, height): (u32, u32),
    ) -> crate::Image {
        let request = RenderRequest {
            camera: None,
            view: Some(view),
            width,
            height,
            overlays: None,
            view_mode: mode,
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        };
        let world = RenderWorld::extract(&self.world);
        renderer.render(&world, &mut self.assets, &request).unwrap()
    }
}

/// The world point of texel (`x`, `y`) of a card `w` × `h` texels whose capture's clip → world is
/// `inv`, at captured `depth`.
pub(super) fn texel_point(inv: &Mat4, x: u32, y: u32, (w, h): (u32, u32), depth: f32) -> Vec3 {
    let ndc = Vec4::new(
        (x as f32 + 0.5) / w as f32 * 2.0 - 1.0,
        1.0 - (y as f32 + 0.5) / h as f32 * 2.0,
        1.0 - depth,
        1.0,
    );
    let p = *inv * ndc;
    p.truncate() / p.w
}
