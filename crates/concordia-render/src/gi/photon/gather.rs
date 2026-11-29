//! Photon's final gather (M9 9.6a, 9.6b): each pixel of a half-resolution target sends
//! cosine-weighted rays from the camera prepass's surface (its normal, and its position from the
//! view distance the prepass keeps), the tracer chain resolves them, and their mean radiance (× π:
//! irradiance) is blended with last frame's at the same surface (reprojected through last frame's
//! view into the other texture of a pair, kept where the view distance agrees) into the target the
//! forward pass reads for diffuse GI. A change in the scene restarts the blend. Three dispatches:
//! `gather_rays`, the tracer's, `gather_resolve` (`shaders/gather.slang`).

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

/// The camera's prepass as the gather reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GiScreen {
    /// The prepass normals target's bindless index (`pipelines::PREPASS_NORMALS`: octahedral
    /// normal, roughness, 1 + view distance where drawn).
    pub normals: u32,
    /// Its size.
    pub size: (u32, u32),
    /// The camera's world → clip, clip → world and position.
    pub view_proj: Mat4,
    pub inv_view_proj: Mat4,
    pub eye: Vec3,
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
}

impl Default for GatherSettings {
    fn default() -> Self {
        Self {
            kind: GatherKind::Diffuse,
            rays: 8,
            floor: 0.1,
        }
    }
}

impl GatherSettings {
    /// Reflections: fewer rays (a lobe is narrower than a hemisphere).
    pub(crate) fn specular() -> Self {
        Self {
            kind: GatherKind::Specular,
            rays: 4,
            ..Self::default()
        }
    }
}

/// A gather target read back: its texels row by row, and its size (tests).
#[cfg(test)]
pub(crate) type GatherImage = (Vec<[f32; 4]>, (u32, u32));

/// One frame's gather: its pass's name, its commands, the target it writes and the history it
/// reads (the pair's other texture), each with whether this is its first use.
pub(crate) struct GatherWork {
    pub name: &'static str,
    pub commands: Vec<Command>,
    pub target: (Texture, bool),
    pub history: (Texture, bool),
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
}

/// The gather's pipelines, buffers and target.
pub(crate) struct Gather {
    rays_kernel: Pipeline,
    resolve: Pipeline,
    settings: GatherSettings,
    params: Slot,
    rays: Slot,
    hits: Slot,
    pair: Option<Pair>,
    frames: u32,
    /// Last frame's view (world → clip) and eye, for reprojection.
    last_view: Option<(Mat4, Vec3)>,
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
            settings,
            params: Slot::default(),
            rays: Slot::default(),
            hits: Slot::default(),
            pair: None,
            frames: 0,
            last_view: None,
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
        }
        let side = |v: u32| NonZeroU32::new(v).unwrap_or(NonZeroU32::MIN);
        let make = || {
            device.create_texture(&TextureDesc {
                width: side(size.0),
                height: side(size.1),
                format: GATHER,
                usage: GATHER_USAGE,
                label: match self.settings.kind {
                    GatherKind::Diffuse => "photon gather".into(),
                    GatherKind::Specular => "photon reflections".into(),
                },
                ..TextureDesc::default()
            })
        };
        let textures = [make()?, make()?];
        let pair = Pair {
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
        let count = size.0 * size.1 * self.settings.rays;
        self.rays
            .ensure(device, u64::from(count) * 32, "gather rays")?;
        self.hits
            .ensure(device, u64::from(count) * 16, "gather hits")?;
        let weight = (1.0 / (self.frames + 1) as f32).max(self.settings.floor);
        let mut rows: Vec<[u32; 4]> = (0..4)
            .map(|k| screen.inv_view_proj.row(k).to_array().map(f32::to_bits))
            .collect();
        rows.push(screen.eye.extend(voxel).to_array().map(f32::to_bits));
        rows.push([screen.size.0, screen.size.1, size.0, size.1]);
        rows.push([
            screen.normals,
            self.settings.rays,
            self.frames,
            weight.to_bits(),
        ]);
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
            0,
            0,
        ];
        let push_bytes: Vec<u8> = push.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut commands = vec![
            Command::SetPipeline(self.rays_kernel),
            Command::PushConstants(push_bytes.clone()),
            Command::Dispatch {
                groups: [count.div_ceil(GROUP), 1, 1],
            },
            concordia_rhi::transfer::compute_barrier(&[rays, hits]),
        ];
        commands.extend(tracer.record(
            &RayBatch {
                rays: self.rays.index(),
                hits: self.hits.index(),
                count,
            },
            scene,
        ));
        commands.push(concordia_rhi::transfer::compute_barrier(&[hits]));
        commands.extend([
            Command::SetPipeline(self.resolve),
            Command::PushConstants(push_bytes),
            Command::Dispatch {
                groups: [(size.0 * size.1).div_ceil(GROUP), 1, 1],
            },
        ]);
        self.frames = self.frames.saturating_add(1);
        self.last_view = Some((screen.view_proj, screen.eye));
        let work = GatherWork {
            name: match self.settings.kind {
                GatherKind::Diffuse => "gi.gather",
                GatherKind::Specular => "gi.reflect",
            },
            commands,
            target: (pair.textures[write], !pair.written[write]),
            history: (pair.textures[read], !pair.written[read]),
            size,
        };
        pair.written[write] = true;
        pair.latest = write;
        self.pair = Some(pair);
        Ok(work)
    }

    /// The bindless index of the texture written last (what the forward pass samples).
    pub(crate) fn target_index(&self) -> Option<u32> {
        self.pair.map(|p| p.indices[p.latest])
    }

    /// The texture written last and its size.
    pub(crate) fn target(&self) -> Option<(Texture, (u32, u32))> {
        self.pair.map(|p| (p.textures[p.latest], p.size))
    }
}
