//! Direct light into the cards (M9 9.4a) against the same lights evaluated on the CPU: the sun
//! and a point light over a ground slab, a box casting shadows on it.

use concordia_assets::{AssetRef, Material, MaterialNode, MeshData, MeshRenderer, Slab};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Mat4, Quat, Vec3, Vec4};
use concordia_photon::clipmap::ClipmapSettings;
use concordia_render_types::{candela, distance_window};
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use super::card_light::{CardLightInputs, CardLighting};
use super::scene::PhotonScene;
use super::surface_cache::{CacheTarget, SurfaceCache, SurfaceCacheSettings};
use crate::gi::technique::{GiFrame, Prepared, ScreenInputs, Technique};
use crate::gi::{GiLight, GiSun};
use crate::{
    DirectionalLight, MemoryAssets, PointLight, RenderError, RenderRequest, RenderWorld, Renderer,
    View,
};

const ALBEDO: f32 = 0.6;
const LIGHT_AT: Vec3 = Vec3::new(0.5, 2.6, 0.3);
const LUMENS: f32 = 3000.0;
const RANGE: f32 = 12.0;
const SUN_LUX: f32 = 3.0;
const OCCLUDER: (Vec3, f32) = (Vec3::new(0.0, 1.0, 0.0), 0.3);

fn sun_dir() -> Vec3 {
    Vec3::new(-0.3, -1.0, -0.4).normalize()
}

/// A technique that keeps Photon's scene and a lit surface cache.
struct Lit {
    scene: PhotonScene,
    cache: SurfaceCache,
    lighting: CardLighting,
}

