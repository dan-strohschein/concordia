//! The froxel volume on the GPU (M9 9.8a2): two 3D textures the size of the grid, `fog.inject`
//! (each froxel's in-scattered light from the sun and the clustered lights, through their shadows)
//! and `fog.integrate` (front to back along each column: scattered light and transmittance up to
//! each slice's far side), recorded as graph passes before the forward pass, which applies them.
//! The lighting volume (M9 9.8b1) shares the grid: `volume.light` writes, per froxel, the
//! irradiance GI's radiance cache holds facing each axis direction, which `fog.inject` scatters and
//! translucent surfaces read; it runs with a cache to read and fog or a translucent surface to
//! light, with or without fog. Fog volumes (M21 21.17, `media.rs`) add their media to two more
//! textures (`fog.media`) that `fog.integrate` reads; they integrate with or without a `Fog`.

use std::num::NonZeroU32;

use concordia_render_types::Fog;
use concordia_rhi::{
    Buffer, Command, Device, Format, Layout, Pipeline, Texture, TextureDesc, TextureDimension,
    TextureUsage,
};
use concordia_shaders::ShaderCompiler;

use super::FogSettings;
use super::froxel::{FroxelCamera, param_rows};
use super::media::{MediaVolume, media_groups};
use crate::RenderError;
use crate::gpu::Uploads;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};

/// Both textures' format: RGB light (exposed) and, integrated, transmittance in alpha.
const FORMAT: Format = Format::Rgba16Float;
/// Threads per group across and down (`fog.slang`).
const GROUP: u32 = 8;

/// The lighting volume's faces (`fog_volume.slang`'s `LIGHT_FACES`: an ambient cube).
const LIGHT_FACES: u32 = 6;

/// The volume's textures and kernels, kept between frames (rebuilt when the grid changes).
#[derive(Default)]
pub(crate) struct FogVolume {
    textures: Option<Textures>,
    /// The lighting volume's texture (M9 9.8b1), made when first needed.
    light: Option<Textures>,
    /// Fog volumes' media and emission (M21 21.17), made when first needed.
    media: Option<Textures>,
    kernels: Option<[Pipeline; 4]>,
}

struct Textures {
    grid: [u32; 3],
    /// In-scattered light per froxel, then the integrated volume (the lighting volume: one).
    textures: Vec<Texture>,
    /// Their 3D bindless indices.
    indices: Vec<u32>,
}

/// What a frame's volume holds.
pub(crate) struct VolumeJob<'a> {
    /// The fog to integrate (None: no fog).
    pub(crate) fog: Option<&'a Fog>,
    /// The radiance cache table the lighting volume reads (None: no lighting volume).
    pub(crate) cache: Option<u32>,
    /// Fog volumes to inject (M21 21.17).
    pub(crate) media: Vec<MediaVolume>,
}

/// One frame's volume: its parameter block, textures and kernels.
pub(crate) struct FogFrame {
    /// The parameter block's bindless index (the frame block's `fog.x` − 1 with fog, `fog.y` − 1
    /// with the lighting volume).
    pub(crate) params: u32,
    /// The parameter block (the frame keeps it until retired).
    pub(crate) buffer: Buffer,
    /// The fog's scattering and integrated textures (None: no fog).
    textures: Option<[Texture; 2]>,
    /// The lighting volume's texture (None: none).
    light: Option<Texture>,
    /// The fog volumes' media and emission textures, and the volumes (M21 21.17).
    media: Option<([Texture; 2], Vec<MediaVolume>)>,
    grid: [u32; 3],
    kernels: [Pipeline; 4],
}

