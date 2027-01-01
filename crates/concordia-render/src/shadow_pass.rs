//! GPU side of cascaded shadows: persistent shadow maps, caster draws and the graph passes.

use std::num::NonZeroU32;

use concordia_core::math::Vec3;
use concordia_rhi::{
    ClearValue, ColorAttachment, Command, DepthAttachment, Device, Layout, LoadOp, Pipeline,
    RenderPassDesc, SampleCount, StoreOp, Texture, TextureDesc, TextureUsage,
};

use crate::RenderError;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::pipelines::DEPTH;
use crate::shadow_layer::{CascadeLayer, CasterKind, OPTICAL};

/// One depth texture per cascade, kept across frames (re-created when the size or count changes).
#[derive(Default)]
pub(crate) struct ShadowMaps {
    resolution: u32,
    maps: Vec<(Texture, u32)>,
}

impl ShadowMaps {
    /// Textures and bindless indices for `count` cascades at `resolution`.
    pub(crate) fn ensure(
        &mut self,
        device: &dyn Device,
        resolution: u32,
        count: usize,
    ) -> Result<&[(Texture, u32)], RenderError> {
        if self.resolution != resolution || self.maps.len() != count {
            self.destroy(device);
            let side = NonZeroU32::new(resolution).unwrap_or(NonZeroU32::MIN);
            for i in 0..count {
                let texture = device.create_texture(&TextureDesc {
                    width: side,
                    height: side,
                    mip_levels: NonZeroU32::MIN,
                    samples: SampleCount::X1,
                    format: DEPTH,
                    usage: TextureUsage::RENDER_TARGET
                        | TextureUsage::SAMPLED
                        | TextureUsage::BINDLESS,
                    label: format!("shadow cascade {i}"),
                    ..Default::default()
                })?;
                self.maps.push((texture, device.texture_index(texture)?.0));
            }
            self.resolution = resolution;
        }
        Ok(&self.maps)
    }

    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        self.maps
            .drain(..)
            .for_each(|(t, _)| device.destroy_texture(t));
        self.resolution = 0;
    }
}

/// Push constants of a shadow draw (mirrors `ShadowPush` in `forward.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShadowPush {
    /// Frame block buffer.
    pub frame: u32,
    /// Instance buffer.
    pub instances: u32,
    /// Instance index.
    pub instance: u32,
    /// Index stream.
    pub indices: u32,
    /// Position stream.
    pub positions: u32,
    /// Cascade.
    pub cascade: u32,
    /// Joint index stream (read only by skinned instances).
    pub joints: u32,
    /// Joint weight stream (read only by skinned instances).
    pub weights: u32,
}

concordia_shaders::shader_struct!(ShadowPush {
    frame,
    instances,
    instance,
    indices,
    positions,
    cascade,
    joints,
    weights
});

impl ShadowPush {
    pub(crate) fn bytes(&self) -> Vec<u8> {
        [
            self.frame,
            self.instances,
            self.instance,
            self.indices,
            self.positions,
            self.cascade,
            self.joints,
            self.weights,
        ]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
    }
}

/// Push constants of a cut-out or blended caster's draw (mirrors `ShadowMaterialPush` in
/// `forward.slang`; M10 10.3): [`ShadowPush`], then its material and UV stream.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShadowMaterialPush {
    /// Frame block buffer.
    pub frame: u32,
    /// Instance buffer.
    pub instances: u32,
    /// Instance index.
    pub instance: u32,
    /// Index stream.
    pub indices: u32,
    /// Position stream.
    pub positions: u32,
    /// Cascade.
    pub cascade: u32,
    /// Joint index stream (read only by skinned instances).
    pub joints: u32,
    /// Joint weight stream (read only by skinned instances).
    pub weights: u32,
    /// Materials buffer.
    pub materials: u32,
    /// The material's first row.
    pub material: u32,
    /// UV stream.
    pub uvs: u32,
    /// The second UV stream (M5 5.0).
    pub uv1s: u32,
    /// Normal stream (a World Position Offset reads it, M21 21.13).
    pub normals: u32,
    /// Vertex colour stream, or `u32::MAX` for a mesh without one (M21 21.13).
    pub colors: u32,
}

