//! The forward pass (M1, ADR-0100): the sky, the M1 opaque draws, the meshlet buckets, the blended
//! draws and the grid into (multisampled) HDR, motion and depth, resolved into single-sample HDR and
//! motion. With two-pass occlusion (M4 4.4b) it splits around the HZB: `forward` draws the sky, the
//! M1 opaque draws (occluders) and pass 1's buckets, keeps every target and resolves depth with min;
//! `meshlet.hzb` builds the HZB from that depth and `meshlet.cull_late` culls pass 2 (compute route);
//! `forward_late` loads the targets and draws pass 2's buckets, the blended draws and the grid.
//! With virtual shadow maps (M4 4.7) the camera's depth is drawn first instead: `forward.prepass`
//! (the M1 opaque draws and pass 1's buckets, depth only), the HZB from it, `forward.prepass_late`
//! (pass 2's buckets), and then one `forward` pass shades everything.

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_rhi::{
    ClearValue, ColorAttachment, Command, DepthAttachment, DepthResolve, DepthResolveTarget,
    Device, Layout, LoadOp, Pipeline, RenderPassDesc, SampleCount, StoreOp, TextureOrigin,
    TextureUsage,
};

use crate::CameraView;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::hzb::Hzb;
use crate::meshlet_pass::{BucketDraw, MeshletJob};
use crate::perf::PassTimer;
use crate::pipelines::{DEPTH, HDR, MOTION};
use crate::renderer::desc;
use crate::shadow_pass::ShadowDraw;

/// One draw call, ready to record: `instances` consecutive instances of one mesh and material.
#[derive(Debug, Clone)]
pub(crate) struct Draw {
    pub(crate) pipeline: Pipeline,
    pub(crate) push: Vec<u8>,
    pub(crate) vertices: u32,
    pub(crate) instances: u32,
    /// What may share the call: the pipeline, material, index stream and position stream.
    pub(crate) batch: (Pipeline, u32, u32, u32),
    pub(crate) first: u32,
    /// Blended (drawn after the meshlet buckets).
    pub(crate) blend: bool,
    /// The draw command when it isn't `vertices` × `instances` from 0 (Sparx's indirect sprite
    /// draws, M11 11.8).
    pub(crate) command: Option<Command>,
}

impl Draw {
    /// True for a particle draw (sprites, ribbons and mesh particles: the only draws with their
    /// own command).
    pub(crate) fn is_particle(&self) -> bool {
        self.command.is_some()
    }
}

/// A pipeline and its push constants, for a one-call draw (the sky, the grid).
pub(crate) type FullDraw = Option<(Pipeline, Vec<u8>)>;

/// The forward pass's resolved graph textures.
pub(crate) struct ForwardTargets {
    pub(crate) hdr: GraphTexture,
    /// Motion vectors, resolved (M4 4.3b2).
    pub(crate) motion: GraphTexture,
    /// Depth (single-sample and stored when the frame keeps it for a temporal resolve).
    pub(crate) depth: GraphTexture,
    /// A single-sample depth post-processing can sample (M16 16.4), when asked for: `depth`
    /// itself, or with MSAA its min resolve.
    pub(crate) sampled_depth: Option<GraphTexture>,
}

/// The split's HZB build: the frame's HZB, its pipeline, and the device (for bindless indices);
/// and the `hzb` view's draw, last in pass 2, in that view.
pub(crate) struct Split {
    pub(crate) hzb: Hzb,
    pub(crate) pipeline: Pipeline,
    pub(crate) device: Arc<dyn Device>,
    pub(crate) view: FullDraw,
}

/// The camera's prepass (virtual shadow maps mark pages from it; GI techniques read it, M9 9.0b4):
/// depth only, or with the normals target.
pub(crate) struct Prepass {
    /// The depth pipeline and the M1 opaque draws as depth draws (depth only); masked ones keep
    /// their holes through the cut-out pipeline (or their shader graph's).
    pub(crate) pipeline: Pipeline,
    pub(crate) cutout: Pipeline,
    pub(crate) draws: Vec<ShadowDraw>,
    /// The visible blended M1 draws as depth draws, into their own target (M9 9.8a1).
    pub(crate) translucent: Vec<ShadowDraw>,
    /// Pass 1's and pass 2's buckets on the depth pipelines (depth only).
    pub(crate) early: Vec<BucketDraw>,
    pub(crate) late: Vec<BucketDraw>,
    /// Draw the normals target instead (the depth-only draws are then unused).
    pub(crate) normals: Option<PrepassNormals>,
    /// The depth target, made by the frame when something samples it by bindless index (soft
    /// particles, M11 11.8); a graph texture otherwise.
    pub(crate) depth: Option<concordia_rhi::Texture>,
}

