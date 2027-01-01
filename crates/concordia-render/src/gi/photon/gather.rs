//! Photon's final gather (M9 9.6a, 9.6b): each pixel of a half-resolution target sends
//! cosine-weighted rays from the camera prepass's surface (its normal, and its position from the
//! view distance the prepass keeps), the tracer chain resolves them, and their mean radiance (× π:
//! irradiance) is blended with last frame's at the same surface (reprojected through last frame's
//! view into the other texture of a pair, kept where the view distance agrees) into the target the
//! forward pass reads for diffuse GI. A change in the scene restarts the blend. Three dispatches:
//! `gather_rays`, the tracer's, `gather_resolve` (`shaders/gather.slang`), then 9.7b's filter.
//! Reflections gather one lobe each (M9 9.7c): the first closure's, the second's and a haze lobe,
//! from the prepass's normals and its lobes target.

use std::num::NonZeroU32;

use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::{Command, Device, Format, Pipeline, Texture, TextureDesc, TextureUsage};
use concordia_shaders::ShaderCompiler;

use super::tracer::{RayBatch, TraceScene, Tracer};
use crate::RenderError;
use crate::gi::Slot;
use crate::pipelines::compute_pipeline;

/// The target's format (irradiance in lux, unexposed).
pub(crate) const GATHER: Format = Format::Rgba16Float;
/// How the target is made.
pub(crate) const GATHER_USAGE: TextureUsage = TextureUsage::SAMPLED
    .union(TextureUsage::BINDLESS)
    .union(TextureUsage::STORAGE)
    .union(TextureUsage::COPY_SRC);
/// Threads per group.
const GROUP: u32 = 64;
/// A group's pixels along a side (`gather.slang`'s `GATHER_TILE`).
const TILE: u32 = 8;

/// Frames after a reset in which a frame weighs at least `SETTLE_WEIGHT`: what the gather reads
/// (the cards' radiosity, the radiance cache) is still converging then, and a mean over every
/// frame since the change would lag it (M9 9.10a1's dynamics gate: 8 frames to 90%).
const SETTLE_FRAMES: u32 = 8;
const SETTLE_WEIGHT: f32 = 0.5;

/// The weight of this frame's estimate, `frames` after a reset: the mean of the frames so far,
/// at least `SETTLE_WEIGHT` while the inputs settle and at least `floor` after.
fn blend_weight(frames: u32, floor: f32) -> f32 {
    let settle = if frames < SETTLE_FRAMES {
        SETTLE_WEIGHT
    } else {
        0.0
    };
    (1.0 / (frames + 1) as f32).max(floor).max(settle)
}

/// The camera's prepass as the gather reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GiScreen {
    /// The prepass normals target's bindless index (`pipelines::PREPASS_NORMALS`: octahedral
    /// normal, roughness, 1 + view distance where drawn).
    pub normals: u32,
    /// Its size.
    pub size: (u32, u32),
    /// The camera's world → clip as the prepass was drawn (moved by the frame's sub-pixel jitter),
    /// clip → world and position.
    pub view_proj: Mat4,
    pub inv_view_proj: Mat4,
    pub eye: Vec3,
    /// The prepass lobes target's bindless index, when drawn (`pipelines::PREPASS_LOBES`, M9
    /// 9.7c: the second closure's normal and 1 + roughness, and ±(1 + the haze roughness)).
    pub lobes: Option<u32>,
}

/// Which of a pixel's specular lobes a reflections gather traces (M9 9.7c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReflectionLobe {
    /// The first closure's (the prepass normals target's normal and roughness).
    First,
    /// The second closure's (a clear coat's base, or a mix's second slab).
    Second,
    /// The haze lobe of the first of the first two closures that has one.
    Haze,
}

impl ReflectionLobe {
    /// Every lobe, in the frame block's order.
    pub(crate) const ALL: [Self; 3] = [Self::First, Self::Second, Self::Haze];

    /// Its number in the shaders.
    pub(crate) fn index(self) -> u32 {
        match self {
            Self::First => 0,
            Self::Second => 1,
            Self::Haze => 2,
        }
    }
}

/// What a gather gathers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GatherKind {
    /// Irradiance: cosine-weighted rays about the normal, π × their mean radiance.
    Diffuse,
    /// Reflected radiance (M9 9.7a): rays sampling the GGX lobe of the surface's roughness about
    /// the mirror direction, their mean radiance.
    Specular,
}

