//! Sky materials (M21 21.17): a Sky-domain material named by `Environment::material` is drawn
//! behind everything by `sky.slang` and captured, on the CPU with `concordia-material`'s oracle,
//! into an equirect panorama that the environment cache prefilters for image-based lighting and
//! reflections exactly as it prefilters an imported map. A capture is redone when its inputs
//! change (the material, the sun, and for a material that reads the time or the camera, every
//! [`RECAPTURE_SECONDS`] of simulated time); one runs at a time, and the last one lights the
//! frame meanwhile.

use concordia_assets::{AssetRef, Material};
use concordia_core::math::Vec3;
use concordia_material::{MaterialProgram, SceneTexture, sky_texels, texture_sampler};
use concordia_material_graph::SkyIn;

use crate::RenderError;
use crate::assets::AssetSource;
use crate::environment::{EnvKey, EnvSource};
use crate::extract::RenderWorld;
use crate::ibl::Equirect;

/// The capture's panorama, in texels (2 × 2 directions each).
pub(crate) const CAPTURE_SIZE: (usize, usize) = (128, 64);

/// Simulated seconds between captures of a sky that reads the time or the camera.
pub const RECAPTURE_SECONDS: f32 = 0.5;

/// What the frame's sky reads: the first directional light (toward it, its colour × lux; straight
/// up and black without one), the camera and the time.
pub(crate) fn sky_input(world: &RenderWorld, camera: Vec3) -> SkyIn {
    let (sun_direction, sun_color) =
        world
            .lights
            .first()
            .map_or(([0.0, 1.0, 0.0], [0.0; 3]), |l| {
                let c = Vec3::from_array(l.light.color) * l.light.illuminance_lux;
                ((-l.direction).normalize_or_zero().to_array(), c.to_array())
            });
    SkyIn {
        eye: [0.0, 0.0, -1.0],
        sun_direction,
        sun_color,
        camera: camera.to_array(),
        time: world.time,
    }
}

/// One capture of a sky material: its program, the inputs it is captured with, and their key.
pub(crate) struct SkyCapture {
    program: MaterialProgram,
    input: SkyIn,
    key: EnvKey,
}

impl SkyCapture {
    /// The capture of `material` (`reference`, compiled to `program`) for the frame's `input`:
    /// a still sky ignores the time and the camera; a moving one takes them every
    /// [`RECAPTURE_SECONDS`].
    pub(crate) fn new(
        reference: &AssetRef,
        material: &Material,
        program: &MaterialProgram,
        input: SkyIn,
    ) -> Self {
        let moving = program
            .shader()
            .is_some_and(|s| (0..s.drives().len()).any(|d| s.per_frame(d)));
        let input = match moving {
            true => SkyIn {
                time: (input.time / RECAPTURE_SECONDS).floor() * RECAPTURE_SECONDS,
                ..input
            },
            false => SkyIn {
                time: 0.0,
                camera: [0.0; 3],
                ..input
            },
        };
        let mut hash = blake3::Hasher::new();
        hash.update(reference.to_string().as_bytes());
        hash.update(format!("{material:?}").as_bytes());
        let flags = [input.time, f32::from(u8::from(moving))];
        let floats = [
            &input.sun_direction[..],
            &input.sun_color,
            &input.camera,
            &flags,
        ];
        for x in floats.into_iter().flatten() {
            hash.update(&x.to_le_bytes());
        }
        Self {
            program: program.clone(),
            input,
            key: EnvKey::Sky(*hash.finalize().as_bytes()),
        }
    }

    /// The environment this capture makes.
    pub(crate) fn key(&self) -> &EnvKey {
        &self.key
    }

    /// The work making the panorama (on the environment cache's thread), its textures read now
    /// from `assets`.
    pub(crate) fn source(self, assets: &mut dyn AssetSource) -> Result<EnvSource, RenderError> {
        let textures = self
            .program
            .shader_textures()
            .iter()
            .map(|r| {
                let data = assets.texture(r).map_err(|message| RenderError::Asset {
                    reference: r.to_string(),
                    message,
                })?;
                SceneTexture::new(&data)
                    .map(Some)
                    .map_err(|message| RenderError::Asset {
                        reference: r.to_string(),
                        message,
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Box::new(move || {
            let sample = texture_sampler(&textures);
            let pixels = sky_texels(&self.program, &self.input, &sample, CAPTURE_SIZE);
            Equirect::new(CAPTURE_SIZE.0, CAPTURE_SIZE.1, pixels)
        }))
    }
}

/// The sky captures' state between frames.
#[derive(Default)]
pub(crate) struct SkyCaptures {
    /// The capture lighting the frame.
    pub(crate) shown: Option<EnvKey>,
    /// The capture being made.
    pub(crate) making: Option<EnvKey>,
}
