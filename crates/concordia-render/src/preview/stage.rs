//! What every preview stage shares (M18 18.23, M20 20.1): lighting presets with sky maps
//! computed here (soft boxes on a grey studio sweep, a clear sky over a ground, a moonlit night;
//! analytic gradients and lobes, no captured imagery), the orbit camera, a world builder, and the
//! capture through the render thread's preview slot.

use concordia_anim::PoseSource;
use concordia_api::{ApiError, ApiErrorKind, Engine};
use concordia_assets::{
    AlphaMode, AssetRef, Material, MeshRenderer, Mobility, Slab, TextureData, TextureFormat,
    TextureUv,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::module::{api_error, put_scene_cache, render_thread, shipped_update, take_scene_cache};
use crate::thread::PREVIEW_SLOT;
use crate::{
    Camera, DirectionalLight, Environment, Image, MemoryAssets, Overlays, Projection,
    RenderRequest, View,
};

/// The largest preview side in pixels.
pub const MAX_PREVIEW_SIZE: u32 = 1024;

/// The light a preview is lit by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[allow(non_camel_case_types)]
pub enum PreviewLighting {
    /// Soft boxes and a warm key light on a grey sweep.
    #[default]
    studio,
    /// Midday sun and a blue sky.
    outdoor,
    /// Moonlight under a dark blue sky.
    night,
}

/// What a preview shows behind the shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[allow(non_camel_case_types)]
pub enum PreviewBackground {
    /// The lighting preset's sky.
    #[default]
    sky,
    /// Plain dark grey.
    dark,
    /// A grey checkerboard (shows see-through materials).
    checker,
}

/// A camera orbiting `target`: degrees of turn and height, and metres away.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
}

impl Orbit {
    /// The view from the orbit, with a 30° vertical field of view.
    pub(crate) fn view(&self) -> View {
        let (yaw, pitch) = (self.yaw.to_radians(), self.pitch.to_radians());
        let eye = Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            yaw.cos() * pitch.cos(),
        ) * self.distance;
        View {
            eye: self.target + eye,
            target: self.target,
            projection: Projection::Perspective {
                fov_y: FOV_Y_DEGREES.to_radians(),
                near: 0.05,
                far: 200.0,
            },
        }
    }
}

/// The preview camera's vertical field of view.
pub(crate) const FOV_Y_DEGREES: f32 = 30.0;

/// An invalid-params error at `at`.
pub(crate) fn bad(at: &str, message: String) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message).at(at)
}

/// Refuses image sizes outside 1..=[`MAX_PREVIEW_SIZE`].
pub(crate) fn check_size(width: u32, height: u32) -> Result<(), ApiError> {
    for (at, size) in [("/width", width), ("/height", height)] {
        if !(1..=MAX_PREVIEW_SIZE).contains(&size) {
            return Err(bad(at, format!("{size} must be in 1..={MAX_PREVIEW_SIZE}")));
        }
    }
    Ok(())
}

/// Refuses a turn outside ±360°, a height outside ±89° or a distance outside `distances`.
pub(crate) fn check_orbit(
    yaw: f32,
    pitch: f32,
    distance: f32,
    distances: std::ops::RangeInclusive<f32>,
) -> Result<(), ApiError> {
    if !(yaw.is_finite() && (-360.0..=360.0).contains(&yaw)) {
        return Err(bad("/yaw", format!("yaw {yaw} must be in -360..=360")));
    }
    if !(pitch.is_finite() && (-89.0..=89.0).contains(&pitch)) {
        return Err(bad("/pitch", format!("pitch {pitch} must be in -89..=89")));
    }
    if !(distance.is_finite() && distances.contains(&distance)) {
        return Err(bad(
            "/distance",
            format!(
                "distance {distance} must be in {}..={}",
                distances.start(),
                distances.end()
            ),
        ));
    }
    Ok(())
}

/// Refuses a settle count outside 1..=64.
pub(crate) fn check_frames(frames: Option<u32>) -> Result<(), ApiError> {
    match frames {
        Some(f) if !(1..=64).contains(&f) => {
            Err(bad("/frames", "frames must be in 1..=64".to_owned()))
        }
        _ => Ok(()),
    }
}

/// A preset's light: the camera's exposure, the sky's intensity and the directional lights.
struct Preset {
    ev100: f32,
    sky: f32,
    lights: Vec<(Vec3, [f32; 3], f32)>,
}

fn preset(lighting: PreviewLighting) -> Preset {
    match lighting {
        PreviewLighting::studio => Preset {
            ev100: 9.0,
            sky: 120.0,
            lights: vec![
                (Vec3::new(-0.55, 0.6, 0.6), [1.0, 0.94, 0.86], 3000.0),
                (Vec3::new(0.7, 0.35, -0.6), [0.8, 0.88, 1.0], 1600.0),
            ],
        },
        PreviewLighting::outdoor => Preset {
            ev100: 14.0,
            sky: 3000.0,
            lights: vec![(Vec3::new(0.45, 0.75, 0.5), [1.0, 0.96, 0.9], 60_000.0)],
        },
        PreviewLighting::night => Preset {
            ev100: 3.0,
            sky: 3.0,
            lights: vec![(Vec3::new(-0.4, 0.5, -0.75), [0.7, 0.8, 1.0], 25.0)],
        },
    }
}

