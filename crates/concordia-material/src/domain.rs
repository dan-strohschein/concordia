//! Sky and fog-volume materials on the CPU (M21 21.17, ADR-0441 7): the oracle the renderer's sky
//! pass, its sky captures, its fog-volume injection and the path tracers match.

use concordia_core::math::Vec2;
use concordia_material_graph::{FOG_DENSITY, FogIn, SkyIn, UiIn, equirect_dir};

use crate::program::MaterialProgram;
use crate::texture::SceneTexture;

/// A texture reader: the program's shader texture `k` at a UV, linear RGBA.
pub type Sampler<'a> = &'a dyn Fn(usize, [f32; 2]) -> [f32; 4];

/// The sky's radiance toward `input.eye` (its root slab's emissive × emissive_strength, driven),
/// before the environment's intensity.
pub fn sky_radiance(program: &MaterialProgram, input: &SkyIn, sample: Sampler<'_>) -> [f32; 3] {
    let driven = program.driven(&input.shader_in(), sample);
    driven
        .program
        .slabs()
        .first()
        .map_or([0.0; 3], |(_, slab)| {
            slab.emissive.map(|e| finite(e * slab.emissive_strength))
        })
}

/// A fog volume's medium at one point, before the volume's density multiplier and edge fade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogPoint {
    /// Extinction per metre; negative removes fog (M21 21.86), the renderer clamping the sum.
    pub density: f32,
    /// The fraction of extinction that scatters, linear RGB in 0..1.
    pub albedo: [f32; 3],
    /// Light emitted per metre, linear RGB (≥ 0).
    pub emission: [f32; 3],
}

/// The medium a fog material gives at `input`: its root slab's base colour (albedo) and emission,
/// and `fog.density` (1 when undriven; signed, non-finite reads 0), as the GPU's
/// `fog_volume_media` reads them.
pub fn fog_point(program: &MaterialProgram, input: &FogIn, sample: Sampler<'_>) -> FogPoint {
    let drives = program
        .shader()
        .map(|s| s.eval(&input.shader_in(), sample))
        .unwrap_or_default();
    let density = drives
        .iter()
        .find(|d| d.target == FOG_DENSITY)
        .map_or(1.0, |d| {
            let x = d.value.c[0];
            if x.is_finite() { x } else { 0.0 }
        });
    let driven = program.with_drives(&drives);
    let Some((_, slab)) = driven.program.slabs().first() else {
        return FogPoint {
            density: 0.0,
            albedo: [0.0; 3],
            emission: [0.0; 3],
        };
    };
    FogPoint {
        density,
        albedo: [0, 1, 2].map(|i| slab.base_color[i].clamp(0.0, 1.0)),
        emission: slab.emissive.map(|e| finite(e * slab.emissive_strength)),
    }
}

/// A UI material's straight-alpha linear colour at `input` (M21 21.40): its root slab's base
/// colour, driven, clamped to 0..1 (transparent without a slab).
pub fn ui_color(program: &MaterialProgram, input: &UiIn, sample: Sampler<'_>) -> [f32; 4] {
    let driven = program.driven(&input.shader_in(), sample);
    driven
        .program
        .slabs()
        .first()
        .map_or([0.0; 4], |(_, slab)| {
            slab.base_color.map(|c| {
                if c.is_finite() {
                    c.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
        })
}

/// `x` when finite and positive, else 0 (as the GPU's `sg_positive`).
fn finite(x: f32) -> f32 {
    if x.is_finite() { x.max(0.0) } else { 0.0 }
}

/// Reads shader texture `k` from `textures` (indexed as the program's `shader_textures`); a
/// missing one reads white, as the GPU's unbound slot does.
pub fn texture_sampler(
    textures: &[Option<SceneTexture>],
) -> impl Fn(usize, [f32; 2]) -> [f32; 4] + '_ {
    move |k, uv| {
        textures
            .get(k)
            .and_then(Option::as_ref)
            .map_or([1.0; 4], |t| t.sample(Vec2::from_array(uv)))
    }
}

/// The sky's radiance over a `width` x `height` equirect panorama (`equirect_dir` at each texel,
/// averaged over 2 x 2 sub-texel directions), row by row from the top: the capture image-based
/// lighting and the tracers' sky sampling are made from.
pub fn sky_texels(
    program: &MaterialProgram,
    input: &SkyIn,
    sample: Sampler<'_>,
    (width, height): (usize, usize),
) -> Vec<[f32; 3]> {
    debug_assert!(
        width > 0 && height > 0,
        "sky_texels needs a non-empty panorama"
    );
    let mut texels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 3];
            for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let uv = [
                    (x as f32 + sx) / width as f32,
                    (y as f32 + sy) / height as f32,
                ];
                let at = SkyIn {
                    eye: equirect_dir(uv),
                    ..*input
                };
                let r = sky_radiance(program, &at, sample);
                (0..3).for_each(|c| sum[c] += r[c] * 0.25);
            }
            texels.push(sum);
        }
    }
    texels
}