/// The prepass's normals and roughness (`pipelines::PREPASS_NORMALS`, M9 9.0b4): its target and
/// the draws that write it with depth.
pub(crate) struct PrepassNormals {
    /// The target, made by the frame (its bindless index is in the frame block).
    pub(crate) texture: concordia_rhi::Texture,
    /// The lobes target beside it, when the GI technique reads it (M9 9.7c).
    pub(crate) lobes: Option<concordia_rhi::Texture>,
    /// The M1 opaque draws on the normals pipeline (the forward pass's push constants).
    pub(crate) draws: Vec<Draw>,
    /// Pass 1's and pass 2's forward buckets on the routes' normals pipelines.
    pub(crate) early: Vec<BucketDraw>,
    pub(crate) late: Vec<BucketDraw>,
}

/// What one prepass part draws: depth alone, or depth and the normals targets (the normals and
/// the lobes target, if drawn).
enum PrepassPart {
    Depth(DepthPipelines, Vec<ShadowDraw>, Vec<BucketDraw>),
    Normals(NormalsTargets, Vec<Draw>, Vec<BucketDraw>),
}

/// The depth prepass's pipelines: whole draws, and masked draws' cut-outs.
type DepthPipelines = (Pipeline, Pipeline);

/// The normals target and the lobes target, if drawn.
type NormalsTargets = (GraphTexture, Option<GraphTexture>);

/// The prepass's graph textures: single-sample depth (sampled), the normals target and the lobes
/// target, if drawn, and the translucent surfaces' nearest depth, if any are visible (M9 9.8a1).
pub(crate) struct PrepassTargets {
    pub(crate) depth: GraphTexture,
    pub(crate) normals: Option<GraphTexture>,
    pub(crate) lobes: Option<GraphTexture>,
    pub(crate) translucent: Option<GraphTexture>,
}

impl PrepassTargets {
    /// The depths virtual shadow maps mark their pages from: opaque, then translucent.
    pub(crate) fn marking_depths(&self) -> Vec<GraphTexture> {
        std::iter::once(self.depth)
            .chain(self.translucent)
            .collect()
    }
}

/// Adds the prepass (and, with `split`, the HZB from its depth, pass 2's culling and pass 2's
/// prepass); returns its targets and the `hzb` view's draw for `forward`.
pub(crate) fn add_prepass(
    graph: &mut RenderGraph,
    size: (NonZeroU32, NonZeroU32),
    prepass: Prepass,
    split: Option<Split>,
    meshlets: Option<&MeshletJob>,
) -> (PrepassTargets, FullDraw) {
    // Copied out too: the prepass readback reads its depth (M21 21.71).
    let usage = TextureUsage::RENDER_TARGET
        | TextureUsage::SAMPLED
        | TextureUsage::BINDLESS
        | TextureUsage::COPY_SRC;
    let Prepass {
        pipeline,
        cutout,
        draws,
        translucent,
        early,
        late,
        normals,
        depth,
    } = prepass;
    let depth = match depth {
        Some(texture) => graph.import_texture(
            "prepass_depth",
            texture,
            desc(size, DEPTH, SampleCount::X1, usage, "prepass_depth"),
            Layout::Undefined,
            None,
        ),
        None => graph.create_texture(desc(size, DEPTH, SampleCount::X1, usage, "prepass_depth")),
    };
    let mut import = |name: &str, texture, format| {
        graph.import_texture(
            name,
            texture,
            desc(size, format, SampleCount::X1, NORMALS_USAGE, ""),
            Layout::Undefined,
            None,
        )
    };
    let (first, second, normals) = match normals {
        Some(n) => {
            let target = import(
                "prepass_normals",
                n.texture,
                crate::pipelines::PREPASS_NORMALS,
            );
            let lobes = n
                .lobes
                .map(|l| import("prepass_lobes", l, crate::pipelines::PREPASS_LOBES));
            (
                PrepassPart::Normals((target, lobes), n.draws, n.early),
                PrepassPart::Normals((target, lobes), Vec::new(), n.late),
                Some((target, lobes)),
            )
        }
        None => (
            PrepassPart::Depth((pipeline, cutout), draws, early),
            PrepassPart::Depth((pipeline, cutout), Vec::new(), late),
            None,
        ),
    };
    add_depth_part(graph, "forward.prepass", depth, true, first);
    let translucent = add_translucent_depth(graph, size, (pipeline, cutout), translucent);
    let targets = PrepassTargets {
        depth,
        normals: normals.map(|n| n.0),
        lobes: normals.and_then(|n| n.1),
        translucent,
    };
    let Some(split) = split else {
        return (targets, None);
    };
    let view = split.view.clone();
    add_hzb(graph, depth, split);
    if let Some(m) = meshlets {
        m.add_late_pass(graph);
    }
    add_depth_part(graph, "forward.prepass_late", depth, false, second);
    (targets, view)
}