/// How the gather samples.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GatherSettings {
    pub kind: GatherKind,
    /// Rays per target pixel a frame.
    pub rays: u32,
    /// The smallest weight a frame gets (1 / floor frames of history).
    pub floor: f32,
    /// The lobe a reflections gather traces (diffuse gathers ignore it).
    pub lobe: ReflectionLobe,
    /// The card texels round each hit its radiance averages, as a radius (0: the hit's own;
    /// M9 9.7d).
    pub hit_texels: u32,
}

impl Default for GatherSettings {
    fn default() -> Self {
        Self {
            kind: GatherKind::Diffuse,
            rays: 8,
            floor: 0.1,
            lobe: ReflectionLobe::First,
            hit_texels: 0,
        }
    }
}

impl GatherSettings {
    /// Reflections: fewer rays (a lobe is narrower than a hemisphere), each hit's card radiance
    /// averaged over the texels within 2 (a glossy lobe's rays spread over many texels, a
    /// mirror's don't, and would show the radiosity's noise as grain; M9 9.7d).
    pub(crate) fn specular() -> Self {
        Self {
            kind: GatherKind::Specular,
            rays: 4,
            hit_texels: super::card_light::REFLECTION_TEXELS,
            ..Self::default()
        }
    }

    /// These settings for `lobe`'s reflections.
    pub(crate) fn for_lobe(self, lobe: ReflectionLobe) -> Self {
        Self { lobe, ..self }
    }
}

/// A gather target read back: its texels row by row, and its size (tests).
#[cfg(test)]
pub(crate) type GatherImage = (Vec<[f32; 4]>, (u32, u32));

/// One frame's gather: its pass's name, its commands, the target it writes, the history it reads
/// (the pair's other texture) and the filtered display it writes (M9 9.7b), each with whether this
/// is its first use.
pub(crate) struct GatherWork {
    pub name: &'static str,
    pub commands: Vec<Command>,
    pub target: (Texture, bool),
    pub history: (Texture, bool),
    pub display: (Texture, bool),
    pub size: (u32, u32),
}

/// The pair of targets: textures, bindless indices, whether each has been written, and which was
/// written last.
#[derive(Debug, Clone, Copy)]
struct Pair {
    textures: [Texture; 2],
    indices: [u32; 2],
    written: [bool; 2],
    latest: usize,
    size: (u32, u32),
    /// The filtered texture the forward pass reads, and whether it has been written.
    display: (Texture, u32, bool),
}

/// The gather's pipelines, buffers and target.
pub(crate) struct Gather {
    rays_kernel: Pipeline,
    resolve: Pipeline,
    filter: Pipeline,
    settings: GatherSettings,
    params: Slot,
    rays: Slot,
    hits: Slot,
    pair: Option<Pair>,
    frames: u32,
    /// Last frame's view (world → clip) and eye, for reprojection.
    last_view: Option<(Mat4, Vec3)>,
    /// The radiance cache's table, where long rays end (M9 9.6c; none: they trace on).
    cache: Option<u32>,
    /// The radiance cache's table, which lights the hits' indirect light (M9 9.7d; reflections).
    hit_cache: Option<u32>,
}

