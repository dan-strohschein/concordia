//! Depth of field's passes (M16 16.4, ADR-0343; `dof.slang`): the thin lens's circle of confusion
//! from depth, near and far fields gathered at half the internal size, composited into the
//! internal HDR before the temporal resolve.

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_render_types::dof::CocTerms;
use concordia_rhi::{Command, Device, Pipeline, SampleCount, TextureUsage};

use crate::RenderError;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::pipelines::{HDR, compute_pipeline};
use crate::renderer::desc;

/// A tile's side in internal pixels (mirrors `dof.slang`'s `TILE`).
const TILE: u32 = 16;

/// The passes, in order.
pub(crate) const PASSES: [&str; 5] = [
    "post.dof_prepare",
    "post.dof_tiles",
    "post.dof_dilate",
    "post.dof_gather",
    "post.dof_composite",
];

/// The five compute pipelines, compiled on the first frame with depth of field.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DofPipelines {
    prepare: Pipeline,
    tiles: Pipeline,
    dilate: Pipeline,
    gather: Pipeline,
    composite: Pipeline,
}

impl DofPipelines {
    /// Compiles `dof.slang`'s kernels.
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn concordia_shaders::ShaderCompiler,
    ) -> Result<Self, RenderError> {
        let kernel = |entry: &str| compute_pipeline(device, compiler, "dof.slang", entry);
        Ok(Self {
            prepare: kernel("dof_prepare")?,
            tiles: kernel("dof_tiles")?,
            dilate: kernel("dof_dilate")?,
            gather: kernel("dof_gather")?,
            composite: kernel("dof_composite")?,
        })
    }

    /// The pipelines in [`PASSES`] order.
    fn in_order(&self) -> [Pipeline; 5] {
        [
            self.prepare,
            self.tiles,
            self.dilate,
            self.gather,
            self.composite,
        ]
    }
}

/// The `coc` view's pass (M16 16.7a): the signed circle of confusion as colours.
pub(crate) const COC_VIEW_PASS: &str = "post.dof_coc";

/// What a frame's depth of field runs.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DofWork {
    /// The bokeh: every pass in [`PASSES`].
    Bokeh(DofPipelines),
    /// The `coc` view's one pass (`dof_coc_view`), in place of the bokeh.
    CocView(Pipeline),
}

/// A frame's depth of field: its lens terms at the internal size and what runs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DofJob {
    pub(crate) work: DofWork,
    pub(crate) terms: CocTerms,
    /// Linearize reverse-Z depth (`temporal::depth_terms` of the projection).
    pub(crate) depth_terms: [f32; 4],
}

/// Push constants of every `dof.slang` kernel (mirrors `DofPush`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DofPush {
    /// The internal HDR (sampled).
    pub color: u32,
    /// The internal depth, reverse-Z (sampled).
    pub depth: u32,
    /// Half-size colour and CoC.
    pub half_res: u32,
    /// Each tile's largest near radius.
    pub tiles: u32,
    /// The same, dilated by the tiles a radius can cross.
    pub dilated: u32,
    /// The far field, premultiplied by coverage.
    pub far_field: u32,
    /// The near field, premultiplied by coverage.
    pub near_field: u32,
    /// The composite's output.
    pub target: u32,
    /// The internal width.
    pub width: u32,
    /// The internal height.
    pub height: u32,
    /// The half-size width.
    pub half_width: u32,
    /// The half-size height.
    pub half_height: u32,
    /// Tiles across.
    pub tiles_width: u32,
    /// Tiles down.
    pub tiles_height: u32,
    /// How many tiles the largest near radius crosses.
    pub reach: u32,
    /// Padding.
    pub pad0: u32,
    /// Linearize reverse-Z depth.
    pub depth_terms: [f32; 4],
    /// `K`, the CoC diameter of a point at infinity, in internal pixels.
    pub coc_scale: f32,
    /// The focus distance in metres.
    pub focus: f32,
    /// The largest CoC radius in internal pixels.
    pub max_radius: f32,
    /// Padding.
    pub pad1: f32,
}