/// A preview world under construction: a camera, a preset's lights and its sky.
pub(crate) struct Stage {
    pub world: World,
    ids: DeterministicIdGen,
}

fn ecs(e: concordia_terra::EcsError) -> ApiError {
    ApiError::new(ApiErrorKind::Internal, e.to_string())
}

impl Stage {
    /// A world lit by `lighting`, seen from `view`, with `environment` as its sky (drawn when
    /// `skybox`).
    pub(crate) fn lit(
        lighting: PreviewLighting,
        view: &View,
        environment: AssetRef,
        skybox: bool,
    ) -> Result<Self, ApiError> {
        Self::lit_on(World::new(), lighting, view, environment, skybox)
    }

    /// [`Stage::lit`] around what `world` already holds.
    pub(crate) fn lit_on(
        world: World,
        lighting: PreviewLighting,
        view: &View,
        environment: AssetRef,
        skybox: bool,
    ) -> Result<Self, ApiError> {
        let mut stage = Self {
            world,
            ids: DeterministicIdGen::new(0x9e3c),
        };
        let light = preset(lighting);
        let camera = stage.place(view.eye, Quat::IDENTITY, Vec3::ONE)?;
        stage.insert(
            camera,
            Camera {
                projection: view.projection,
                clear: [0.012, 0.013, 0.016, 1.0],
                exposure_ev100: light.ev100,
                exposure: crate::Exposure {
                    mode: crate::ExposureMode::Manual,
                    compensation: 0.0,
                },
                ..Camera::default()
            },
        )?;
        for &(from, color, lux) in &light.lights {
            let id = stage.place(
                Vec3::ZERO,
                Quat::from_rotation_arc(Vec3::Z, from.normalize()),
                Vec3::ONE,
            )?;
            stage.insert(
                id,
                DirectionalLight {
                    color,
                    illuminance_lux: lux,
                    ..DirectionalLight::default()
                },
            )?;
        }
        let sky = stage.place(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE)?;
        stage.insert(
            sky,
            Environment {
                map: environment,
                intensity: light.sky,
                skybox,
                material: None,
                background: None,
                ambient: Default::default(),
            },
        )?;
        Ok(stage)
    }

    /// A new entity with a transform.
    pub(crate) fn place(
        &mut self,
        translation: Vec3,
        rotation: Quat,
        scale: Vec3,
    ) -> Result<EntityId, ApiError> {
        let id = self.world.spawn(&mut self.ids).map_err(ecs)?;
        self.insert(
            id,
            Transform {
                translation,
                rotation,
                scale,
            },
        )?;
        Ok(id)
    }

    /// Adds `component` to `id`.
    pub(crate) fn insert<C: concordia_terra::Component>(
        &mut self,
        id: EntityId,
        component: C,
    ) -> Result<(), ApiError> {
        self.world.insert(id, component).map(drop).map_err(ecs)
    }

    /// A square of `material` behind the target, facing the camera at `eye`.
    pub(crate) fn backdrop(
        &mut self,
        eye: Vec3,
        target: Vec3,
        material: AssetRef,
    ) -> Result<(), ApiError> {
        let towards = (eye - target).normalize();
        let backdrop = self.place(
            target - towards * 3.0,
            Quat::from_rotation_arc(Vec3::Y, towards),
            Vec3::splat(12.0),
        )?;
        self.insert(backdrop, renderer(builtin_mesh("plane"), material))
    }
}

/// Renders `world` in the preview slot from `view`, posing skinned entities through `poses`
/// and taking asset data from `assets` before the project's.
pub(crate) fn capture(
    engine: &mut Engine,
    world: &World,
    poses: Option<&dyn PoseSource>,
    assets: &mut MemoryAssets,
    shot: Shot,
) -> Result<Image, ApiError> {
    let mut cache = take_scene_cache(engine, PREVIEW_SLOT);
    let delta = cache.update_with(world, poses);
    put_scene_cache(engine, PREVIEW_SLOT, cache);
    let scene = shipped_update(engine, PREVIEW_SLOT, delta, None, (Vec::new(), 0), assets)?;
    let request = RenderRequest {
        camera: None,
        view: Some(shot.view),
        width: shot.width,
        height: shot.height,
        overlays: shot.overlays,
        view_mode: crate::ViewMode::default(),
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: concordia_api::UiDrawList::default(),
    };
    let captured = render_thread(engine).and_then(|t| {
        t.capture(scene, request, (shot.frames, None))
            .map_err(api_error)
    });
    let (image, _) = captured.inspect_err(|_| crate::module::forget_scene(engine, PREVIEW_SLOT))?;
    Ok(image)
}