concordia_shaders::shader_struct!(ShadowMaterialPush {
    frame,
    instances,
    instance,
    indices,
    positions,
    cascade,
    joints,
    weights,
    materials,
    material,
    uvs,
    uv1s,
    normals,
    colors
});

/// A cut-out or blended caster's material (M10 10.3): how it is drawn, the materials buffer, its
/// first row and its UV streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CasterMaterial {
    pub(crate) kind: CasterKind,
    pub(crate) materials: u32,
    pub(crate) material: u32,
    pub(crate) uvs: u32,
    pub(crate) uv1s: u32,
    /// Its normal stream (World Position Offset, M21 21.13).
    pub(crate) normals: u32,
    /// Its vertex colour stream (`NO_BUFFER`: none; M21 21.13).
    pub(crate) colors: u32,
    /// The pipeline running its shader graph's mask or tint in place of its kind's (ADR-0386).
    pub(crate) shaped: Option<Pipeline>,
}

impl CasterMaterial {
    /// Its pipeline: the shader graph's, else `base`.
    pub(crate) fn pipeline(&self, base: Pipeline) -> Pipeline {
        self.shaped.unwrap_or(base)
    }

    /// The push words following a caster's own: `ShadowMaterialPush`'s and `VsmPagePush`'s tail.
    pub(crate) fn words(&self) -> [u32; 6] {
        [
            self.materials,
            self.material,
            self.uvs,
            self.uv1s,
            self.normals,
            self.colors,
        ]
    }
}

/// A shadow caster: its push constants (cascade filled per pass) and vertex count.
#[derive(Clone)]
pub(crate) struct ShadowDraw {
    pub(crate) push: ShadowPush,
    pub(crate) vertices: u32,
    /// Consecutive instances drawn by this call (same mesh).
    pub(crate) instances: u32,
    /// A cut-out or blended caster's material (None: opaque, drawn whole).
    pub(crate) material: Option<CasterMaterial>,
}

impl ShadowDraw {
    /// How the caster is drawn.
    pub(crate) fn kind(&self) -> CasterKind {
        self.material.map_or(CasterKind::Opaque, |m| m.kind)
    }

    /// Its push constants for `cascade` (the material's words follow a cut-out or blended one's).
    pub(crate) fn bytes(&self, cascade: u32) -> Vec<u8> {
        let push = ShadowPush {
            cascade,
            ..self.push
        };
        let mut out = push.bytes();
        if let Some(m) = self.material {
            m.words().iter().for_each(|w| out.extend(w.to_le_bytes()));
        }
        out
    }
}

/// The shadow pipelines: opaque depth, cut-out depth, and the blended casters' optical depth.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShadowPipelines {
    pub(crate) depth: Pipeline,
    pub(crate) cutout: Pipeline,
    pub(crate) optical: Pipeline,
}

/// The shadow work of one frame.
pub(crate) struct ShadowJob {
    pub(crate) maps: Vec<(Texture, u32)>,
    pub(crate) resolution: u32,
    pub(crate) pipelines: ShadowPipelines,
    pub(crate) casters: Vec<ShadowDraw>,
    /// The sun's transmittance layer per cascade, when a blended caster casts (M10 10.3).
    pub(crate) layers: Vec<CascadeLayer>,
    /// The meshlet casters' bucket per cascade (culled for that cascade's view).
    pub(crate) meshlets: Vec<crate::meshlet_pass::BucketDraw>,
    /// The maps already hold exactly these shadows: sample them, draw nothing.
    pub(crate) reuse: bool,
}

/// The graph textures of a frame's cascades: what the forward pass samples, and each cascade's
/// transmittance layer (its depth and optical depth; none without a layer).
pub(crate) type ShadowTextures = (Vec<GraphTexture>, Vec<(GraphTexture, GraphTexture)>);