impl FogVolume {
    /// This frame's volume for `job` seen by `camera`, its parameter block uploaded with `up`; None
    /// when it holds neither fog nor lighting, or the device has no 3D textures.
    pub(crate) fn prepare(
        &mut self,
        (device, compiler): (&dyn Device, &dyn ShaderCompiler),
        up: &mut Uploads,
        settings: &FogSettings,
        job: VolumeJob<'_>,
        camera: &FroxelCamera,
    ) -> Result<Option<FogFrame>, RenderError> {
        // The volume is 3D textures: a device without them renders no fog (M9 9.10a2).
        let empty = job.fog.is_none() && job.cache.is_none() && job.media.is_empty();
        if empty || device.caps().max_texture_3d == 0 {
            return Ok(None);
        }
        settings.validate()?;
        let clear = Fog {
            density: 0.0,
            ..Fog::default()
        };
        let fog = job.fog.unwrap_or(&clear);
        fog.validate()
            .map_err(|e| RenderError::InvalidSettings(e.to_string()))?;
        let kernels = self.kernels(device, compiler)?;
        let grid = settings.grid;
        let fogged = match job.fog.is_some() || !job.media.is_empty() {
            true => {
                let t = self.textures(device, grid)?;
                Some(([t.textures[0], t.textures[1]], [t.indices[0], t.indices[1]]))
            }
            false => None,
        };
        let media = match job.media.is_empty() {
            false => {
                let t = self.media(device, grid)?;
                Some((
                    [t.textures[0], t.textures[1]],
                    [t.indices[0] + 1, t.indices[1]],
                ))
            }
            true => None,
        };
        let light = match job.cache {
            Some(table) => {
                let t = self.light(device, grid)?;
                Some((t.textures[0], [t.indices[0], table + 1, 0, 0]))
            }
            None => None,
        };
        let rows = param_rows(
            settings,
            camera,
            fog,
            (
                {
                    let [a, b] = fogged.map_or([0; 2], |(_, i)| i);
                    let [c, d] = media.map_or([0; 2], |(_, i)| i);
                    [a, b, c, d]
                },
                light.map_or([0; 4], |(_, row)| row),
            ),
        );
        let bytes: Vec<u8> = rows
            .iter()
            .flatten()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let buffer = up.buffer(device, &bytes, "fog params")?;
        Ok(Some(FogFrame {
            params: device.buffer_index(buffer)?.0,
            buffer,
            textures: fogged.map(|(t, _)| t),
            light: light.map(|(t, _)| t),
            media: media.map(|(t, _)| (t, job.media)),
            grid,
            kernels,
        }))
    }

    fn kernels(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<[Pipeline; 4], RenderError> {
        if let Some(k) = self.kernels {
            return Ok(k);
        }
        let compile =
            |entry| crate::pipelines::compute_pipeline(device, compiler, "fog.slang", entry);
        let k = [
            compile("fog_inject")?,
            compile("fog_integrate")?,
            compile("fog_light")?,
            compile("fog_media_clear")?,
        ];
        self.kernels = Some(k);
        Ok(k)
    }

    fn textures(&mut self, device: &dyn Device, grid: [u32; 3]) -> Result<&Textures, RenderError> {
        self.regrid(device, grid)?;
        if self.textures.is_none() {
            let labels = ["fog scattering", "fog integrated"];
            self.textures = Some(Textures::new(device, grid, labels.map(|l| desc(grid, l)))?);
        }
        self.textures
            .as_ref()
            .ok_or_else(|| RenderError::Shader("fog textures".into()))
    }

    fn light(&mut self, device: &dyn Device, grid: [u32; 3]) -> Result<&Textures, RenderError> {
        self.regrid(device, grid)?;
        if self.light.is_none() {
            self.light = Some(Textures::new(
                device,
                grid,
                [light_desc(grid, "volume light")],
            )?);
        }
        self.light
            .as_ref()
            .ok_or_else(|| RenderError::Shader("volume light texture".into()))
    }

    fn media(&mut self, device: &dyn Device, grid: [u32; 3]) -> Result<&Textures, RenderError> {
        self.regrid(device, grid)?;
        if self.media.is_none() {
            let labels = ["fog media", "fog emission"];
            self.media = Some(Textures::new(device, grid, labels.map(|l| desc(grid, l)))?);
        }
        self.media
            .as_ref()
            .ok_or_else(|| RenderError::Shader("fog media textures".into()))
    }

    /// Frees textures made for another grid.
    fn regrid(&mut self, device: &dyn Device, grid: [u32; 3]) -> Result<(), RenderError> {
        let stale = |t: &Option<Textures>| t.as_ref().is_some_and(|t| t.grid != grid);
        if stale(&self.textures) || stale(&self.light) || stale(&self.media) {
            // Frames in flight may still read the old ones.
            device.wait_idle()?;
            self.release(device);
        }
        Ok(())
    }

    /// Frees the textures (the next frame with fog or lighting makes new ones).
    pub(crate) fn release(&mut self, device: &dyn Device) {
        for t in [self.textures.take(), self.light.take(), self.media.take()]
            .into_iter()
            .flatten()
        {
            t.textures.iter().for_each(|&x| device.destroy_texture(x));
        }
    }
}

impl Textures {
    /// Textures of `descs`, made for `grid`.
    fn new<const N: usize>(
        device: &dyn Device,
        grid: [u32; 3],
        descs: [TextureDesc; N],
    ) -> Result<Self, RenderError> {
        let mut textures = Vec::with_capacity(N);
        let mut indices = Vec::with_capacity(N);
        for d in &descs {
            let t = device.create_texture(d)?;
            textures.push(t);
            indices.push(device.texture_index(t)?.0);
        }
        Ok(Self {
            grid,
            textures,
            indices,
        })
    }
}

/// The lighting volume's texture: the grid six times across, one copy per face.
fn light_desc(grid: [u32; 3], label: &str) -> TextureDesc {
    desc([grid[0] * LIGHT_FACES, grid[1], grid[2]], label)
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
    /// Whether it integrates fog (the frame block's `fog.x`).
    pub(crate) fn fogged(&self) -> bool {
        self.textures.is_some()
    }

    /// Whether it holds the lighting volume (the frame block's `fog.y`).
    pub(crate) fn lit(&self) -> bool {
        self.light.is_some()
    }

    /// Adds `volume.light` (reading GI's radiance cache), then `fog.inject` (reading the shadow
    /// maps in `sampled` and the lighting volume) and `fog.integrate` to `graph`, with `frame` the
    /// frame block's bindless index and `materials` the material buffer's (fog volumes read their
    /// materials' rows); returns what the forward pass samples.
    pub(crate) fn add_passes(
        self,
        graph: &mut RenderGraph,
        (frame, materials): (u32, u32),
        sampled: &[GraphTexture],
    ) -> Vec<GraphTexture> {
        let [x, y, z] = self.grid;
        let push = Command::PushConstants(
            [self.params, frame, 0, 0]
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect(),
        );
        let groups = [x.div_ceil(GROUP), y.div_ceil(GROUP)];
        let dispatch = |kernel: Pipeline, depth: u32| {
            vec![
                Command::SetPipeline(kernel),
                push.clone(),
                Command::Dispatch {
                    groups: [groups[0], groups[1], depth],
                },
            ]
        };
        let mut out = Vec::new();
        let mut reads = sampled.to_vec();
        if let Some(texture) = self.light {
            let light = graph.import_texture(
                "volume light",
                texture,
                light_desc(self.grid, ""),
                Layout::Undefined,
                Some(Layout::ShaderRead),
            );
            add_compute(
                graph,
                "volume.light",
                &[],
                &[light],
                dispatch(self.kernels[2], z),
            );
            reads.push(light);
            out.push(light);
        }
        if let Some(textures) = self.textures {
            let import = |graph: &mut RenderGraph, k: usize, label: &'static str| {
                graph.import_texture(
                    label,
                    textures[k],
                    desc(self.grid, ""),
                    Layout::Undefined,
                    Some(Layout::ShaderRead),
                )
            };
            let scatter = import(graph, 0, "fog scattering");
            let integrated = import(graph, 1, "fog integrated");
            add_compute(
                graph,
                "fog.inject",
                &reads,
                &[scatter],
                dispatch(self.kernels[0], z),
            );
            let mut integrate_reads = vec![scatter];
            if let Some((media, volumes)) = &self.media {
                let written = self.add_media(graph, (frame, materials), *media, volumes);
                integrate_reads.extend(written);
            }
            add_compute(
                graph,
                "fog.integrate",
                &integrate_reads,
                &[integrated],
                dispatch(self.kernels[1], 1),
            );
            out.push(integrated);
        }
        out
    }
}

