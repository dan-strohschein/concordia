//! The froxel volume on the GPU (M9 9.8a2): two 3D textures the size of the grid, `fog.inject`
//! (each froxel's in-scattered light from the sun and the clustered lights, through their shadows)
//! and `fog.integrate` (front to back along each column: scattered light and transmittance up to
//! each slice's far side), recorded as graph passes before the forward pass, which applies them.

use std::num::NonZeroU32;

use concordia_render_types::Fog;
use concordia_rhi::{
    Buffer, Command, Device, Format, Layout, Pipeline, Texture, TextureDesc, TextureDimension,
    TextureUsage,
};
use concordia_shaders::ShaderCompiler;

use super::FogSettings;
use super::froxel::{FroxelCamera, param_rows};
use crate::RenderError;
use crate::gpu::Uploads;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};

/// Both textures' format: RGB light (exposed) and, integrated, transmittance in alpha.
const FORMAT: Format = Format::Rgba16Float;
/// Threads per group across and down (`fog.slang`).
const GROUP: u32 = 8;

/// The volume's textures and kernels, kept between frames (rebuilt when the grid changes).
#[derive(Default)]
pub(crate) struct FogVolume {
    textures: Option<Textures>,
    kernels: Option<[Pipeline; 2]>,
}

struct Textures {
    grid: [u32; 3],
    /// In-scattered light per froxel, then the integrated volume.
    textures: [Texture; 2],
    /// Their 3D bindless indices.
    indices: [u32; 2],
}

/// One frame's fog: its parameter block, textures and kernels.
pub(crate) struct FogFrame {
    /// The parameter block's bindless index (the frame block's `fog.x` − 1).
    pub(crate) params: u32,
    /// The parameter block (the frame keeps it until retired).
    pub(crate) buffer: Buffer,
    grid: [u32; 3],
    textures: [Texture; 2],
    kernels: [Pipeline; 2],
}

impl FogVolume {
    /// This frame's volume for `fog` seen by `camera`, its parameter block uploaded with `up`.
    pub(crate) fn prepare(
        &mut self,
        (device, compiler): (&dyn Device, &dyn ShaderCompiler),
        up: &mut Uploads,
        settings: &FogSettings,
        fog: &Fog,
        camera: &FroxelCamera,
    ) -> Result<FogFrame, RenderError> {
        settings.validate()?;
        fog.validate()
            .map_err(|e| RenderError::InvalidSettings(e.to_string()))?;
        let kernels = self.kernels(device, compiler)?;
        let textures = self.textures(device, settings.grid)?;
        let rows = param_rows(settings, camera, fog, textures.indices);
        let bytes: Vec<u8> = rows
            .iter()
            .flatten()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let buffer = up.buffer(device, &bytes, "fog params")?;
        Ok(FogFrame {
            params: device.buffer_index(buffer)?.0,
            buffer,
            grid: settings.grid,
            textures: textures.textures,
            kernels,
        })
    }

    fn kernels(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<[Pipeline; 2], RenderError> {
        if let Some(k) = self.kernels {
            return Ok(k);
        }
        let compile =
            |entry| crate::pipelines::compute_pipeline(device, compiler, "fog.slang", entry);
        let k = [compile("fog_inject")?, compile("fog_integrate")?];
        self.kernels = Some(k);
        Ok(k)
    }

    fn textures(&mut self, device: &dyn Device, grid: [u32; 3]) -> Result<&Textures, RenderError> {
        if self.textures.as_ref().is_some_and(|t| t.grid != grid) {
            // Frames in flight may still read the old ones.
            device.wait_idle()?;
            self.release(device);
        }
        if self.textures.is_none() {
            let make = |label: &str| device.create_texture(&desc(grid, label));
            let textures = [make("fog scattering")?, make("fog integrated")?];
            let indices = [
                device.texture_index(textures[0])?.0,
                device.texture_index(textures[1])?.0,
            ];
            self.textures = Some(Textures {
                grid,
                textures,
                indices,
            });
        }
        self.textures
            .as_ref()
            .ok_or_else(|| RenderError::Shader("fog textures".into()))
    }

    /// Frees the textures (the next frame with fog makes new ones).
    pub(crate) fn release(&mut self, device: &dyn Device) {
        if let Some(t) = self.textures.take() {
            t.textures.iter().for_each(|&x| device.destroy_texture(x));
        }
    }
}

fn desc(grid: [u32; 3], label: &str) -> TextureDesc {
    let side = |n: u32| NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN);
    TextureDesc {
        width: side(grid[0]),
        height: side(grid[1]),
        depth: side(grid[2]),
        dimension: TextureDimension::D3,
        format: FORMAT,
        usage: TextureUsage::SAMPLED | TextureUsage::STORAGE | TextureUsage::BINDLESS,
        label: label.into(),
        ..TextureDesc::default()
    }
}

impl FogFrame {
    /// Adds `fog.inject` (reading the shadow maps in `sampled`) and `fog.integrate` to `graph`, with
    /// `frame` the frame block's bindless index; returns the integrated volume for the forward pass.
    pub(crate) fn add_passes(
        self,
        graph: &mut RenderGraph,
        frame: u32,
        sampled: &[GraphTexture],
    ) -> GraphTexture {
        let import = |graph: &mut RenderGraph, k: usize| {
            graph.import_texture(
                if k == 0 {
                    "fog scattering"
                } else {
                    "fog integrated"
                },
                self.textures[k],
                desc(self.grid, ""),
                Layout::Undefined,
                Some(Layout::ShaderRead),
            )
        };
        let (scatter, integrated) = (import(graph, 0), import(graph, 1));
        let [x, y, z] = self.grid;
        let push = Command::PushConstants(
            [self.params, frame, 0, 0]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect(),
        );
        let groups = [x.div_ceil(GROUP), y.div_ceil(GROUP)];
        let inject = vec![
            Command::SetPipeline(self.kernels[0]),
            push.clone(),
            Command::Dispatch {
                groups: [groups[0], groups[1], z],
            },
        ];
        let integrate = vec![
            Command::SetPipeline(self.kernels[1]),
            push,
            Command::Dispatch {
                groups: [groups[0], groups[1], 1],
            },
        ];
        add_compute(graph, "fog.inject", sampled, scatter, inject);
        add_compute(graph, "fog.integrate", &[scatter], integrated, integrate);
        integrated
    }
}

/// A compute pass of `commands` sampling `reads` and writing `write` as storage.
fn add_compute(
    graph: &mut RenderGraph,
    name: &'static str,
    reads: &[GraphTexture],
    write: GraphTexture,
    commands: Vec<Command>,
) {
    let reads = reads.to_vec();
    graph.add_pass_recorded(
        name,
        move |p| {
            for t in &reads {
                p.uses(*t, Use::SampledRead);
            }
            p.uses(write, Use::StorageWrite);
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(commands.iter().cloned());
            Ok(())
        })),
    );
}