/// `forward.prepass_translucent`: the visible blended draws' nearest depth into a target of their
/// own (the forward pass keeps testing against the opaque depth), or None when there are none.
fn add_translucent_depth(
    graph: &mut RenderGraph,
    size: (NonZeroU32, NonZeroU32),
    pipelines: DepthPipelines,
    draws: Vec<ShadowDraw>,
) -> Option<GraphTexture> {
    if draws.is_empty() {
        return None;
    }
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::BINDLESS;
    let depth = graph.create_texture(desc(
        size,
        DEPTH,
        SampleCount::X1,
        usage,
        "prepass_translucent_depth",
    ));
    let part = PrepassPart::Depth(pipelines, draws, Vec::new());
    add_depth_part(graph, "forward.prepass_translucent", depth, true, part);
    Some(depth)
}

/// The normals target's usages: drawn, sampled by bindless index, read back by tests.
pub(crate) const NORMALS_USAGE: TextureUsage = TextureUsage::RENDER_TARGET
    .union(TextureUsage::SAMPLED)
    .union(TextureUsage::BINDLESS)
    .union(TextureUsage::COPY_SRC);

/// One prepass part into `depth` (cleared when `clear`, as is the normals target).
fn add_depth_part(
    graph: &mut RenderGraph,
    name: &str,
    depth: GraphTexture,
    clear: bool,
    part: PrepassPart,
) {
    let colors: Vec<GraphTexture> = match &part {
        PrepassPart::Normals((target, lobes), ..) => {
            std::iter::once(*target).chain(*lobes).collect()
        }
        PrepassPart::Depth(..) => Vec::new(),
    };
    let writes = colors.clone();
    graph.add_pass_recorded(
        name,
        |p| {
            p.uses(depth, Use::DepthWrite);
            for target in writes {
                p.uses(target, Use::ColorWrite);
            }
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            let colors = colors
                .iter()
                .map(|target| ColorAttachment {
                    texture: ctx.texture(*target),
                    resolve: None,
                    load: match clear {
                        true => LoadOp::Clear(ClearValue::Color([0.0; 4])),
                        false => LoadOp::Load,
                    },
                    store: StoreOp::Store,
                })
                .collect();
            ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                colors,
                depth: Some(DepthAttachment {
                    texture: ctx.texture(depth),
                    resolve: None,
                    load: match clear {
                        true => LoadOp::Clear(ClearValue::Depth(0.0)),
                        false => LoadOp::Load,
                    },
                    store: StoreOp::Store,
                }),
                extent: None,
            }));
            match &part {
                PrepassPart::Depth((whole, cutout), draws, buckets) => {
                    let mut bound = None;
                    for draw in draws {
                        let pipeline = draw.material.map_or(*whole, |m| m.pipeline(*cutout));
                        if bound != Some(pipeline) {
                            ctx.commands.push(Command::SetPipeline(pipeline));
                            bound = Some(pipeline);
                        }
                        ctx.commands
                            .push(Command::PushConstants(draw.bytes(draw.push.cascade)));
                        ctx.commands.push(Command::Draw {
                            vertices: 0..draw.vertices,
                            instances: 0..draw.instances,
                        });
                    }
                    draw_buckets(buckets, &mut ctx.commands.commands, None);
                }
                PrepassPart::Normals(_, draws, buckets) => {
                    let bound = draw_m1(draws, &mut ctx.commands.commands, None, None);
                    draw_buckets(buckets, &mut ctx.commands.commands, bound);
                }
            }
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
}

/// What one forward pass draws: the sky, M1 draws (opaque first), buckets, the grid, and a
/// full-screen draw over everything (the `hzb` view).
#[derive(Clone)]
struct Contents {
    sky: FullDraw,
    draws: Vec<Draw>,
    buckets: Vec<BucketDraw>,
    grid: FullDraw,
    over: FullDraw,
}

/// Which part of the frame a forward pass is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The only one: clears and resolves.
    Whole,
    /// Pass 1 of a split: clears, keeps every target, resolves depth with min.
    Early,
    /// Pass 2 of a split: loads every target and resolves colour.
    Late,
    /// The opaque part before the scene colour copy (M21 21.15): clears (`clears`) or loads like
    /// `Whole` or `Late`, resolves colour for the copy, and keeps every target for the
    /// translucent part after it (a `Late`).
    BeforeCopy {
        /// Whether it clears (no split) or loads (a split's pass 2).
        clears: bool,
    },
}