/// One depth pass per cascade, and with a transmittance layer two more (the blended casters'
/// nearest depth, then their optical depth); returns the graph textures the forward pass samples
/// and the layers' (particles add to them later, M10 10.3b).
pub(crate) fn add_shadow_passes(graph: &mut RenderGraph, job: ShadowJob) -> ShadowTextures {
    let side = NonZeroU32::new(job.resolution).unwrap_or(NonZeroU32::MIN);
    let (translucent, casters): (Vec<ShadowDraw>, Vec<ShadowDraw>) = job
        .casters
        .into_iter()
        .partition(|d| d.kind() == CasterKind::Translucent);
    let casters = std::sync::Arc::new(casters);
    let translucent = std::sync::Arc::new(translucent);
    let meshlets = std::sync::Arc::new(job.meshlets);
    let before = if job.reuse {
        Layout::ShaderRead
    } else {
        Layout::Undefined
    };
    let import = |graph: &mut RenderGraph, name: String, texture: Texture, format| {
        let desc = TextureDesc {
            width: side,
            height: side,
            mip_levels: NonZeroU32::MIN,
            samples: SampleCount::X1,
            format,
            usage: TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED,
            label: String::new(),
            ..Default::default()
        };
        graph.import_texture(&name, texture, desc, before, None)
    };
    let mut textures = Vec::with_capacity(job.maps.len() * 3);
    let mut layers = Vec::with_capacity(job.layers.len());
    for (cascade, (texture, _)) in job.maps.iter().enumerate() {
        let map = import(graph, format!("shadow {cascade}"), *texture, DEPTH);
        textures.push(map);
        let layer = job.layers.get(cascade).map(|l| {
            (
                import(
                    graph,
                    format!("shadow layer depth {cascade}"),
                    l.depth.0,
                    DEPTH,
                ),
                import(
                    graph,
                    format!("shadow layer {cascade}"),
                    l.optical.0,
                    OPTICAL,
                ),
            )
        });
        textures.extend(layer.iter().flat_map(|(d, o)| [*d, *o]));
        layers.extend(layer);
        if job.reuse {
            continue;
        }
        let (casters, meshlets, pipelines) = (casters.clone(), meshlets.clone(), job.pipelines);
        let cascade = cascade as u32;
        graph.add_pass_recorded(
            &format!("shadow {cascade}"),
            |p| p.uses(map, Use::DepthWrite),
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                ctx.commands.push(begin_depth(ctx.texture(map)));
                record_casters(&mut ctx.commands.commands, &casters, pipelines, cascade);
                if let Some(bucket) = meshlets.get(cascade as usize) {
                    ctx.commands.push(Command::SetPipeline(bucket.pipeline));
                    ctx.commands.commands.extend(bucket.commands());
                }
                ctx.commands.push(Command::EndRenderPass);
                Ok(())
            })),
        );
        if let Some((depth, optical)) = layer {
            add_layer_passes(
                graph,
                (depth, optical),
                &translucent,
                job.pipelines,
                cascade,
            );
        }
    }
    (textures, layers)
}

/// A depth pass over `texture`, cleared to the far plane (reverse-Z).
fn begin_depth(texture: Texture) -> Command {
    Command::BeginRenderPass(RenderPassDesc {
        colors: Vec::new(),
        depth: Some(DepthAttachment {
            resolve: None,
            texture,
            load: LoadOp::Clear(ClearValue::Depth(0.0)),
            store: StoreOp::Store,
        }),
        extent: None,
    })
}