concordia_shaders::shader_struct!(DofPush {
    color,
    depth,
    half_res,
    tiles,
    dilated,
    far_field,
    near_field,
    target,
    width,
    height,
    half_width,
    half_height,
    tiles_width,
    tiles_height,
    reach,
    pad0,
    depth_terms,
    coc_scale,
    focus,
    max_radius,
    pad1
});

impl DofPush {
    /// The little-endian bytes the shaders read.
    pub fn bytes(&self) -> Vec<u8> {
        let words = [
            self.color,
            self.depth,
            self.half_res,
            self.tiles,
            self.dilated,
            self.far_field,
            self.near_field,
            self.target,
            self.width,
            self.height,
            self.half_width,
            self.half_height,
            self.tiles_width,
            self.tiles_height,
            self.reach,
            self.pad0,
        ];
        let floats = self.depth_terms.into_iter().chain([
            self.coc_scale,
            self.focus,
            self.max_radius,
            self.pad1,
        ]);
        words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .chain(floats.flat_map(f32::to_le_bytes))
            .collect()
    }
}

/// The sizes the passes work at: internal, half and tiles.
#[derive(Debug, Clone, Copy)]
struct Sizes {
    internal: (NonZeroU32, NonZeroU32),
    half: (NonZeroU32, NonZeroU32),
    tiles: (NonZeroU32, NonZeroU32),
}

impl Sizes {
    fn of(internal: (NonZeroU32, NonZeroU32)) -> Self {
        let div = |n: NonZeroU32, by: u32| NonZeroU32::new(n.get().div_ceil(by)).unwrap_or(n);
        Self {
            internal,
            half: (div(internal.0, 2), div(internal.1, 2)),
            tiles: (div(internal.0, TILE), div(internal.1, TILE)),
        }
    }
}

/// The graph textures the passes share.
#[derive(Debug, Clone, Copy)]
struct Textures {
    color: GraphTexture,
    depth: GraphTexture,
    half_res: GraphTexture,
    tiles: GraphTexture,
    dilated: GraphTexture,
    far_field: GraphTexture,
    near_field: GraphTexture,
    target: GraphTexture,
}

/// Adds the [`PASSES`] over `color` and its single-sample `depth` at `internal` size; returns the
/// composited HDR (same size and format, alpha kept).
pub(crate) fn add_passes(
    graph: &mut RenderGraph,
    device: Arc<dyn Device>,
    job: &DofJob,
    (color, depth): (GraphTexture, GraphTexture),
    internal: (NonZeroU32, NonZeroU32),
) -> GraphTexture {
    let sizes = Sizes::of(internal);
    let usage = TextureUsage::SAMPLED | TextureUsage::STORAGE | TextureUsage::BINDLESS;
    let push = push_for(job, sizes);
    let pipelines = match job.work {
        DofWork::Bokeh(pipelines) => pipelines.in_order(),
        DofWork::CocView(view) => {
            let target =
                graph.create_texture(desc(internal, HDR, SampleCount::X1, usage, "dof coc"));
            add_coc_view(graph, device, view, (depth, target, push), internal);
            return target;
        }
    };
    let mut make =
        |size, name: &str| graph.create_texture(desc(size, HDR, SampleCount::X1, usage, name));
    let t = Textures {
        color,
        depth,
        half_res: make(sizes.half, "dof half"),
        tiles: make(sizes.tiles, "dof tiles"),
        dilated: make(sizes.tiles, "dof dilated"),
        far_field: make(sizes.half, "dof far"),
        near_field: make(sizes.half, "dof near"),
        target: make(sizes.internal, "dof out"),
    };

    let reads: [&[GraphTexture]; 5] = [
        &[t.color, t.depth],
        &[t.half_res],
        &[t.tiles],
        &[t.half_res, t.dilated],
        &[t.color, t.depth, t.far_field, t.near_field],
    ];
    let writes: [&[GraphTexture]; 5] = [
        &[t.half_res],
        &[t.tiles],
        &[t.dilated],
        &[t.far_field, t.near_field],
        &[t.target],
    ];
    let grids = [
        sizes.half,
        sizes.tiles,
        sizes.tiles,
        sizes.half,
        sizes.internal,
    ];
    for i in 0..PASSES.len() {
        let (reads, writes) = (reads[i].to_vec(), writes[i].to_vec());
        let (device, pipeline, grid) = (device.clone(), pipelines[i], grids[i]);
        graph.add_pass_recorded(
            PASSES[i],
            |p| {
                reads.iter().for_each(|&r| p.uses(r, Use::SampledRead));
                writes.iter().for_each(|&w| p.uses(w, Use::StorageWrite));
            },
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                let index = |g| device.texture_index(ctx.texture(g)).map(|i| i.0);
                let bound = DofPush {
                    color: index(t.color)?,
                    depth: index(t.depth)?,
                    half_res: index(t.half_res)?,
                    tiles: index(t.tiles)?,
                    dilated: index(t.dilated)?,
                    far_field: index(t.far_field)?,
                    near_field: index(t.near_field)?,
                    target: index(t.target)?,
                    ..push
                };
                ctx.commands.push(Command::SetPipeline(pipeline));
                ctx.commands.push(Command::PushConstants(bound.bytes()));
                ctx.commands.push(crate::temporal::own::dispatch(grid));
                Ok(())
            })),
        );
    }
    t.target
}