impl Part {
    /// Whether it loads what an earlier part drew.
    fn loads(self) -> bool {
        matches!(self, Self::Late | Self::BeforeCopy { clears: false })
    }

    /// Whether a later part loads its targets.
    fn keeps(self) -> bool {
        matches!(self, Self::Early | Self::BeforeCopy { .. })
    }
}

/// The graph textures a forward pass draws into.
#[derive(Debug, Clone, Copy)]
struct Targets {
    hdr: GraphTexture,
    motion: GraphTexture,
    depth: GraphTexture,
    /// Multisampled colour and motion (with MSAA).
    msaa: Option<(GraphTexture, GraphTexture)>,
    /// Pass 1's resolved depth (a split with MSAA), or the sampled depth's resolve.
    resolved: Option<GraphTexture>,
    /// How the depth resolves: min where the device has it (a split needs it), else sample zero.
    depth_filter: DepthResolve,
    /// Store the depth after the last pass: a temporal resolve samples it (M4 4.6), or the draw
    /// replay tests against it (M7 7.0b2).
    store_depth: bool,
    /// Post-processing samples the depth (M16 16.4): with MSAA, every pass that ends the depth
    /// resolves it into `resolved`, not only a split's first.
    sample_depth: bool,
}

/// Adds the forward pass (or, with `split`, its two halves, the HZB build and pass 2's culling),
/// and, with `replay` and particles to draw, the draw replay after it ([`REPLAY_PASS`]). The depth
/// is kept for a temporal resolve with `keep_depth`, and made sampleable with `sample_depth`; a
/// multisampled depth resolves with `depth_filter` (a split needs [`DepthResolve::Min`]). With
/// `scene_color` (M21 21.15) the lit opaque colour is copied into it before the translucent draws,
/// which then draw in a part of their own ([`SCENE_COLOR_PASS`], [`TRANSLUCENT_PASS`]).
pub(crate) fn add_forward(
    graph: &mut RenderGraph,
    view: &CameraView,
    (draws, meshlets): (Vec<Draw>, Option<MeshletJob>),
    (samples, size, depth_filter): (SampleCount, (NonZeroU32, NonZeroU32), DepthResolve),
    shadow_maps: &[GraphTexture],
    (sky, grid, over): (FullDraw, FullDraw, FullDraw),
    (split, (keep_depth, sample_depth), replay, scene_color): (
        Option<Split>,
        (bool, bool),
        bool,
        Option<GraphTexture>,
    ),
) -> ForwardTargets {
    let particles: Vec<Draw> = match replay {
        true => draws.iter().filter(|d| d.is_particle()).cloned().collect(),
        false => Vec::new(),
    };
    let mut targets = create_targets(
        graph,
        samples,
        size,
        (
            split.is_some(),
            keep_depth,
            sample_depth,
            scene_color.is_some(),
        ),
    );
    debug_assert!(
        split.is_none() || samples == SampleCount::X1 || depth_filter == DepthResolve::Min,
        "a multisampled split's HZB needs the farthest sample"
    );
    targets.depth_filter = depth_filter;
    targets.store_depth = keep_depth || sample_depth || !particles.is_empty();
    // HDR alpha is the reactive mask (M4 4.6): 0 under the sky and opaque surfaces, blended
    // coverage over them. Nothing else reads it.
    let [r, g, b, _] = view.camera.clear;
    let clear = [r, g, b, 0.0];
    let (forward, late) = match &meshlets {
        Some(m) => (m.forward.clone(), m.forward_late.clone()),
        None => (Vec::new(), Vec::new()),
    };
    let opaque = draws.iter().take_while(|d| !d.blend).count();
    // With a scene colour copy (M21 21.15) the translucent draws, the grid and the draw over
    // everything wait for a part of their own after it; the opaque parts keep their targets.
    let copying = scene_color.is_some();
    let mut draws = draws;
    let translucent = match copying {
        true => draws.split_off(opaque),
        false => Vec::new(),
    };
    let unless_copying = |d: &FullDraw| d.clone().filter(|_| !copying);
    let last_over = match split {
        None => {
            // After a prepass, pass 2's buckets are drawn here too (empty otherwise).
            let all = Contents {
                sky,
                draws,
                buckets: forward.into_iter().chain(late).collect(),
                grid: unless_copying(&grid),
                over: unless_copying(&over),
            };
            let part = match copying {
                true => Part::BeforeCopy { clears: true },
                false => Part::Whole,
            };
            add_part(graph, "forward", part, (targets, clear), shadow_maps, all);
            over
        }
        Some(split) => {
            let early = Contents {
                sky,
                draws: draws[..opaque].to_vec(),
                buckets: forward,
                grid: None,
                over: None,
            };
            add_part(
                graph,
                "forward",
                Part::Early,
                (targets, clear),
                shadow_maps,
                early,
            );
            let view = split.view.clone();
            add_hzb(graph, targets.resolved.unwrap_or(targets.depth), split);
            if let Some(m) = &meshlets {
                m.add_late_pass(graph);
            }
            let rest = Contents {
                sky: None,
                draws: draws[opaque..].to_vec(),
                buckets: late,
                grid: unless_copying(&grid),
                over: unless_copying(&view),
            };
            let part = match copying {
                true => Part::BeforeCopy { clears: false },
                false => Part::Late,
            };
            add_part(
                graph,
                "forward_late",
                part,
                (targets, clear),
                shadow_maps,
                rest,
            );
            view
        }
    };
    if let Some(copy) = scene_color {
        add_scene_color_copy(graph, targets.hdr, copy, size);
        let sampled: Vec<GraphTexture> = shadow_maps.iter().copied().chain([copy]).collect();
        let after = Contents {
            sky: None,
            draws: translucent,
            buckets: Vec::new(),
            grid,
            over: last_over,
        };
        add_part(
            graph,
            TRANSLUCENT_PASS,
            Part::Late,
            (targets, clear),
            &sampled,
            after,
        );
    }
    if !particles.is_empty() {
        add_replay(graph, targets.depth, (samples, size), particles);
    }
    ForwardTargets {
        hdr: targets.hdr,
        motion: targets.motion,
        depth: targets.depth,
        sampled_depth: sample_depth.then(|| targets.resolved.unwrap_or(targets.depth)),
    }
}

