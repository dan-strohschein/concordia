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
    /// world's single-mip RGBA8 and RGBA16F (M21 21.62) transient textures, none otherwise.
    pub(crate) fn extra_usage(reference: &AssetRef, data: &TextureData) -> TextureUsage {
        let rgba = matches!(
            data.format,
            TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Linear | TextureFormat::Rgba16Float
        );
        match reference.transient().is_some() && rgba && data.mips.len() == 1 {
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
    /// A stamp (M21 21.111): drawn over the target's texels in its rectangle, not over all.
    pub(crate) stamp: Option<Stamp>,
}

/// A stamp's placement on the GPU (M21 21.111): the texel its uv starts at and the target texels
/// it covers (the scissor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stamp {
    pub(crate) offset: [i32; 2],
    pub(crate) scissor: [u32; 4],
}

impl Stamp {
    /// Where `draw` lands in a `size`-texel target: its box and, for a stamp, the placement;
    /// `None` for a stamp wholly outside the target (nothing to draw).
    pub(crate) fn place(size: [u32; 2], draw: &MaterialDraw) -> Option<(DrawAt, Option<Self>)> {
        let Some(at) = draw.stamp else {
            return Some((DrawAt::whole(size, draw.time), None));
        };
        let scissor = at.clipped(size)?;
        let stamp = Self {
            offset: [at.x, at.y],
            scissor,
        };
        Some((DrawAt::whole([at.width, at.height], draw.time), Some(stamp)))
    }

    /// Sets the push's stamp flag and offset (`draw_target.slang`'s `stamp` and `offset`).
    pub(crate) fn write(&self, push: &mut [u8]) {
        push[PUSH_STAMP..PUSH_STAMP + 4].copy_from_slice(&1u32.to_le_bytes());
        let [x, y] = self.offset.map(|v| (v as f32).to_le_bytes());
        push[PUSH_OFFSET..PUSH_OFFSET + 4].copy_from_slice(&x);
        push[PUSH_OFFSET + 4..PUSH_OFFSET + 8].copy_from_slice(&y);
    }
}

/// The byte offset of the push's `stamp` word (M21 21.111): 1 for a stamp (premultiplied out).
const PUSH_STAMP: usize = 12;

/// The byte offset of the push's stamp `offset` (two floats, M21 21.111).
const PUSH_OFFSET: usize = 88;

/// Where a material draw lands (M21 21.61): the target's texels, the box the material sees
/// (its size, its top-left in the viewport and the viewport's size), the tint and the time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DrawAt {
    pub(crate) size: [u32; 2],
    pub(crate) rect: [f32; 4],
    pub(crate) viewport: [f32; 2],
    pub(crate) tint: [f32; 4],
    pub(crate) time: f32,
}

impl DrawAt {
    /// A whole render target (M21 21.57): the box and viewport are the target, untinted.
    pub(crate) fn whole(size: [u32; 2], time: f32) -> Self {
        let [w, h] = size.map(|v| v as f32);
        Self {
            size,
            rect: [0.0, 0.0, w, h],
            viewport: [w, h],
            tint: [1.0; 4],
            time,
        }
    }

    /// A widget's box (M21 21.61) drawn into its `size`-texel texture.
    pub(crate) fn of_box(size: [u32; 2], fill: &concordia_api::UiMaterialFill) -> Self {
        Self {
            size,
            rect: fill.rect,
            viewport: fill.viewport,
            tint: fill.tint,
            time: fill.time,
        }
    }
}