impl Gather {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        settings: GatherSettings,
    ) -> Result<Self, RenderError> {
        if settings.rays == 0 || !(settings.floor > 0.0 && settings.floor <= 1.0) {
            return Err(RenderError::InvalidSettings(format!(
                "gather: {} rays and floor {} (rays ≥ 1, floor in (0, 1])",
                settings.rays, settings.floor
            )));
        }
        Ok(Self {
            rays_kernel: compute_pipeline(device, compiler, "gather.slang", "gather_rays")?,
            resolve: compute_pipeline(device, compiler, "gather.slang", "gather_resolve")?,
            filter: compute_pipeline(device, compiler, "gather.slang", "gather_filter")?,
            settings,
            params: Slot::default(),
            rays: Slot::gpu(),
            hits: Slot::gpu(),
            pair: None,
            frames: 0,
            last_view: None,
            cache: None,
            hit_cache: None,
        })
    }

    /// The pair for `screen` (half its size), made on first use or when the size changes.
    fn ensure_pair(&mut self, device: &dyn Device, screen: &GiScreen) -> Result<Pair, RenderError> {
        let size = (screen.size.0.div_ceil(2), screen.size.1.div_ceil(2));
        if let Some(pair) = self.pair.filter(|p| p.size == size) {
            return Ok(pair);
        }
        if let Some(old) = self.pair.take() {
            old.textures.iter().for_each(|t| device.destroy_texture(*t));
            device.destroy_texture(old.display.0);
        }
        let side = |v: u32| NonZeroU32::new(v).unwrap_or(NonZeroU32::MIN);
        let make = || {
            device.create_texture(&TextureDesc {
                width: side(size.0),
                height: side(size.1),
                format: GATHER,
                usage: GATHER_USAGE,
                label: self.name().into(),
                ..TextureDesc::default()
            })
        };
        let textures = [make()?, make()?];
        let display = make()?;
        let pair = Pair {
            display: (display, device.texture_index(display)?.0, false),
            textures,
            indices: [
                device.texture_index(textures[0])?.0,
                device.texture_index(textures[1])?.0,
            ],
            written: [false; 2],
            latest: 0,
            size,
        };
        self.pair = Some(pair);
        self.reset();
        Ok(pair)
    }

    /// This frame's radiance cache table (bindless; `None`: rays trace on to the sky).
    pub(crate) fn set_cache(&mut self, table: Option<u32>) {
        self.cache = table;
    }

    /// This frame's radiance cache table for lighting hits (M9 9.7d): a hit's card radiance
    /// takes its indirect part from the cache in place of the card's radiosity (`None`: the
    /// card's own).
    pub(crate) fn set_hit_cache(&mut self, table: Option<u32>) {
        self.hit_cache = table;
    }

    /// The scene changed: the next frame starts the blend over (reprojection still finds where).
    pub(crate) fn reset(&mut self) {
        self.frames = 0;
    }

    /// This frame's gather over `screen`, traced by `tracer` through `scene`.
    pub(crate) fn record(
        &mut self,
        device: &dyn Device,
        screen: &GiScreen,
        tracer: &dyn Tracer,
        scene: &TraceScene,
        voxel: f32,
    ) -> Result<GatherWork, RenderError> {
        let mut pair = self.ensure_pair(device, screen)?;
        let (read, write) = (pair.latest, 1 - pair.latest);
        let size = pair.size;
        // Whole tiles of pixels (`gather_pixel`).
        let places = size.0.next_multiple_of(TILE) * size.1.next_multiple_of(TILE);
        let count = places * self.settings.rays;
        self.rays
            .ensure(device, u64::from(count) * 32, "gather rays")?;
        self.hits
            .ensure(device, u64::from(count) * 16, "gather hits")?;
        let weight = blend_weight(self.frames, self.settings.floor);
        let mut rows = screen_rows(
            screen,
            voxel,
            size,
            [self.settings.rays, self.frames, weight.to_bits()],
        );
        // Last frame's view, and whether there is history to reproject (row 11's w).
        let history = pair.written[read];
        let (last_vp, last_eye) = self.last_view.unwrap_or((screen.view_proj, screen.eye));
        rows.extend((0..4).map(|k| last_vp.row(k).to_array().map(f32::to_bits)));
        rows.push(
            last_eye
                .extend(if history { 1.0 } else { 0.0 })
                .to_array()
                .map(f32::to_bits),
        );
        rows.push(lobes_row(screen.lobes));
        let bytes: Vec<u8> = rows
            .iter()
            .flatten()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        self.params.write(device, &bytes, "gather params")?;
        let (rays, hits) = (self.rays.buffer()?, self.hits.buffer()?);
        let push = [
            self.params.index(),
            self.rays.index(),
            self.hits.index(),
            pair.indices[write],
            pair.indices[read],
            match self.settings.kind {
                GatherKind::Diffuse => 0,
                GatherKind::Specular => 1,
            },
            pair.display.1,
            self.settings.lobe.index(),
            self.cache.map_or(0, |t| t + 1),
        ];
        let push_bytes: Vec<u8> = push.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut commands = vec![
            Command::SetPipeline(self.rays_kernel),
            Command::PushConstants(push_bytes.clone()),
            Command::Dispatch {
                groups: concordia_rhi::dispatch_rows(count.div_ceil(GROUP)),
            },
            concordia_rhi::transfer::compute_barrier(&[rays, hits]),
        ];
        commands.extend(tracer.record(
            &RayBatch {
                rays: self.rays.index(),
                hits: self.hits.index(),
                count,
                hit_texels: self.settings.hit_texels,
                hit_cache: self.hit_cache.map_or(0, |t| t + 1),
            },
            scene,
        ));
        commands.push(concordia_rhi::transfer::compute_barrier(&[hits]));
        let pixels = concordia_rhi::dispatch_rows(places.div_ceil(GROUP));
        commands.extend([
            Command::SetPipeline(self.resolve),
            Command::PushConstants(push_bytes.clone()),
            Command::Dispatch { groups: pixels },
            storage_to_read(pair.textures[write]),
            Command::SetPipeline(self.filter),
            Command::PushConstants(push_bytes),
            Command::Dispatch { groups: pixels },
        ]);
        self.frames = self.frames.saturating_add(1);
        self.last_view = Some((screen.view_proj, screen.eye));
        let work = GatherWork {
            name: self.name(),
            commands,
            target: (pair.textures[write], !pair.written[write]),
            history: (pair.textures[read], !pair.written[read]),
            display: (pair.display.0, !pair.display.2),
            size,
        };
        pair.written[write] = true;
        pair.display.2 = true;
        pair.latest = write;
        self.pair = Some(pair);
        Ok(work)
    }

    /// Its pass's (and its textures') name.
    fn name(&self) -> &'static str {
        match (self.settings.kind, self.settings.lobe) {
            (GatherKind::Diffuse, _) => "gi.gather",
            (GatherKind::Specular, ReflectionLobe::First) => "gi.reflect",
            (GatherKind::Specular, ReflectionLobe::Second) => "gi.reflect_second",
            (GatherKind::Specular, ReflectionLobe::Haze) => "gi.reflect_haze",
        }
    }

    /// The bindless index of the filtered texture (what the forward pass samples).
    pub(crate) fn target_index(&self) -> Option<u32> {
        self.pair.map(|p| p.display.1)
    }

    /// The filtered texture and its size.
    pub(crate) fn target(&self) -> Option<(Texture, (u32, u32))> {
        self.pair.map(|p| (p.display.0, p.size))
    }
}

