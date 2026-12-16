//! Sky materials (M21 21.17): an escaped ray's radiance is the Sky-domain material evaluated
//! toward it (`concordia_material::sky_radiance`, as the renderer's sky pass); the environment
//! table baked from the material (as the renderer's capture) only steers sampling.

use concordia_core::math::Vec3;
use concordia_material::{sky_radiance, sky_texels, texture_sampler};
use concordia_material_graph::SkyIn;

use crate::PathTraceError;
use crate::env::EnvMap;
use crate::scene::{Light, MaterialId, Scene, SceneMaterial};
use crate::texture::SceneTexture;

/// The baked table's size in texels (the renderer's capture size).
pub const SKY_TABLE_SIZE: (usize, usize) = (128, 64);

/// The scene's sky material and what it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneSky {
    /// The Sky-domain material.
    pub material: MaterialId,
    /// Its inputs (the eye direction is each ray's).
    pub input: SkyIn,
    /// The environment's intensity.
    pub intensity: f32,
}

/// What the sky reads of the scene: the first sun (toward it, colour × lux; straight up and
/// black without one), the camera and the time.
pub(crate) fn sky_input(lights: &[Light], camera: Vec3, time: f32) -> SkyIn {
    let sun = lights.iter().find_map(|l| match l {
        Light::Sun {
            travel,
            illuminance,
            ..
        } => Some(((-*travel).to_array(), illuminance.to_array())),
        _ => None,
    });
    let (sun_direction, sun_color) = sun.unwrap_or(([0.0, 1.0, 0.0], [0.0; 3]));
    SkyIn {
        eye: [0.0, 0.0, -1.0],
        sun_direction,
        sun_color,
        camera: camera.to_array(),
        time,
    }
}

/// The sampling table of `material` for `sky`, from `textures` by `ids`.
pub(crate) fn sky_table(
    material: &SceneMaterial,
    sky: &SceneSky,
    texture: &dyn Fn(&concordia_assets::AssetRef) -> Option<SceneTexture>,
) -> Result<EnvMap, PathTraceError> {
    let textures: Vec<Option<SceneTexture>> = material
        .program
        .shader_textures()
        .iter()
        .map(texture)
        .collect();
    let sample = texture_sampler(&textures);
    let texels = sky_texels(&material.program, &sky.input, &sample, SKY_TABLE_SIZE);
    EnvMap::new(
        SKY_TABLE_SIZE.0 as u32,
        SKY_TABLE_SIZE.1 as u32,
        &texels,
        sky.intensity,
    )
}

impl Scene {
    /// Radiance arriving from unit `dir` out of the sky: the sky material's when there is one,
    /// else `env`'s texel.
    pub fn sky_radiance(&self, env: &EnvMap, dir: Vec3) -> Vec3 {
        let Some(sky) = &self.sky else {
            return env.radiance(dir);
        };
        let m = &self.materials[sky.material.0 as usize];
        let input = SkyIn {
            eye: dir.to_array(),
            ..sky.input
        };
        let r = sky_radiance(&m.program, &input, &|k, uv| self.shader_texel(m, k, uv));
        Vec3::from_array(r) * sky.intensity
    }
}