impl FogFrame {
    /// Adds `fog.media`: clears the media textures, then each volume adds its medium; returns the
    /// textures written.
    fn add_media(
        &self,
        graph: &mut RenderGraph,
        (frame, materials): (u32, u32),
        media: [Texture; 2],
        volumes: &[MediaVolume],
    ) -> [GraphTexture; 2] {
        let [x, y, z] = self.grid;
        let written = [("fog media", media[0]), ("fog emission", media[1])].map(|(label, t)| {
            graph.import_texture(
                label,
                t,
                desc(self.grid, ""),
                Layout::Undefined,
                Some(Layout::ShaderRead),
            )
        });
        let words = |w: [u32; 4]| -> Vec<u8> { w.iter().flat_map(|w| w.to_le_bytes()).collect() };
        let mut commands = vec![
            Command::SetPipeline(self.kernels[3]),
            Command::PushConstants(words([self.params, frame, 0, 0])),
            Command::Dispatch {
                groups: [x.div_ceil(GROUP), y.div_ceil(GROUP), z],
            },
        ];
        for v in volumes {
            commands.extend([
                Command::SetPipeline(v.kernel),
                Command::PushConstants(words([self.params, frame, v.rows, materials])),
                Command::Dispatch {
                    groups: media_groups(self.grid),
                },
            ]);
        }
        add_compute(graph, "fog.media", &[], &written, commands);
        written
    }
}

/// A compute pass of `commands` sampling `reads` and writing `writes` as storage.
fn add_compute(
    graph: &mut RenderGraph,
    name: &'static str,
    reads: &[GraphTexture],
    writes: &[GraphTexture],
    commands: Vec<Command>,
) {
    let reads = reads.to_vec();
    let writes = writes.to_vec();
    graph.add_pass_recorded(
        name,
        move |p| {
            for t in &reads {
                p.uses(*t, Use::SampledRead);
            }
            for t in &writes {
                p.uses(*t, Use::StorageWrite);
            }
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(commands.iter().cloned());
            Ok(())
        })),
    );
}