/// What a capture shows: the view, the image size, the settle frames and the overlays.
pub(crate) struct Shot {
    pub view: View,
    pub width: u32,
    pub height: u32,
    pub frames: Option<u32>,
    pub overlays: Option<Overlays>,
}

/// A built-in mesh by name.
pub(crate) fn builtin_mesh(name: &str) -> AssetRef {
    AssetRef::Builtin {
        kind: "mesh".to_owned(),
        name: name.to_owned(),
    }
}

pub(crate) fn renderer(mesh: AssetRef, material: AssetRef) -> MeshRenderer {
    MeshRenderer {
        mesh,
        material,
        cast_shadows: false,
        mobility: Mobility::default(),
    }
}

/// The checker backdrop: unlit, so it shows its own greys whatever the exposure.
pub(crate) fn checker_material() -> Material {
    let mut material = Material::from_slab(Slab {
        base_color: [1.0; 4],
        base_color_texture: Some(MemoryAssets::reference(
            "texture",
            "preview-checker-texture",
        )),
        base_color_uv: TextureUv {
            scale: [24.0, 24.0],
            ..TextureUv::default()
        },
        ..Slab::default()
    });
    material.unlit = true;
    material.alpha_mode = AlphaMode::Opaque;
    material
}

/// 2×2 squares of two greys (tiled by the material's UV scale).
pub(crate) fn checker_texture() -> TextureData {
    const SIDE: u32 = 64;
    let mut pixels = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let light = ((x / (SIDE / 2)) + (y / (SIDE / 2))).is_multiple_of(2);
            let v = if light { 92 } else { 56 };
            pixels.extend_from_slice(&[v, v, v + 4, 255]);
        }
    }
    TextureData {
        width: SIDE,
        height: SIDE,
        format: TextureFormat::Rgba8Srgb,
        mips: vec![pixels],
    }
}

/// A preset's sky as a small equirectangular HDR map (rows from the top: +Y first).
pub(crate) fn environment_map(lighting: PreviewLighting) -> TextureData {
    const W: u32 = 128;
    const H: u32 = 64;
    let mut bytes = Vec::with_capacity((W * H * 8) as usize);
    for row in 0..H {
        let theta = (row as f32 + 0.5) / H as f32 * std::f32::consts::PI;
        for col in 0..W {
            let phi = (col as f32 + 0.5) / W as f32 * std::f32::consts::TAU;
            let dir = Vec3::new(
                theta.sin() * phi.sin(),
                theta.cos(),
                -theta.sin() * phi.cos(),
            );
            let [r, g, b] = radiance(lighting, dir);
            for c in [r, g, b, 1.0] {
                bytes.extend_from_slice(&half::f16::from_f32(c).to_le_bytes());
            }
        }
    }
    TextureData {
        width: W,
        height: H,
        format: TextureFormat::Rgba16Float,
        mips: vec![bytes],
    }
}

/// A soft lobe: 1 at `centre`, falling smoothly to 0 at `width` (cosine distance).
fn lobe(dir: Vec3, centre: Vec3, width: f32) -> f32 {
    let t = ((dir.dot(centre.normalize()) - (1.0 - width)) / width).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The sky's radiance towards `dir` (relative; the preset's intensity scales it).
fn radiance(lighting: PreviewLighting, dir: Vec3) -> [f32; 3] {
    let up = dir.y;
    match lighting {
        PreviewLighting::studio => {
            let sweep = mix(
                [0.05, 0.05, 0.055],
                [0.22, 0.22, 0.23],
                (up * 0.5 + 0.5).powf(1.5),
            );
            let boxes = 24.0 * lobe(dir, Vec3::new(-0.55, 0.6, 0.6), 0.06)
                + 14.0 * lobe(dir, Vec3::new(0.7, 0.35, -0.6), 0.05)
                + 8.0 * lobe(dir, Vec3::Y, 0.04);
            sweep.map(|c| c + boxes)
        }
        PreviewLighting::outdoor => {
            if up < 0.0 {
                mix([0.62, 0.64, 0.66], [0.34, 0.33, 0.3], (-up).sqrt())
            } else {
                let sky = mix([0.85, 0.9, 1.0], [0.22, 0.42, 0.95], up.sqrt());
                let sun = 40.0 * lobe(dir, Vec3::new(0.45, 0.75, 0.5), 0.01);
                sky.map(|c| c + sun)
            }
        }
        PreviewLighting::night => {
            let sky = if up < 0.0 {
                [0.01, 0.012, 0.02]
            } else {
                mix([0.06, 0.08, 0.16], [0.015, 0.02, 0.06], up.sqrt())
            };
            let moon = 30.0 * lobe(dir, Vec3::new(-0.4, 0.5, -0.75), 0.004);
            sky.map(|c| c + moon)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_preset_has_a_sky_map_of_the_right_size() {
        for lighting in [
            PreviewLighting::studio,
            PreviewLighting::outdoor,
            PreviewLighting::night,
        ] {
            let map = environment_map(lighting);
            assert_eq!(map.mips[0].len(), (map.width * map.height * 8) as usize);
        }
    }
}
