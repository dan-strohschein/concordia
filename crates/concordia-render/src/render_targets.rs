//! Render-target draws on the GPU (M21 21.57, ADR-0492; Unreal's
//! `UKismetRenderingLibrary::DrawMaterialToRenderTarget`): the play world queues
//! `MaterialDraw`s ([`concordia_assets::GpuDraws`]); the renderer runs them at its next frame,
//! before anything else draws and in queue order, each a full-screen pass of the `Ui` material
//! (`draw_target.slang`) into the target's texture, so a draw reads what the draws before it
//! wrote (ping-pong) and the frame's materials read the last. Targets are the play world's
//! transient RGBA8 textures, uploaded with render-target usage.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use concordia_assets::{AssetRef, MaterialDraw, TextureData, TextureFormat};
use concordia_rhi::{
    ColorAttachment, Command, Layout, LoadOp, Pipeline, RenderPassDesc, StoreOp, Texture,
    TextureDesc, TextureUsage,
};

use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};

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

/// One draw ready to record: the target, its description, the pipeline and push constants.
#[derive(Debug, Clone)]
pub(crate) struct TargetDraw {
    pub(crate) target: Texture,
    pub(crate) desc: TextureDesc,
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

/// Adds `draws` to `graph` in order (before the frame's other passes): each target imported
/// once, read by later draws, and left shader-readable.
pub(crate) fn add_passes(graph: &mut RenderGraph, draws: Vec<TargetDraw>) {
    let mut imported: Vec<(Texture, GraphTexture)> = Vec::new();
    for draw in &draws {
        if !imported.iter().any(|(t, _)| *t == draw.target) {
            let g = graph.import_texture(
                &draw.desc.label,
                draw.target,
                draw.desc.clone(),
                Layout::ShaderRead,
                Some(Layout::ShaderRead),
            );
            imported.push((draw.target, g));
        }
    }
    for draw in draws {
        let Some(&(_, out)) = imported.iter().find(|(t, _)| *t == draw.target) else {
            continue;
        };
        let reads: Vec<GraphTexture> = imported
            .iter()
            .filter(|(t, _)| *t != draw.target)
            .map(|(_, g)| *g)
            .collect();
        graph.add_pass_recorded(
            "draw_target",
            |p| {
                reads.iter().for_each(|r| p.uses(*r, Use::SampledRead));
                p.uses(out, Use::ColorWrite);
                p.side_effect();
            },
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                    colors: vec![ColorAttachment {
                        texture: ctx.texture(out),
                        resolve: None,
                        load: LoadOp::DontCare,
                        store: StoreOp::Store,
                    }],
                    depth: None,
                    extent: None,
                }));
                ctx.commands.push(Command::SetPipeline(draw.pipeline));
                ctx.commands.push(Command::PushConstants(draw.push.clone()));
                ctx.commands.push(Command::Draw {
                    vertices: 0..3,
                    instances: 0..1,
                });
                ctx.commands.push(Command::EndRenderPass);
                Ok(())
            })),
        );
    }
}