/// Parameter row 12: the lobes target's bindless index + 1 (0: not drawn).
fn lobes_row(lobes: Option<u32>) -> [u32; 4] {
    [lobes.map_or(0, |i| i + 1), 0, 0, 0]
}

/// The parameter rows Photon's screen passes share (`gi_screen.slang`): clip → world (0-3), the
/// eye and `voxel` (4), the prepass's and the `target`'s sizes (5), and the normals target with
/// three words of the pass's own (6).
pub(crate) fn screen_rows(
    screen: &GiScreen,
    voxel: f32,
    target: (u32, u32),
    own: [u32; 3],
) -> Vec<[u32; 4]> {
    let mut rows: Vec<[u32; 4]> = (0..4)
        .map(|k| screen.inv_view_proj.row(k).to_array().map(f32::to_bits))
        .collect();
    rows.push(screen.eye.extend(voxel).to_array().map(f32::to_bits));
    rows.push([screen.size.0, screen.size.1, target.0, target.1]);
    rows.push([screen.normals, own[0], own[1], own[2]]);
    rows
}

/// Makes a compute pass's storage writes to `texture` visible to its later reads.
pub(crate) fn storage_to_read(texture: Texture) -> Command {
    use concordia_rhi::{Access, AccessFlags, Layout, Stages, TextureBarrier};
    let general = |access| Access {
        stages: Stages::COMPUTE,
        access,
        layout: Layout::General,
    };
    Command::Barrier {
        buffers: Vec::new(),
        textures: vec![TextureBarrier {
            texture,
            before: general(AccessFlags::SHADER_WRITE),
            after: general(AccessFlags::SHADER_READ),
            aliasing: None,
        }],
    }
}