/// `casters`' draws into `cascade`, each with its kind's pipeline (opaque, cut-out or, for a
/// layer's depth, the blended ones through the depth pipeline).
fn record_casters(
    out: &mut Vec<Command>,
    casters: &[ShadowDraw],
    pipelines: ShadowPipelines,
    cascade: u32,
) {
    let mut bound = None;
    for draw in casters {
        let pipeline = match (draw.kind(), draw.material) {
            (CasterKind::Cutout, m) => m.map_or(pipelines.cutout, |m| m.pipeline(pipelines.cutout)),
            (CasterKind::Opaque | CasterKind::Translucent, _) => pipelines.depth,
        };
        if bound != Some(pipeline) {
            out.push(Command::SetPipeline(pipeline));
            bound = Some(pipeline);
        }
        out.push(Command::PushConstants(draw.bytes(cascade)));
        out.push(Command::Draw {
            vertices: 0..draw.vertices,
            instances: 0..draw.instances,
        });
    }
}

/// A cascade's transmittance layer (M10 10.3): the blended casters' nearest depth, then their
/// optical depth summed by additive blending (cleared to none).
fn add_layer_passes(
    graph: &mut RenderGraph,
    (depth, optical): (GraphTexture, GraphTexture),
    translucent: &std::sync::Arc<Vec<ShadowDraw>>,
    pipelines: ShadowPipelines,
    cascade: u32,
) {
    let casters = translucent.clone();
    graph.add_pass_recorded(
        &format!("shadow layer depth {cascade}"),
        |p| p.uses(depth, Use::DepthWrite),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.push(begin_depth(ctx.texture(depth)));
            record_casters(&mut ctx.commands.commands, &casters, pipelines, cascade);
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
    let casters = translucent.clone();
    graph.add_pass_recorded(
        &format!("shadow layer {cascade}"),
        |p| p.uses(optical, Use::ColorWrite),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                colors: vec![ColorAttachment {
                    texture: ctx.texture(optical),
                    resolve: None,
                    load: LoadOp::Clear(ClearValue::Color([0.0; 4])),
                    store: StoreOp::Store,
                }],
                depth: None,
                extent: None,
            }));
            let mut bound = None;
            for draw in casters.iter() {
                let pipeline = draw
                    .material
                    .map_or(pipelines.optical, |m| m.pipeline(pipelines.optical));
                if bound != Some(pipeline) {
                    ctx.commands.push(Command::SetPipeline(pipeline));
                    bound = Some(pipeline);
                }
                ctx.commands
                    .push(Command::PushConstants(draw.bytes(cascade)));
                ctx.commands.push(Command::Draw {
                    vertices: 0..draw.vertices,
                    instances: 0..draw.instances,
                });
            }
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
}

/// World-space bounds of `boxes` (object AABB, world matrix) pairs, or a unit box when empty.
pub(crate) fn world_bounds(
    boxes: impl Iterator<Item = ((Vec3, Vec3), concordia_core::math::Mat4)>,
) -> (Vec3, Vec3) {
    or_unit(extents(boxes))
}

/// `extents`, or a unit box when they hold nothing.
pub(crate) fn or_unit((min, max): (Vec3, Vec3)) -> (Vec3, Vec3) {
    if min.x > max.x {
        (Vec3::splat(-1.0), Vec3::ONE)
    } else {
        (min, max)
    }
}

/// World-space bounds of `boxes`; the lowest corner is above the highest when there are none.
pub(crate) fn extents(
    boxes: impl Iterator<Item = ((Vec3, Vec3), concordia_core::math::Mat4)>,
) -> (Vec3, Vec3) {
    let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for ((lo, hi), world) in boxes {
        // Each axis reaches its least and most at one of its ends (Arvo, "Transforming
        // Axis-Aligned Bounding Boxes", Graphics Gems 1990).
        let at = world.w_axis.truncate();
        let (mut low, mut high) = (at, at);
        for (axis, lo, hi) in [
            (world.x_axis, lo.x, hi.x),
            (world.y_axis, lo.y, hi.y),
            (world.z_axis, lo.z, hi.z),
        ] {
            let (a, b) = (axis.truncate() * lo, axis.truncate() * hi);
            low += a.min(b);
            high += a.max(b);
        }
        min = min.min(low);
        max = max.max(high);
    }
    (min, max)
}
