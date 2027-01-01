//! The surface cache's capture pass (M9 9.3b): one render pass into the cache's atlas textures,
//! each card drawn in its rectangle (viewport and scissor) after clearing it, with the instance's
//! own material program (`card_capture_fs`) and the card's orthographic frame block. Rectangles
//! never overlap, so one atlas-sized depth target cleared once serves every card.

use std::num::NonZeroU32;

use concordia_photon::atlas::Rect;
use concordia_rhi::{
    ClearValue, ColorAttachment, Command, DepthAttachment, Layout, LoadOp, Pipeline,
    RenderPassDesc, SampleCount, StoreOp, Texture, TextureDesc, TextureUsage, Viewport,
};

use super::surface_cache::{CacheTarget, CardWork};
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::pipelines::DEPTH;
use crate::renderer::desc;

/// One card's draw: its instance with the capture pipeline, into `rect`.
pub(crate) struct CaptureDraw {
    pub pipeline: Pipeline,
    pub push: Vec<u8>,
    pub vertices: u32,
    pub rect: Rect,
}

/// This frame's work on the cache's atlas: captures, then lighting.
pub(crate) struct CapturePass {
    /// The cards captured (none: only lighting this frame).
    pub draws: Vec<CaptureDraw>,
    /// Clears a rectangle (a full-screen triangle writing zeros and far depth).
    pub clear: Pipeline,
    /// The captured textures and the radiance texture, in [`CacheTarget::ALL`] order (the
    /// indirect pair travels with the lighting work).
    pub textures: [Texture; 4],
    pub side: NonZeroU32,
    /// The captured textures' first use: clear them whole (their contents are undefined).
    pub first_use: bool,
    /// The lighting work (M9 9.4a, 9.4b).
    pub light: Option<CardWork>,
    /// The gathers (M9 9.6a, 9.7a), after the lighting.
    pub gathers: Vec<super::gather::GatherWork>,
    /// The debug view (M9 9.9b), after the gathers.
    pub view: Option<super::view::ViewWork>,
}

/// The usage the captured textures are made with.
pub(crate) const ATLAS_USAGE: TextureUsage = TextureUsage::SAMPLED
    .union(TextureUsage::BINDLESS)
    .union(TextureUsage::RENDER_TARGET)
    .union(TextureUsage::COPY_SRC);

/// Adds `gi.capture` (when cards are captured), then `gi.card_light`, `gi.card_means` and
/// `gi.card_radiosity` (when lit), then the gathers (with the camera prepass's normals and lobes targets, `prepass`)
/// to the frame.
/// Light goes first, using the indirect irradiance radiosity gathered last frame, so radiosity
/// reads this frame's radiance: no pass reads what a later one writes. Then the debug view
/// (`gi.view`). Returns the passes' names, in order.
pub(crate) fn add_capture(
    graph: &mut RenderGraph,
    pass: CapturePass,
    prepass: Option<(GraphTexture, Option<GraphTexture>)>,
) -> Vec<&'static str> {
    let mut names = Vec::new();
    let first_radiance = pass.light.as_ref().is_some_and(|w| w.first_radiance);
    let import = |graph: &mut RenderGraph, target: CacheTarget, texture, fresh: bool| {
        let desc = TextureDesc {
            width: pass.side,
            height: pass.side,
            format: target.format(),
            usage: target.usage(),
            ..TextureDesc::default()
        };
        graph.import_texture(
            &format!("surface cache {target:?}"),
            texture,
            desc,
            if fresh {
                Layout::Undefined
            } else {
                Layout::ShaderRead
            },
            Some(Layout::ShaderRead),
        )
    };
    let targets: Vec<GraphTexture> = CacheTarget::ALL[..4]
        .iter()
        .zip(pass.textures)
        .map(|(&target, texture)| {
            let fresh = match target {
                CacheTarget::Radiance => first_radiance,
                _ => pass.first_use,
            };
            import(graph, target, texture, fresh)
        })
        .collect();
    let captured = [targets[0], targets[1], targets[2]];
    if !pass.draws.is_empty() {
        names.push("gi.capture");
        add_draws(
            graph,
            captured,
            pass.draws,
            pass.clear,
            pass.first_use,
            pass.side,
        );
    }
    if let Some(work) = pass.light {
        names.extend(add_lighting(graph, captured, targets[3], work, &import));
    }
    let Some(prepass) = prepass else {
        return names;
    };
    // After the lighting: the gathers read this frame's radiance.
    for gather in pass.gathers {
        names.push(gather.name);
        add_gather(graph, prepass, targets[3], gather);
    }
    if let Some(view) = pass.view {
        names.push("gi.view");
        add_view(graph, [prepass.0, captured[1], targets[3]], view);
    }
    names
}

/// The debug view's pass, reading the camera prepass and the cache's normals and radiance.
fn add_view(graph: &mut RenderGraph, reads: [GraphTexture; 3], view: super::view::ViewWork) {
    let desc = TextureDesc {
        width: NonZeroU32::new(view.size.0).unwrap_or(NonZeroU32::MIN),
        height: NonZeroU32::new(view.size.1).unwrap_or(NonZeroU32::MIN),
        format: super::gather::GATHER,
        usage: super::gather::GATHER_USAGE,
        ..TextureDesc::default()
    };
    let (texture, fresh) = view.target;
    let target = graph.import_texture(
        "gi.view",
        texture,
        desc,
        if fresh {
            Layout::Undefined
        } else {
            Layout::ShaderRead
        },
        Some(Layout::ShaderRead),
    );
    add_compute(graph, "gi.view", &reads, &[target], view.commands);
}

