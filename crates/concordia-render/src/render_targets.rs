//! Render-target draws on the GPU (M21 21.57, ADR-0492; Unreal's
//! `UKismetRenderingLibrary::DrawMaterialToRenderTarget`): the play world queues
//! `MaterialDraw`s ([`concordia_assets::GpuDraws`]); the renderer runs them at its next frame,
//! before anything else draws and in queue order, each a full-screen pass of the `Ui` material
//! (`draw_target.slang`) into the target's texture between barriers, so a draw reads what the
//! draws before it wrote (ping-pong) and the frame's materials read the last. Targets are the play world's
//! transient RGBA8 textures, uploaded with render-target usage.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use concordia_assets::{AssetRef, MaterialDraw, TextureData, TextureFormat};
use concordia_rhi::{
    Access, AccessFlags, ColorAttachment, Command, CommandList, Layout, LoadOp, Pipeline,
    RenderPassDesc, Stages, StoreOp, Texture, TextureBarrier, TextureDesc, TextureUsage,
};

/// The draws waiting for a frame and the render-target textures uploaded.
#[derive(Debug, Default)]
pub(crate) struct RenderTargets {
    queued: Vec<MaterialDraw>,
    descs: BTreeMap<AssetRef, (TextureDesc, TextureFormat)>,
}

impl RenderTargets {
    /// Queues `draws` after those waiting.
    pub(crate) fn queue(&mut self, draws: Vec<MaterialDraw>) {
        self.queued.extend(draws);
    }

    /// Takes the waiting draws.
    pub(crate) fn take(&mut self) -> Vec<MaterialDraw> {
        std::mem::take(&mut self.queued)
    }

    /// Puts `draws` back before any queued since (a frame that didn't run them).
    pub(crate) fn restore(&mut self, mut draws: Vec<MaterialDraw>) {
        draws.append(&mut self.queued);
        self.queued = draws;
    }

    /// How many draws wait.
    pub(crate) fn queued(&self) -> usize {
        self.queued.len()
    }

    /// The extra usage texture `reference` is uploaded with: a render target's for the play
    /// world's single-mip RGBA8 transient textures, none otherwise.
    pub(crate) fn extra_usage(reference: &AssetRef, data: &TextureData) -> TextureUsage {
        let rgba8 = matches!(
            data.format,
            TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Linear
        );
        match reference.transient().is_some() && rgba8 && data.mips.len() == 1 {
            true => TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
            false => TextureUsage::empty(),
        }
    }

    /// Notes that `reference` was uploaded as a render target (`data`'s size and format).
    pub(crate) fn note(&mut self, reference: &AssetRef, data: &TextureData) {
        let (Some(width), Some(height)) =
            (NonZeroU32::new(data.width), NonZeroU32::new(data.height))
        else {
            return;
        };
        let desc = TextureDesc {
            width,
            height,
            format: crate::gpu::format_of(data.format),
            usage: TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::COPY_SRC,
            label: reference.to_string(),
            ..Default::default()
        };
        self.descs.insert(reference.clone(), (desc, data.format));
    }

    /// Forgets `reference` (its texture was freed).
    pub(crate) fn forget(&mut self, reference: &AssetRef) {
        self.descs.remove(reference);
    }

    /// Render target `reference`'s description and format, if it was uploaded as one.
    pub(crate) fn desc(&self, reference: &AssetRef) -> Option<&(TextureDesc, TextureFormat)> {
        self.descs.get(reference)
    }
}

/// One draw ready to record: the target, the pipeline and push constants.
#[derive(Debug, Clone)]
pub(crate) struct TargetDraw {
    pub(crate) target: Texture,
    pub(crate) pipeline: Pipeline,
    pub(crate) push: Vec<u8>,
}

/// `draw_target.slang`'s push constants: the material buffer and the material's first row, the
/// time, the target's size and the root slab's undriven base colour.
pub(crate) fn push(
    (materials, row): (u32, u32),
    time: f32,
    size: [u32; 2],
    base: [f32; 4],
) -> Vec<u8> {
    let words = [
        materials,
        row,
        time.to_bits(),
        0,
        (size[0] as f32).to_bits(),
        (size[1] as f32).to_bits(),
        0,
        0,
        base[0].to_bits(),
        base[1].to_bits(),
        base[2].to_bits(),
        base[3].to_bits(),
    ];
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// Records `draws` in order into `list` (after the uploads, before the frame graph): each
/// target goes from shader-readable to a colour attachment and back, so later draws and the
/// frame read what it wrote. The graph can't order them: a ping-pong writes each target twice.
pub(crate) fn record(list: &mut CommandList, draws: Vec<TargetDraw>) {
    for draw in draws {
        list.push(barrier(draw.target, read(), written()));
        list.push(Command::BeginRenderPass(RenderPassDesc {
            colors: vec![ColorAttachment {
                texture: draw.target,
                resolve: None,
                load: LoadOp::DontCare,
                store: StoreOp::Store,
            }],
            depth: None,
            extent: None,
        }));
        list.push(Command::SetPipeline(draw.pipeline));
        list.push(Command::PushConstants(draw.push));
        list.push(Command::Draw {
            vertices: 0..3,
            instances: 0..1,
        });
        list.push(Command::EndRenderPass);
        list.push(barrier(draw.target, written(), read()));
    }
}

/// Shader reads of a sampled texture (any stage that samples materials).
fn read() -> Access {
    Access {
        stages: Stages::VERTEX | Stages::FRAGMENT | Stages::COMPUTE,
        access: AccessFlags::SHADER_READ,
        layout: Layout::ShaderRead,
    }
}

/// A colour attachment's writes.
fn written() -> Access {
    Access {
        stages: Stages::COLOR_OUTPUT,
        access: AccessFlags::COLOR_WRITE,
        layout: Layout::ColorAttachment,
    }
}

fn barrier(texture: Texture, before: Access, after: Access) -> Command {
    Command::Barrier {
        buffers: Vec::new(),
        textures: vec![TextureBarrier {
            texture,
            before,
            after,
            aliasing: None,
        }],
    }
}