impl Technique for Lit {
    fn name(&self) -> &'static str {
        "card-light-test"
    }
    fn configure(&mut self, _: &crate::gi::GiSettings) {}
    fn holds_mesh(&self, reference: &AssetRef) -> bool {
        self.cache.holds(reference) && self.scene.holds(reference)
    }
    fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), RenderError> {
        self.cache.add_mesh(reference, mesh)?;
        self.scene.add_mesh(reference, mesh)
    }
    fn add_material(&mut self, _: &AssetRef, _: &Material) {}
    fn prepare(&mut self, frame: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
        let sdf = self
            .scene
            .prepare(frame.device, frame.world, frame.camera.w_axis.truncate())?;
        let inputs = CardLightInputs {
            sun: GiSun::of(frame.world),
            lights: frame
                .world
                .punctual
                .iter()
                .map(GiLight::from_punctual)
                .collect(),
            clip: self.scene.clip_refs(),
        };
        let light = self.lighting.record(frame.device, &self.cache, &inputs)?;
        self.cache.set_lighting(light);
        Ok(Some(Prepared {
            passes: vec![("gi.sdf", sdf)],
            params: None,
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

struct Fixture {
    renderer: Renderer,
    world: World,
    assets: MemoryAssets,
    ground: EntityId,
}

impl Fixture {
    fn new() -> Option<Self> {
        let device = crate::test_gpu::device()?;
        let compiler = || {
            concordia_shaders::SlangcCompiler::new(
                concordia_shaders::SlangToolchain::locate().expect("run `just slang-fetch`"),
            )
        };
        let clip = ClipmapSettings {
            levels: 2,
            ..ClipmapSettings::default()
        };
        let technique = Lit {
            scene: PhotonScene::new(device.as_ref(), &compiler(), clip, 16).unwrap(),
            cache: SurfaceCache::new(device.as_ref(), SurfaceCacheSettings::default()).unwrap(),
            lighting: CardLighting::new(device.as_ref(), &compiler()).unwrap(),
        };
        let mut renderer = Renderer::new(device, Box::new(compiler())).unwrap();
        renderer.plug_gi_technique(Box::new(technique));
        let (mut world, mut ids, mut assets) = (
            World::new(),
            DeterministicIdGen::new(7),
            MemoryAssets::default(),
        );
        let grey = Slab {
            base_color: [ALBEDO, ALBEDO, ALBEDO, 1.0],
            roughness: 1.0,
            ..Slab::default()
        };
        let material = assets.insert_material(
            "grey",
            Material {
                nodes: [("s".to_owned(), MaterialNode::Slab(grey))].into(),
                root: "s".to_owned(),
                ..Material::default()
            },
        );
        let mut place = |at: Vec3, scale: Vec3| {
            let id = world.spawn(&mut ids).unwrap();
            let t = Transform {
                translation: at,
                rotation: Quat::IDENTITY,
                scale,
            };
            world.insert(id, t).unwrap();
            let mesh = MeshRenderer {
                mesh: "builtin:mesh/cube".parse().unwrap(),
                material: material.clone(),
                ..Default::default()
            };
            world.insert(id, mesh).unwrap();
            id
        };
        let ground = place(Vec3::new(0.0, -0.1, 0.0), Vec3::new(6.0, 0.2, 6.0));
        place(OCCLUDER.0, Vec3::splat(OCCLUDER.1 * 2.0));
        let light = world.spawn(&mut ids).unwrap();
        world
            .insert(
                light,
                Transform {
                    translation: LIGHT_AT,
                    ..Transform::default()
                },
            )
            .unwrap();
        let point = PointLight {
            intensity_lumens: LUMENS,
            range: RANGE,
            shadows: Some(Default::default()),
            ..PointLight::default()
        };
        world.insert(light, point).unwrap();
        let sun = world.spawn(&mut ids).unwrap();
        let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, sun_dir());
        let t = Transform {
            rotation,
            ..Transform::default()
        };
        world.insert(sun, t).unwrap();
        let d = DirectionalLight {
            illuminance_lux: SUN_LUX,
            shadows: None,
            ..Default::default()
        };
        world.insert(sun, d).unwrap();
        Some(Self {
            renderer,
            world,
            assets,
            ground,
        })
    }

    fn frame(&mut self) {
        let request = RenderRequest {
            camera: None,
            view: Some(View {
                eye: Vec3::new(0.0, 3.0, 5.0),
                target: Vec3::ZERO,
                projection: Default::default(),
            }),
            width: 64,
            height: 64,
            overlays: None,
            view_mode: crate::ViewMode::default(),
            debug: Vec::new(),
            ui: Default::default(),
        };
        let world = RenderWorld::extract(&self.world);
        self.renderer
            .render(&world, &mut self.assets, &request)
            .unwrap();
    }
}

/// Whether the ray from `o` along `d` (unit) meets the occluder cube grown by `grow` before `t`.
fn occluded(o: Vec3, d: Vec3, t: f32, grow: f32) -> bool {
    let half = Vec3::splat(OCCLUDER.1 + grow);
    let (lo, hi) = (OCCLUDER.0 - half, OCCLUDER.0 + half);
    let inv = d.recip();
    let (a, b) = ((lo - o) * inv, (hi - o) * inv);
    let near = a.min(b).max_element().max(0.0);
    let far = a.max(b).min_element().min(t);
    near <= far
}

/// The CPU's irradiance at `p` on the ground (normal +Y), and whether a shadow ray's answer is
/// the same with the occluder grown and shrunk by `margin` (else the texel is on an edge).
fn cpu_irradiance(p: Vec3, margin: f32) -> Option<f32> {
    let n = Vec3::Y;
    let mut e = 0.0;
    let to_sun = -sun_dir();
    let (lit_in, lit_out) = (
        !occluded(p, to_sun, f32::INFINITY, -margin),
        !occluded(p, to_sun, f32::INFINITY, margin),
    );
    if lit_in != lit_out {
        return None;
    }
    if lit_in {
        e += SUN_LUX * n.dot(to_sun);
    }
    let to_light = LIGHT_AT - p;
    let (d2, l) = (to_light.length_squared(), to_light.normalize());
    let dist = to_light.length();
    let (lit_in, lit_out) = (
        !occluded(p, l, dist, -margin),
        !occluded(p, l, dist, margin),
    );
    if lit_in != lit_out {
        return None;
    }
    if lit_in {
        e += candela(LUMENS) * distance_window(d2, RANGE) * n.dot(l);
    }
    Some(e)
}

#[test]
fn card_direct_lighting_matches_forward_shading() {
    let Some(mut f) = Fixture::new() else {
        return;
    };
    for _ in 0..3 {
        f.frame();
    }
    let device = f.renderer.device().clone();
    let ground = f.ground;
    let cache = f.renderer.surface_cache().expect("the technique's cache");
    let top = cache
        .cards()
        .into_iter()
        .find(|c| c.entity == ground && c.card.facing.axis == 1 && c.card.facing.positive)
        .expect("the ground's top card");
    assert!(top.captured, "captured: {top:?}");
    let depth = cache
        .read(device.as_ref(), CacheTarget::Normal, top.rect)
        .unwrap();
    let radiance = cache
        .read(device.as_ref(), CacheTarget::Radiance, top.rect)
        .unwrap();
    let inv = top.inv_view_proj;
    let (w, h) = (top.rect.width, top.rect.height);
    let margin = 3.0 * ClipmapSettings::default().voxel;
    let (mut lit, mut shadowed) = (0, 0);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let [_, _, d, covered] = depth[i];
            if covered < 0.5 {
                continue;
            }
            let ndc = Vec4::new(
                (x as f32 + 0.5) / w as f32 * 2.0 - 1.0,
                1.0 - (y as f32 + 0.5) / h as f32 * 2.0,
                1.0 - d,
                1.0,
            );
            let p = world_point(&inv, ndc);
            let Some(e) = cpu_irradiance(p, margin) else {
                continue;
            };
            let want = ALBEDO / std::f32::consts::PI * e;
            let got = radiance[i][1];
            assert!(
                (got - want).abs() <= 0.05 * want + 2e-3,
                "texel {x},{y} at {p}: card {got}, CPU {want}"
            );
            // The point light gives some 35 lux here; without it only the sun's 3 remain.
            if e < 10.0 {
                shadowed += 1;
            } else {
                lit += 1;
            }
        }
    }
    assert!(lit > 500 && shadowed > 20, "lit {lit}, shadowed {shadowed}");
}

fn world_point(inv: &Mat4, ndc: Vec4) -> Vec3 {
    let h = *inv * ndc;
    h.truncate() / h.w
}