/// A gather's pass, reading the camera prepass (normals and lobes), the radiance atlas and its
/// history.
fn add_gather(
    graph: &mut RenderGraph,
    (normals, lobes): (GraphTexture, Option<GraphTexture>),
    radiance: GraphTexture,
    gather: super::gather::GatherWork,
) {
    let desc = TextureDesc {
        width: NonZeroU32::new(gather.size.0).unwrap_or(NonZeroU32::MIN),
        height: NonZeroU32::new(gather.size.1).unwrap_or(NonZeroU32::MIN),
        format: super::gather::GATHER,
        usage: super::gather::GATHER_USAGE,
        ..TextureDesc::default()
    };
    let mut import = |name: String, (texture, fresh): (Texture, bool)| {
        graph.import_texture(
            &name,
            texture,
            desc.clone(),
            if fresh {
                Layout::Undefined
            } else {
                Layout::ShaderRead
            },
            Some(Layout::ShaderRead),
        )
    };
    let target = import(gather.name.to_owned(), gather.target);
    let history = import(format!("{} history", gather.name), gather.history);
    let display = import(format!("{} display", gather.name), gather.display);
    let mut reads = vec![normals, radiance, history];
    reads.extend(lobes);
    add_compute(
        graph,
        gather.name,
        &reads,
        &[target, display],
        gather.commands,
    );
}

/// `gi.card_light`, then `gi.card_radiosity` with the indirect pair; returns the names added.
fn add_lighting(
    graph: &mut RenderGraph,
    captured: [GraphTexture; 3],
    radiance: GraphTexture,
    work: CardWork,
    import: &dyn Fn(&mut RenderGraph, CacheTarget, Texture, bool) -> GraphTexture,
) -> Vec<&'static str> {
    let pair = work.indirect.map(|p| {
        (
            import(graph, CacheTarget::Indirect, p.read.0, p.read.2),
            import(graph, CacheTarget::Indirect, p.write.0, p.write.2),
        )
    });
    let mut reads = captured.to_vec();
    reads.extend(pair.map(|(previous, _)| previous));
    add_commands(graph, "gi.card_light", &reads, radiance, work.light);
    let mut names = vec!["gi.card_light"];
    if !work.means.is_empty() {
        names.push("gi.card_means");
        let mut reads = vec![captured[0], captured[1], radiance];
        reads.extend(pair.map(|(previous, _)| previous));
        add_compute(graph, "gi.card_means", &reads, &[], work.means);
    }
    if let (Some(commands), Some((previous, next))) = (work.radiosity, pair) {
        names.push("gi.card_radiosity");
        // Reads the radiance just lit at the hits, the cards' normals and last frame's gather.
        add_commands(
            graph,
            "gi.card_radiosity",
            &[captured[1], radiance, previous],
            next,
            commands,
        );
    }
    names
}

/// A compute pass of `commands` reading `reads` and writing `write` as storage.
fn add_commands(
    graph: &mut RenderGraph,
    name: &'static str,
    reads: &[GraphTexture],
    write: GraphTexture,
    commands: Vec<Command>,
) {
    add_compute(graph, name, reads, &[write], commands);
}

/// A compute pass of `commands` reading `reads` and writing `writes` as storage.
fn add_compute(
    graph: &mut RenderGraph,
    name: &'static str,
    reads: &[GraphTexture],
    writes: &[GraphTexture],
    commands: Vec<Command>,
) {
    let (reads, writes) = (reads.to_vec(), writes.to_vec());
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

/// The capture render pass: every card's square cleared and drawn.
fn add_draws(
    graph: &mut RenderGraph,
    targets: [GraphTexture; 3],
    draws: Vec<CaptureDraw>,
    clear: Pipeline,
    first_use: bool,
    side: NonZeroU32,
) {
    let depth = graph.create_texture(desc(
        (side, side),
        DEPTH,
        SampleCount::X1,
        TextureUsage::RENDER_TARGET,
        "surface cache depth",
    ));
    graph.add_pass_recorded(
        "gi.capture",
        move |p| {
            for t in targets {
                p.uses(t, Use::ColorWrite);
            }
            p.uses(depth, Use::DepthWrite);
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            let load = match first_use {
                true => LoadOp::Clear(ClearValue::Color([0.0; 4])),
                false => LoadOp::Load,
            };
            let colors = targets
                .iter()
                .map(|t| ColorAttachment {
                    texture: ctx.texture(*t),
                    resolve: None,
                    load,
                    store: StoreOp::Store,
                })
                .collect();
            ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                colors,
                depth: Some(DepthAttachment {
                    texture: ctx.texture(depth),
                    resolve: None,
                    load: LoadOp::Clear(ClearValue::Depth(0.0)),
                    store: StoreOp::DontCare,
                }),
                extent: None,
            }));
            for draw in &draws {
                record_card(&mut ctx.commands.commands, draw, clear);
            }
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
}

/// Clears `draw`'s rectangle and draws its card into it.
fn record_card(commands: &mut Vec<Command>, draw: &CaptureDraw, clear: Pipeline) {
    let Rect {
        x,
        y,
        width,
        height,
    } = draw.rect;
    let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
        return;
    };
    commands.push(Command::SetViewport(Viewport {
        x: x as f32,
        y: y as f32,
        width: width as f32,
        height: height as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    }));
    commands.push(Command::SetScissor(concordia_rhi::Rect {
        x,
        y,
        width: w,
        height: h,
    }));
    commands.push(Command::SetPipeline(clear));
    commands.push(Command::Draw {
        vertices: 0..3,
        instances: 0..1,
    });
    commands.push(Command::SetPipeline(draw.pipeline));
    commands.push(Command::PushConstants(draw.push.clone()));
    commands.push(Command::Draw {
        vertices: 0..draw.vertices,
        instances: 0..1,
    });
}
