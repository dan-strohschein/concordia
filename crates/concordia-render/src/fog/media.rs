//! Fog volumes (M21 21.17): each `FogVolume` entity's fog-domain material, run per froxel inside
//! its box or ellipsoid (`fog_volumes.slang`), adds scattering, extinction and emission to the
//! froxel volume's media textures, which `fog.integrate` folds in with the world's fog. One froxel
//! system: the volumes ride the same grid, lighting and integration as `Fog`.

use std::collections::BTreeMap;

use concordia_material::MaterialProgram;
use concordia_material_graph::FOG_DENSITY;
use concordia_render_types::{FOG_VOLUME_ROWS, FogVolumePlacement};
use concordia_rhi::{Device, Pipeline};

use crate::RenderError;
use crate::pipelines::Pipelines;
use crate::shape::ShaderShape;

/// Threads per group along each axis (`fog_volume_media`'s `numthreads`).
pub(crate) const MEDIA_GROUP: u32 = 4;

/// Rows of one volume's block (`fog_volumes.slang`'s `VolumeRows`).
pub(crate) const VOLUME_ROWS: usize = FOG_VOLUME_ROWS + 4;

/// One volume to inject: its kernel and its block's bindless index.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MediaVolume {
    pub(crate) kernel: Pipeline,
    pub(crate) rows: u32,
}

/// The drive of `program`'s graph that sets the density (`FOG_DENSITY_DRIVE`), when the kernel
/// runs the graph (`shader`).
pub(crate) fn density_drive(
    program: &MaterialProgram,
    shader: Option<&ShaderShape>,
) -> Option<usize> {
    program
        .shader()
        .and_then(|s| s.drives().iter().position(|d| d.target == FOG_DENSITY))
        .filter(|_| shader.is_some())
}

/// The kernel injecting volumes of a material with `program` (shaped by `shader`).
pub(crate) fn media_kernel(
    device: &dyn Device,
    pipelines: &mut Pipelines,
    program: &MaterialProgram,
    shader: Option<&ShaderShape>,
) -> Result<Pipeline, RenderError> {
    let density = density_drive(program, shader);
    let defines: BTreeMap<String, String> = density
        .map(|d| ("FOG_DENSITY_DRIVE".to_string(), d.to_string()))
        .into_iter()
        .collect();
    pipelines.material_kernel(
        device,
        ("fog_volumes.slang", "fog_volume_media"),
        shader,
        defines,
    )
}

/// A volume's block: its placement, its material's undriven albedo, emission and strength, the
/// material's first row, and the froxels it covers (the whole `grid`).
pub(crate) fn volume_rows(
    placement: &FogVolumePlacement,
    program: &MaterialProgram,
    material_row: u32,
    grid: [u32; 3],
) -> Vec<u8> {
    let (albedo, emissive) = program
        .slabs()
        .first()
        .map_or(([0.0; 4], [0.0; 4]), |(_, s)| {
            let [r, g, b, _] = s.base_color;
            let [er, eg, eb] = s.emissive;
            ([r, g, b, 0.0], [er, eg, eb, s.emissive_strength])
        });
    let floats = placement
        .rows()
        .into_iter()
        .chain([albedo, emissive])
        .flatten()
        .map(f32::to_bits);
    let words = [0, 0, 0, material_row, grid[0], grid[1], grid[2], 0];
    let bytes: Vec<u8> = floats.chain(words).flat_map(u32::to_le_bytes).collect();
    debug_assert_eq!(bytes.len(), VOLUME_ROWS * 16);
    bytes
}

/// Groups covering `grid` for `fog_volume_media`.
pub(crate) fn media_groups(grid: [u32; 3]) -> [u32; 3] {
    grid.map(|n| n.div_ceil(MEDIA_GROUP))
}