/// The scene colour copy's pass (M21 21.15): the lit opaque colour, before the translucent draws.
pub const SCENE_COLOR_PASS: &str = "forward.scene_color";

/// The translucent draws' part of the forward pass after a scene colour copy (M21 21.15).
pub const TRANSLUCENT_PASS: &str = "forward.translucent";

/// The scene colour copy's usages: copied into, sampled by bindless index, read back by tests.
pub(crate) const SCENE_COLOR_USAGE: TextureUsage = TextureUsage::SAMPLED
    .union(TextureUsage::BINDLESS)
    .union(TextureUsage::COPY_DST)
    .union(TextureUsage::COPY_SRC);

/// Adds [`SCENE_COLOR_PASS`]: the resolved HDR so far copied into `copy`.
fn add_scene_color_copy(
    graph: &mut RenderGraph,
    hdr: GraphTexture,
    copy: GraphTexture,
    (width, height): (NonZeroU32, NonZeroU32),
) {
    graph.add_pass_recorded(
        SCENE_COLOR_PASS,
        |p| {
            p.uses(hdr, Use::CopySrc);
            p.uses(copy, Use::CopyDst);
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.push(Command::CopyTexture {
                src: ctx.texture(hdr),
                src_origin: TextureOrigin::default(),
                dst: ctx.texture(copy),
                dst_origin: TextureOrigin::default(),
                extent: [width, height, NonZeroU32::MIN],
            });
            Ok(())
        })),
    );
}

/// The draw replay's pass (M7 7.0b2): perf mode's particle draw time on devices that can't time
/// draws inside a render pass.
pub const REPLAY_PASS: &str = "sparx.draw_replay";