/// Runs the filter alone over a prepass and its lobes target (texels row by row, at `full` size)
/// and a resolved gather (at `half` size) of `kind` and lobe, returning the display (tests).
#[cfg(test)]
pub(crate) fn filter_now(
    device: &dyn Device,
    (prepass, full): (&[[f32; 4]], (u32, u32)),
    lobes: Option<&[[f32; 4]]>,
    (gathered, half): (&[[f32; 4]], (u32, u32)),
    (kind, lobe): (GatherKind, ReflectionLobe),
) -> Result<Vec<[f32; 4]>, RenderError> {
    use concordia_rhi::{BufferDesc, BufferUsage, CommandList, MemoryLocation, transfer};
    let texture =
        |(w, h): (u32, u32), texels: Option<&[[f32; 4]]>| -> Result<Texture, RenderError> {
            let side = |v: u32| NonZeroU32::new(v).unwrap_or(NonZeroU32::MIN);
            let t = device.create_texture(&TextureDesc {
                width: side(w),
                height: side(h),
                format: GATHER,
                usage: GATHER_USAGE | TextureUsage::COPY_DST,
                label: "filter test".into(),
                ..TextureDesc::default()
            })?;
            if let Some(texels) = texels {
                let bytes: Vec<u8> = texels
                    .iter()
                    .flatten()
                    .flat_map(|v| half::f16::from_f32(*v).to_le_bytes())
                    .collect();
                let staging = device.create_buffer(&BufferDesc {
                    size: std::num::NonZeroU64::new(bytes.len() as u64)
                        .unwrap_or(std::num::NonZeroU64::MIN),
                    usage: BufferUsage::COPY_SRC,
                    memory: MemoryLocation::Upload,
                    label: "filter test staging".into(),
                })?;
                device.write_buffer(staging, 0, &bytes)?;
                let mut list = CommandList::new("filter test upload");
                list.push(Command::CopyBufferToTexture {
                    src: staging,
                    offset: 0,
                    bytes_per_row: w * 8,
                    dst: t,
                    mip: 0,
                    region: None,
                });
                transfer::submit_and_wait(device, &list)?;
                device.destroy_buffer(staging);
            }
            Ok(t)
        };
    let (normals, input, output) = (
        texture(full, Some(prepass))?,
        texture(half, Some(gathered))?,
        texture(half, None)?,
    );
    let lobes = lobes.map(|l| texture(full, Some(l))).transpose()?;
    let index = |t| device.texture_index(t).map(|i| i.0);
    let mut rows = [[0u32; 4]; 13];
    rows[5] = [full.0, full.1, half.0, half.1];
    rows[6] = [index(normals)?, 1, 0, 1.0f32.to_bits()];
    rows[12] = lobes_row(lobes.map(index).transpose()?);
    let bytes: Vec<u8> = rows
        .iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let params = transfer::upload(device, &bytes, "filter test params")?;
    let compiler = crate::test_gpu::compiler();
    let filter = compute_pipeline(device, &compiler, "gather.slang", "gather_filter")?;
    let push = [
        device.buffer_index(params)?.0,
        0,
        0,
        index(input)?,
        0,
        match kind {
            GatherKind::Diffuse => 0,
            GatherKind::Specular => 1,
        },
        index(output)?,
        lobe.index(),
        0,
    ];
    let mut list = CommandList::new("filter test");
    list.push(Command::SetPipeline(filter));
    list.push(Command::PushConstants(
        push.iter().flat_map(|w| w.to_le_bytes()).collect(),
    ));
    list.push(Command::Dispatch {
        groups: concordia_rhi::dispatch_rows((half.0 * half.1).div_ceil(GROUP)),
    });
    transfer::submit_and_wait(device, &list)?;
    let out = crate::gi::photon::surface_cache::read_rgba(device, output, half, GATHER);
    for t in [normals, input, output].into_iter().chain(lobes) {
        device.destroy_texture(t);
    }
    device.destroy_buffer(params);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M7 7.0d: a gather's rays and hits (tens of megabytes at 1280 × 720, written and read only
    /// by the GPU) live in GPU memory. In CPU-visible memory the frame's gathers outgrew the
    /// device-local window on the RTX 3090 and the last one spilled to system memory over PCIe
    /// (`gi.reflect_haze` 28 ms in a release build, against 0.1 ms after).
    #[test]
    fn gather_rays_and_hits_live_in_gpu_memory() {
        let Some(device) = crate::test_gpu::device() else {
            return;
        };
        let compiler = crate::test_gpu::compiler();
        for settings in [GatherSettings::default(), GatherSettings::specular()] {
            let g = Gather::new(device.as_ref(), &compiler, settings).unwrap();
            assert!(g.rays.in_gpu_memory() && g.hits.in_gpu_memory());
        }
    }
}
