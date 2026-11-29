//! Photon's final gather (M9 9.6a): each pixel of a half-resolution target sends cosine-weighted
//! rays from the camera prepass's surface (its normal, and its position from the view distance the
//! prepass keeps), the tracer chain resolves them, and their mean radiance (× π: irradiance) is
//! blended over frames into the target the forward pass reads for diffuse GI. Three dispatches:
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
    /// The camera's clip → world and position.
    pub inv_view_proj: Mat4,
    pub eye: Vec3,
}

/// How the gather samples.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GatherSettings {
    /// Rays per target pixel a frame.
    pub rays: u32,
    /// The smallest weight a frame gets (1 / floor frames of history).
    pub floor: f32,
}

impl Default for GatherSettings {
    fn default() -> Self {
        Self {
            rays: 8,
            floor: 0.1,
        }
    }
}

/// A gather target read back: its texels row by row, and its size (tests).
#[cfg(test)]
pub(crate) type GatherImage = (Vec<[f32; 4]>, (u32, u32));

/// One frame's gather: its commands and target, and whether this is the target's first write.
pub(crate) struct GatherWork {
    pub commands: Vec<Command>,
    pub target: Texture,
    pub size: (u32, u32),
    pub first: bool,
}

/// The gather's pipelines, buffers and target.
pub(crate) struct Gather {
    rays_kernel: Pipeline,
    resolve: Pipeline,
    settings: GatherSettings,
    params: Slot,
    rays: Slot,
    hits: Slot,
    target: Option<(Texture, u32, (u32, u32))>,
    frames: u32,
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
            target: None,
            frames: 0,
        })
    }

    /// The target for `screen` (half its size), made on first use or when the size changes;
    /// whether it is new.
    fn ensure_target(
        &mut self,
        device: &dyn Device,
        screen: &GiScreen,
    ) -> Result<bool, RenderError> {
        let size = (screen.size.0.div_ceil(2), screen.size.1.div_ceil(2));
        if self.target.is_some_and(|(_, _, s)| s == size) {
            return Ok(false);
        }
        if let Some((old, _, _)) = self.target.take() {
            device.destroy_texture(old);
        }
        let side = |v: u32| NonZeroU32::new(v).unwrap_or(NonZeroU32::MIN);
        let texture = device.create_texture(&TextureDesc {
            width: side(size.0),
            height: side(size.1),
            format: GATHER,
            usage: GATHER_USAGE,
            label: "photon gather".into(),
            ..TextureDesc::default()
        })?;
        self.target = Some((texture, device.texture_index(texture)?.0, size));
        self.frames = 0;
        Ok(true)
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
        let first = self.ensure_target(device, screen)?;
        let (target, target_index, size) = self
            .target
            .ok_or_else(|| RenderError::InvalidSettings("the gather has no target".into()))?;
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
            target_index,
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
        Ok(GatherWork {
            commands,
            target,
            size,
            first,
        })
    }

    /// The target's bindless index (what the forward pass samples), once made.
    pub(crate) fn target_index(&self) -> Option<u32> {
        self.target.map(|(_, i, _)| i)
    }

    /// The target and its size, once made.
    pub(crate) fn target(&self) -> Option<(Texture, (u32, u32))> {
        self.target.map(|(t, _, s)| (t, s))
    }
}
