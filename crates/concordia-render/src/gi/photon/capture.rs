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

use super::surface_cache::CacheTarget;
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
    /// The atlas textures, in [`CacheTarget::ALL`] order.
    pub textures: [Texture; 4],
    pub side: NonZeroU32,
    /// The captured textures' first use: clear them whole (their contents are undefined).
    pub first_use: bool,
    /// The lighting commands (M9 9.4a) and whether they write the radiance texture first.
    pub light: Option<(Vec<Command>, bool)>,
}

/// The usage the captured textures are made with.
pub(crate) const ATLAS_USAGE: TextureUsage = TextureUsage::SAMPLED
    .union(TextureUsage::BINDLESS)
    .union(TextureUsage::RENDER_TARGET)
    .union(TextureUsage::COPY_SRC);

/// Adds `gi.capture` (when cards are captured) and `gi.card_light` (when lit) to the frame.
pub(crate) fn add_capture(graph: &mut RenderGraph, pass: CapturePass) {
    let first_light = pass.light.as_ref().is_some_and(|(_, first)| *first);
    let targets: Vec<GraphTexture> = CacheTarget::ALL
        .iter()
        .zip(pass.textures)
        .map(|(&target, texture)| {
            let fresh = match target {
                CacheTarget::Radiance => first_light,
                _ => pass.first_use,
            };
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
        })
        .collect();
    let captured = [targets[0], targets[1], targets[2]];
    if !pass.draws.is_empty() {
        add_draws(
            graph,
            captured,
            pass.draws,
            pass.clear,
            pass.first_use,
            pass.side,
        );
    }
    if let Some((commands, _)) = pass.light {
        let radiance = targets[3];
        graph.add_pass_recorded(
            "gi.card_light",
            move |p| {
                for t in captured {
                    p.uses(t, Use::SampledRead);
                }
                p.uses(radiance, Use::StorageWrite);
                p.side_effect();
            },
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                ctx.commands.commands.extend(commands.iter().cloned());
                Ok(())
            })),
        );
    }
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