/// `draw_target.slang`'s push constants: the material buffer and the material's first row, the
/// time, the target's size, the root slab's undriven base colour, the tint, the box's size and
/// top-left, and the viewport.
pub(crate) fn push((materials, row): (u32, u32), at: &DrawAt, base: [f32; 4]) -> Vec<u8> {
    let f = |v: f32| v.to_bits();
    let words = [
        materials,
        row,
        f(at.time),
        0,
        f(at.size[0] as f32),
        f(at.size[1] as f32),
        f(at.rect[2]),
        f(at.rect[3]),
        f(base[0]),
        f(base[1]),
        f(base[2]),
        f(base[3]),
        f(at.tint[0]),
        f(at.tint[1]),
        f(at.tint[2]),
        f(at.tint[3]),
        f(at.rect[0]),
        f(at.rect[1]),
        f(at.viewport[0]),
        f(at.viewport[1]),
        0,
        0,
        0,
        0,
    ];
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A post-process material draw (M21 21.61), its size known once the graph is.
#[derive(Debug, Clone)]
pub(crate) struct PostDraw {
    pub(crate) pipeline: Pipeline,
    pub(crate) rows: (u32, u32),
    pub(crate) base: [f32; 4],
    pub(crate) fill: concordia_api::UiMaterialFill,
    /// Where it runs (M21 21.86): after tone mapping it reads and writes display-encoded colour.
    pub(crate) location: concordia_assets::BlendableLocation,
}

impl PostDraw {
    /// Its pipeline and push constants over a `size`-texel screen (the scene word unset): drawn
    /// in its widget's box (M21 21.86).
    pub(crate) fn at(&self, size: [u32; 2]) -> (Pipeline, Vec<u8>) {
        let at = DrawAt::of_box(size, &self.fill);
        let mut words = push(self.rows, &at, self.base);
        let display = u32::from(self.after_tonemapping());
        words[PUSH_DISPLAY..PUSH_DISPLAY + 4].copy_from_slice(&display.to_le_bytes());
        (self.pipeline, words)
    }

    /// Whether it runs after tone mapping.
    pub(crate) fn after_tonemapping(&self) -> bool {
        self.location == concordia_assets::BlendableLocation::AfterTonemapping
    }
}

/// The byte offset of the push's `scene` word: the scene colour's bindless index + 1 a
/// post-process draw reads (M21 21.61; 0: none), known only when the pass records.
pub(crate) const PUSH_SCENE: usize = 80;

/// The byte offset of the push's `display` word (M21 21.86): 1 when the scene is display-encoded.
const PUSH_DISPLAY: usize = PUSH_SCENE + 4;

/// Adds a post-process material pass over `color` (M21 21.61): `draw` (its target unset) run
/// into a new texture like `color`, reading `color` as the scene; returns the new texture.
pub(crate) fn add_post_pass(
    graph: &mut crate::graph::RenderGraph,
    device: std::sync::Arc<dyn concordia_rhi::Device>,
    color: crate::graph::GraphTexture,
    (pipeline, push): (Pipeline, Vec<u8>),
) -> crate::graph::GraphTexture {
    let mut desc = graph.texture_desc(color).clone();
    desc.usage = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::BINDLESS;
    desc.label = "post material".into();
    let out = graph.create_texture(desc);
    graph.add_pass_recorded(
        "post.material",
        |p| {
            p.uses(color, crate::graph::Use::SampledRead);
            p.uses(out, crate::graph::Use::ColorWrite);
        },
        Some(Box::new(move |ctx: &mut crate::graph::PassContext<'_>| {
            let scene = device.texture_index(ctx.texture(color))?.0 + 1;
            let mut push = push.clone();
            push[PUSH_SCENE..PUSH_SCENE + 4].copy_from_slice(&scene.to_le_bytes());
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
            ctx.commands.push(Command::SetPipeline(pipeline));
            ctx.commands.push(Command::PushConstants(push));
            ctx.commands.push(Command::Draw {
                vertices: 0..3,
                instances: 0..1,
            });
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
    out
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
                // A stamp blends over what is there (M21 21.111).
                load: match draw.stamp {
                    Some(_) => LoadOp::Load,
                    None => LoadOp::DontCare,
                },
                store: StoreOp::Store,
            }],
            depth: None,
            extent: None,
        }));
        if let Some(stamp) = draw.stamp
            && let (Some(width), Some(height)) = (
                NonZeroU32::new(stamp.scissor[2]),
                NonZeroU32::new(stamp.scissor[3]),
            )
        {
            list.push(Command::SetScissor(concordia_rhi::Rect {
                x: stamp.scissor[0],
                y: stamp.scissor[1],
                width,
                height,
            }));
        }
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