/// Adds [`REPLAY_PASS`]: `particles` again (the forward pass's particle draws, same pipelines,
/// push constants, commands and order) into scratch colour targets of the forward pass's formats
/// and sample count (cleared, never stored: no bandwidth on a tile-based GPU), depth-tested against
/// the frame's depth (loaded, never stored). The frame's image is untouched.
fn add_replay(
    graph: &mut RenderGraph,
    depth: GraphTexture,
    (samples, size): (SampleCount, (NonZeroU32, NonZeroU32)),
    particles: Vec<Draw>,
) {
    let rt = TextureUsage::RENDER_TARGET;
    let hdr = graph.create_texture(desc(size, HDR, samples, rt, "replay_hdr"));
    let motion = graph.create_texture(desc(size, MOTION, samples, rt, "replay_motion"));
    graph.add_pass_recorded(
        REPLAY_PASS,
        |p| {
            p.uses(hdr, Use::ColorWrite);
            p.uses(motion, Use::ColorWrite);
            p.uses(depth, Use::DepthWrite);
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            let scratch = |t| ColorAttachment {
                texture: ctx.texture(t),
                resolve: None,
                load: LoadOp::Clear(ClearValue::Color([0.0; 4])),
                store: StoreOp::DontCare,
            };
            let desc = RenderPassDesc {
                colors: vec![scratch(hdr), scratch(motion)],
                depth: Some(DepthAttachment {
                    texture: ctx.texture(depth),
                    resolve: None,
                    load: LoadOp::Load,
                    store: StoreOp::DontCare,
                }),
                extent: None,
            };
            ctx.commands.push(Command::BeginRenderPass(desc));
            draw_m1(&particles, &mut ctx.commands.commands, None, None);
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
}

/// The pass's targets; a split's HZB source (the depth, or its min resolve with MSAA) is sampled,
/// and the HDR is a copy source when the scene colour is copied (`copy`, M21 21.15).
fn create_targets(
    graph: &mut RenderGraph,
    samples: SampleCount,
    size: (NonZeroU32, NonZeroU32),
    (split, keep_depth, sample_depth, copy): (bool, bool, bool, bool),
) -> Targets {
    debug_assert!(
        !keep_depth || samples == SampleCount::X1,
        "kept depth is single-sample"
    );
    let sampled = TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::BINDLESS;
    let multisampled = samples != SampleCount::X1;
    let hdr_usage = match copy {
        true => sampled | TextureUsage::COPY_SRC,
        false => sampled,
    };
    let hdr = graph.create_texture(desc(size, HDR, SampleCount::X1, hdr_usage, "hdr"));
    let depth_usage = match (split || keep_depth || sample_depth) && !multisampled {
        true => sampled,
        false => TextureUsage::RENDER_TARGET,
    };
    let depth = graph.create_texture(desc(size, DEPTH, samples, depth_usage, "depth"));
    let motion = graph.create_texture(desc(
        size,
        MOTION,
        SampleCount::X1,
        sampled | TextureUsage::COPY_SRC,
        "motion",
    ));
    let msaa = multisampled.then(|| {
        let rt = TextureUsage::RENDER_TARGET;
        (
            graph.create_texture(desc(size, HDR, samples, rt, "hdr_msaa")),
            graph.create_texture(desc(size, MOTION, samples, rt, "motion_msaa")),
        )
    });
    let resolved = ((split || sample_depth) && multisampled).then(|| {
        graph.create_texture(desc(
            size,
            DEPTH,
            SampleCount::X1,
            sampled,
            "depth_resolved",
        ))
    });
    Targets {
        hdr,
        motion,
        depth,
        msaa,
        resolved,
        depth_filter: DepthResolve::Min,
        store_depth: keep_depth,
        sample_depth,
    }
}

/// One forward pass of `part`, drawing `contents` into `targets`.
fn add_part(
    graph: &mut RenderGraph,
    name: &str,
    part: Part,
    (targets, clear): (Targets, [f32; 4]),
    shadow_maps: &[GraphTexture],
    contents: Contents,
) {
    let shadow_maps = shadow_maps.to_vec();
    graph.add_pass_recorded(
        name,
        |p| {
            p.uses(targets.depth, Use::DepthWrite);
            match targets.msaa {
                Some((hdr, motion)) => {
                    p.uses(hdr, Use::ColorWrite);
                    p.uses(motion, Use::ColorWrite);
                    if part != Part::Early {
                        p.uses(targets.hdr, Use::ColorWrite);
                        p.uses(targets.motion, Use::ColorWrite);
                    }
                }
                None => {
                    p.uses(targets.hdr, Use::ColorWrite);
                    p.uses(targets.motion, Use::ColorWrite);
                }
            }
            if let Some(resolved) = targets.resolved.filter(|_| resolves(part, &targets)) {
                p.uses(resolved, Use::DepthWrite);
            }
            for map in &shadow_maps {
                p.uses(*map, Use::SampledRead);
            }
            // A later part loads what this one keeps, which the graph doesn't see as a read.
            if part.keeps() {
                p.side_effect();
            }
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.push(Command::BeginRenderPass(pass_desc(
                ctx, part, targets, clear,
            )));
            record(
                &contents,
                &mut ctx.commands.commands,
                ctx.timer.as_deref_mut(),
            );
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
}

/// Whether a forward pass of `part` resolves the multisampled depth: a split's first (for the
/// HZB), and every pass that ends the depth when post-processing samples it.
fn resolves(part: Part, t: &Targets) -> bool {
    part == Part::Early || (t.sample_depth && !matches!(part, Part::BeforeCopy { .. }))
}

/// The attachments of a forward pass of `part`.
fn pass_desc(ctx: &PassContext<'_>, part: Part, t: Targets, clear: [f32; 4]) -> RenderPassDesc {
    let (load, depth_load) = match part.loads() {
        true => (LoadOp::Load, LoadOp::Load),
        false => (
            LoadOp::Clear(ClearValue::Color(clear)),
            LoadOp::Clear(ClearValue::Depth(0.0)),
        ),
    };
    let color = |single: GraphTexture, msaa: Option<GraphTexture>, load| match msaa {
        Some(m) if part == Part::Early => ColorAttachment {
            texture: ctx.texture(m),
            resolve: None,
            load,
            store: StoreOp::Store,
        },
        Some(m) => ColorAttachment {
            texture: ctx.texture(m),
            resolve: Some(ctx.texture(single)),
            load,
            store: match part.keeps() {
                true => StoreOp::Store,
                false => StoreOp::DontCare,
            },
        },
        None => ColorAttachment {
            texture: ctx.texture(single),
            resolve: None,
            load,
            store: StoreOp::Store,
        },
    };
    let motion_load = match part.loads() {
        true => LoadOp::Load,
        false => LoadOp::Clear(ClearValue::Color([0.0; 4])),
    };
    RenderPassDesc {
        colors: vec![
            color(t.hdr, t.msaa.map(|m| m.0), load),
            color(t.motion, t.msaa.map(|m| m.1), motion_load),
        ],
        depth: Some(DepthAttachment {
            texture: ctx.texture(t.depth),
            resolve: t
                .resolved
                .filter(|_| resolves(part, &t))
                .map(|r| DepthResolveTarget {
                    texture: ctx.texture(r),
                    filter: t.depth_filter,
                }),
            load: depth_load,
            store: match part.keeps() || t.store_depth {
                true => StoreOp::Store,
                false => StoreOp::DontCare,
            },
        }),
        extent: None,
    }
}

/// Records `c` in order: the sky, the opaque M1 draws, the buckets, the blended draws, the grid,
/// the draw over everything. With `timer` (perf mode), each run of particle draws is a draw-timer
/// span (`sparx.draw`), in place: the order is unchanged (V5).
fn record(c: &Contents, commands: &mut Vec<Command>, mut timer: Option<&mut PassTimer>) {
    let full = |draw: &FullDraw, vertices: u32, commands: &mut Vec<Command>| {
        if let Some((pipeline, push)) = draw {
            commands.extend([
                Command::SetPipeline(*pipeline),
                Command::PushConstants(push.clone()),
                Command::Draw {
                    vertices: 0..vertices,
                    instances: 0..1,
                },
            ]);
        }
    };
    full(&c.sky, 3, commands);
    let opaque = c.draws.iter().take_while(|d| !d.blend).count();
    let bound = draw_m1(&c.draws[..opaque], commands, None, timer.as_deref_mut());
    let bound = draw_buckets(&c.buckets, commands, bound);
    draw_m1(&c.draws[opaque..], commands, bound, timer);
    full(&c.grid, 6, commands);
    full(&c.over, 3, commands);
}

/// Records M1 draws, binding each one's pipeline when it changes; returns the pipeline left bound.
/// With `timer`, each run of consecutive particle draws is one draw-timer span.
fn draw_m1(
    draws: &[Draw],
    commands: &mut Vec<Command>,
    mut bound: Option<Pipeline>,
    mut timer: Option<&mut PassTimer>,
) -> Option<Pipeline> {
    let mut span = false;
    for draw in draws {
        if let Some(t) = timer.as_deref_mut()
            && draw.is_particle() != span
        {
            match span {
                false => t.begin_draws(commands, crate::sparx::DRAW_SPAN),
                true => t.end_draws(commands),
            }
            span = !span;
        }
        if bound != Some(draw.pipeline) {
            commands.push(Command::SetPipeline(draw.pipeline));
            bound = Some(draw.pipeline);
        }
        commands.push(Command::PushConstants(draw.push.clone()));
        commands.push(draw.command.clone().unwrap_or(Command::Draw {
            vertices: 0..draw.vertices,
            instances: 0..draw.instances,
        }));
    }
    if let (Some(t), true) = (timer, span) {
        t.end_draws(commands);
    }
    bound
}

/// Records the buckets' draws; returns the pipeline left bound.
fn draw_buckets(
    buckets: &[BucketDraw],
    commands: &mut Vec<Command>,
    mut bound: Option<Pipeline>,
) -> Option<Pipeline> {
    for bucket in buckets {
        if bound != Some(bucket.pipeline) {
            commands.push(Command::SetPipeline(bucket.pipeline));
            bound = Some(bucket.pipeline);
        }
        commands.extend(bucket.commands());
    }
    bound
}

/// The `meshlet.hzb` pass: the HZB from pass 1's single-sample depth `source`.
fn add_hzb(graph: &mut RenderGraph, source: GraphTexture, split: Split) {
    graph.add_pass_recorded(
        "meshlet.hzb",
        |p| {
            p.uses(source, Use::SampledRead);
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            let depth = split.device.texture_index(ctx.texture(source))?.0;
            let hzb = split.device.buffer_index(split.hzb.buffer)?.0;
            ctx.commands
                .commands
                .extend(split.hzb.commands(split.pipeline, (depth, hzb)));
            Ok(())
        })),
    );
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use concordia_core::id::{DeterministicIdGen, IdSource};
    use concordia_core::math::Mat4;
    use concordia_rhi::{CommandList, DepthAttachment, Texture};

    use super::*;

    /// The forward pass's depth attachment, and which texture post-processing would sample, for a
    /// one-pass frame of `samples` that keeps its depth for temporal (`keep`) and/or for sampling
    /// (`sample`), recorded on the CPU with stand-in textures.
    fn forward_depth(samples: SampleCount, keep: bool, sample: bool) -> (DepthAttachment, bool) {
        forward_depth_with(samples, keep, sample, DepthResolve::Min)
    }

    fn forward_depth_with(
        samples: SampleCount,
        keep: bool,
        sample: bool,
        filter: DepthResolve,
    ) -> (DepthAttachment, bool) {
        let mut graph = RenderGraph::new();
        let view = CameraView {
            entity: DeterministicIdGen::new(1).next_id().unwrap(),
            world: Mat4::IDENTITY,
            camera: crate::Camera::default(),
        };
        let n = |v| NonZeroU32::new(v).unwrap();
        let targets = add_forward(
            &mut graph,
            &view,
            (Vec::new(), None),
            (samples, (n(8), n(8)), filter),
            &[],
            (None, None, None),
            (None, (keep, sample), false, None),
        );
        let read = targets.sampled_depth.unwrap_or(targets.depth);
        graph.add_pass_recorded(
            "reader",
            |p| {
                p.uses(targets.hdr, Use::SampledRead);
                p.uses(read, Use::SampledRead);
                p.side_effect();
            },
            None,
        );
        let compiled = graph.compile(&|_| (0, 1)).unwrap();
        let transients: BTreeMap<_, _> = compiled
            .placements()
            .keys()
            .enumerate()
            .map(|(i, &t)| (t, Texture::from_raw(i as u32 + 1, 1)))
            .collect();
        let mut list = CommandList::new("frame");
        compiled.execute(&graph, &transients, &mut list).unwrap();
        let depth = list
            .commands
            .iter()
            .find_map(|c| match c {
                Command::BeginRenderPass(d) => d.depth.clone(),
                _ => None,
            })
            .expect("the forward pass has a depth attachment");
        (depth, targets.sampled_depth.is_some())
    }

    /// Post-processing samples the depth after the pass: one sample without temporal stores it;
    /// with neither temporal nor sampling it is discarded as before (off is unchanged).
    #[test]
    fn sampled_depth_is_stored_without_temporal() {
        let (depth, sampled) = forward_depth(SampleCount::X1, false, true);
        assert!(sampled);
        assert_eq!(depth.store, StoreOp::Store);
        assert!(depth.resolve.is_none());
        let (depth, sampled) = forward_depth(SampleCount::X1, false, false);
        assert!(!sampled);
        assert_eq!(depth.store, StoreOp::DontCare, "off is today's pass");
        let (depth, _) = forward_depth(SampleCount::X1, true, false);
        assert_eq!(depth.store, StoreOp::Store, "temporal keeps it");
    }

    /// With MSAA, the one pass min-resolves the depth into the single-sample target that is
    /// sampled; without sampling there is no resolve.
    #[test]
    fn msaa_sampled_depth_is_min_resolved() {
        let (depth, sampled) = forward_depth(SampleCount::X4, false, true);
        assert!(sampled);
        let resolve = depth.resolve.expect("a depth resolve");
        assert_eq!(resolve.filter, DepthResolve::Min);
        assert_ne!(resolve.texture, depth.texture);
        let (depth, _) = forward_depth(SampleCount::X4, false, false);
        assert!(depth.resolve.is_none(), "off is today's pass");
    }

    /// A device without min resolves (lavapipe) resolves the sampled depth with sample zero.
    #[test]
    fn msaa_sampled_depth_falls_back_to_sample_zero() {
        let (depth, _) = forward_depth_with(SampleCount::X4, false, true, DepthResolve::SampleZero);
        let resolve = depth.resolve.expect("a depth resolve");
        assert_eq!(resolve.filter, DepthResolve::SampleZero);
    }
}