/// The `coc` view's pass: `depth`'s circle of confusion, coloured, into `target`.
fn add_coc_view(
    graph: &mut RenderGraph,
    device: Arc<dyn Device>,
    pipeline: Pipeline,
    (depth, target, push): (GraphTexture, GraphTexture, DofPush),
    internal: (NonZeroU32, NonZeroU32),
) {
    graph.add_pass_recorded(
        COC_VIEW_PASS,
        |p| {
            p.uses(depth, Use::SampledRead);
            p.uses(target, Use::StorageWrite);
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            let index = |g| device.texture_index(ctx.texture(g)).map(|i| i.0);
            let bound = DofPush {
                depth: index(depth)?,
                target: index(target)?,
                ..push
            };
            ctx.commands.push(Command::SetPipeline(pipeline));
            ctx.commands.push(Command::PushConstants(bound.bytes()));
            ctx.commands.push(crate::temporal::own::dispatch(internal));
            Ok(())
        })),
    );
}

/// The push's sizes and lens terms (texture indices are bound per pass).
fn push_for(job: &DofJob, sizes: Sizes) -> DofPush {
    let get = |(w, h): (NonZeroU32, NonZeroU32)| (w.get(), h.get());
    let ((width, height), (half_width, half_height)) = (get(sizes.internal), get(sizes.half));
    let (tiles_width, tiles_height) = get(sizes.tiles);
    DofPush {
        width,
        height,
        half_width,
        half_height,
        tiles_width,
        tiles_height,
        reach: reach(job.terms.max_radius),
        depth_terms: job.depth_terms,
        coc_scale: job.terms.scale,
        focus: job.terms.focus,
        max_radius: job.terms.max_radius,
        ..DofPush::default()
    }
}

/// The tiles a near circle of up to `max_radius` internal pixels crosses from its own tile.
fn reach(max_radius: f32) -> u32 {
    debug_assert!(max_radius.is_finite() && max_radius >= 0.0, "{max_radius}");
    (max_radius / TILE as f32).ceil() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_bytes_follow_the_struct() {
        let push = DofPush {
            color: 1,
            pad0: 16,
            depth_terms: [1.0, 2.0, 3.0, 4.0],
            pad1: 8.0,
            ..DofPush::default()
        };
        let bytes = push.bytes();
        assert_eq!(bytes.len(), std::mem::size_of::<DofPush>());
        assert_eq!(&bytes[..4], &1u32.to_le_bytes());
        assert_eq!(&bytes[60..64], &16u32.to_le_bytes());
        assert_eq!(&bytes[64..68], &1.0f32.to_le_bytes());
        assert_eq!(&bytes[92..96], &8.0f32.to_le_bytes());
    }

    #[test]
    fn sizes_round_up_and_reach_covers_the_largest_radius() {
        let n = |v| NonZeroU32::new(v).unwrap();
        let s = Sizes::of((n(321), n(1)));
        assert_eq!((s.half.0.get(), s.half.1.get()), (161, 1));
        assert_eq!((s.tiles.0.get(), s.tiles.1.get()), (21, 1));
        assert_eq!(reach(0.0), 0);
        assert_eq!(reach(16.0), 1);
        assert_eq!(reach(16.5), 2);
    }
}
