//! Particle shadows (M10 10.3b, ADR-0221): casting sprites (`cast_shadows`; additive ones cast their
//! whole quad, M21 21.94) write
//! their coverage into the lights' transmittance layers as blended casters do, never into opaque
//! depth. Each casting draw's world sphere joins the layer planning, so a light gets a layer when
//! particles are in its range. The draws run after `sparx.sort` (they read this frame's
//! particles): CSM adds them per cascade over the layer's blended meshes (`sparx_shadow_vs`); VSM
//! bins them to the page pairs due this frame, dynamic pages when caching (`sparx_page_vs`). Their
//! state stays presentation-only (ADR-0015): nothing here is hashed or read back.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_assets::AssetRef;
use concordia_core::math::{Mat4, Vec3, Vec4};
use concordia_rhi::{
    BlendMode, Buffer, ColorAttachment, ColorWrites, Command, CompareOp, CullMode, DepthAttachment,
    DepthState, Device, GraphicsPipelineDesc, LoadOp, Pipeline, RenderPassDesc, SampleCount,
    StoreOp,
};
use concordia_shaders::{ShaderCompiler, Stage};
use concordia_sparx::Effect;
use concordia_sparx::engine::EffectInstance;
use concordia_sparx::format::RendererDesc;

use crate::RenderError;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::pipelines::DEPTH;
use crate::shadow_layer::OPTICAL;

/// The graph pass drawing particles into the VSM layer.
pub const VSM_PASS: &str = "vsm.particles";

/// Whether a sprite renderer casts: `cast_shadows` on (an additive sprite casts its whole quad,
/// M21 21.94).
pub(crate) fn casts(renderer: &RendererDesc) -> bool {
    matches!(
        renderer,
        RendererDesc::Sprite {
            cast_shadows: true,
            ..
        }
    )
}

/// An emitter's bounds placed in the world: what its casting particles can cover.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CasterBounds {
    /// The emitter's box (its own space).
    pub(crate) bounds: (Vec3, Vec3),
    /// The instance's world matrix.
    pub(crate) world: Mat4,
}

impl CasterBounds {
    /// The world sphere (centre, radius) holding the box.
    pub(crate) fn sphere(&self) -> Vec4 {
        crate::vsm::world_sphere(self.bounds, &self.world)
    }
}

/// The bounds of every effect instance's emitters with a casting sprite renderer, from the
/// extracted instances alone (before the simulation; a superset of what draws).
pub(crate) fn caster_bounds(
    effects: &[EffectInstance],
    decoded: &BTreeMap<AssetRef, Effect>,
) -> Vec<CasterBounds> {
    effects
        .iter()
        .filter_map(|i| decoded.get(&i.effect).map(|e| (i, e)))
        .flat_map(|(instance, effect)| {
            effect
                .emitters
                .values()
                .filter(|e| e.renderers.iter().any(casts))
                .map(|e| CasterBounds {
                    bounds: (
                        Vec3::from_array(e.bounds.min),
                        Vec3::from_array(e.bounds.max),
                    ),
                    world: instance.world,
                })
        })
        .collect()
}

/// One casting draw: an instance's slice drawn through a sprite renderer's row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ParticleCaster {
    /// The frame's sprite rows (bindless) and this draw's row.
    pub(crate) rows: u32,
    pub(crate) row: u32,
    /// The material's first row in the materials buffer.
    pub(crate) material: u32,
    /// The pool's counters (bindless): its slices' alive counts, whether seen or not.
    pub(crate) counters: u32,
    /// The instance's slice and the pool's slots per slice.
    pub(crate) slice: u32,
    pub(crate) capacity: u32,
    /// The emitter's world sphere.
    pub(crate) sphere: Vec4,
}

/// The push constants of a particle shadow draw (`SparxShadowPush`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SparxShadowPush {
    /// The frame block.
    pub frame: u32,
    /// The materials buffer.
    pub materials: u32,
    /// The material's first row.
    pub material: u32,
    /// The frame's sprite rows.
    pub rows: u32,
    /// This draw's row.
    pub row: u32,
    /// The cascade (CSM).
    pub cascade: u32,
    /// The page pairs (VSM).
    pub pairs: u32,
    /// Each draw's first pair (VSM).
    pub bases: u32,
    /// This draw's index in the binning (VSM).
    pub draw: u32,
    /// The pool's counters.
    pub counters: u32,
    /// The word of the slice's alive count in them.
    pub alive: u32,
    /// The slice.
    pub slice: u32,
}

concordia_shaders::shader_struct!(SparxShadowPush {
    frame,
    materials,
    material,
    rows,
    row,
    cascade,
    pairs,
    bases,
    draw,
    counters,
    alive,
    slice
});

impl SparxShadowPush {
    /// The push constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        [
            self.frame,
            self.materials,
            self.material,
            self.rows,
            self.row,
            self.cascade,
            self.pairs,
            self.bases,
            self.draw,
            self.counters,
            self.alive,
            self.slice,
        ]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
    }

    /// A caster's push for `cascade` with the frame's `(frame, materials)` blocks.
    pub(crate) fn of(c: &ParticleCaster, (frame, materials): (u32, u32), cascade: u32) -> Self {
        Self {
            frame,
            materials,
            material: c.material,
            rows: c.rows,
            row: c.row,
            cascade,
            counters: c.counters,
            alive: c.slice * super::pool::COUNTER_WORDS + super::pool::counter::ALIVE as u32,
            slice: c.slice,
            ..Self::default()
        }
    }
}

/// The particle shadow pipelines: a cascade layer's depth and optical depth, and VSM pages.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShadowPipelines {
    pub(crate) depth: Pipeline,
    pub(crate) optical: Pipeline,
    pub(crate) page: Pipeline,
}

impl ShadowPipelines {
    /// Compiles them (`sparx_draw.slang`).
    pub(crate) fn create(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        let stage = |entry, stage| {
            crate::pipelines::compile(device, compiler, "sparx_draw.slang", entry, stage)
                .map(|m| m.source())
        };
        let pipeline = |vertex, fragment, (colors, depth, blend), label: &str| {
            device.create_graphics_pipeline(&GraphicsPipelineDesc {
                vertex,
                fragment: Some(fragment),
                color_formats: colors,
                depth,
                samples: SampleCount::X1,
                cull: CullMode::None,
                blend,
                color_writes: ColorWrites::ALL,
                label: label.into(),
            })
        };
        let cascade_vs = stage("sparx_shadow_vs", Stage::Vertex)?;
        let nearest = DepthState {
            format: DEPTH,
            compare: CompareOp::GreaterEqual,
            write: true,
        };
        Ok(Self {
            depth: pipeline(
                cascade_vs.clone(),
                stage("sparx_shadow_cover_fs", Stage::Fragment)?,
                (Vec::new(), Some(nearest), BlendMode::Opaque),
                "sparx shadow layer depth",
            )?,
            optical: pipeline(
                cascade_vs,
                stage("sparx_shadow_optical_fs", Stage::Fragment)?,
                (vec![OPTICAL], None, BlendMode::Additive),
                "sparx shadow layer",
            )?,
            page: pipeline(
                stage("sparx_page_vs", Stage::Vertex)?,
                stage("sparx_page_fs", Stage::Fragment)?,
                (Vec::new(), None, BlendMode::Opaque),
                "sparx shadow pages",
            )?,
        })
    }
}

/// The frame's particle casters as CSM draws them: their pushes per cascade.
#[derive(Debug, Clone)]
pub(crate) struct CascadeCasters {
    pub(crate) casters: Vec<ParticleCaster>,
    pub(crate) pipelines: ShadowPipelines,
    /// The frame block's and the materials buffer's bindless indices.
    pub(crate) tables: (u32, u32),
}

impl CascadeCasters {
    /// The draws into `cascade` with `pipeline`: six vertices per slot of each slice (those past
    /// its alive count collapse), since the simulation's arguments leave out unseen instances.
    fn draws(&self, pipeline: Pipeline, cascade: u32) -> Vec<Command> {
        let mut out = vec![Command::SetPipeline(pipeline)];
        for c in &self.casters {
            out.push(Command::PushConstants(
                SparxShadowPush::of(c, self.tables, cascade).bytes(),
            ));
            out.push(Command::Draw {
                vertices: 0..c.capacity.saturating_mul(6),
                instances: 0..1,
            });
        }
        out
    }
}

/// Per cascade with a layer (`layers`: its depth and optical textures), the particles added over
/// the blended meshes: `shadow particles depth n` keeps the nearest, `shadow particles n` adds
/// their optical depth (both load what the layer passes drew).
pub(crate) fn add_cascade_passes(
    graph: &mut RenderGraph,
    layers: &[(GraphTexture, GraphTexture)],
    casters: CascadeCasters,
) {
    if casters.casters.is_empty() {
        return;
    }
    let casters = Arc::new(casters);
    for (cascade, &(depth, optical)) in layers.iter().enumerate() {
        let cascade = cascade as u32;
        let c = casters.clone();
        graph.add_pass_recorded(
            &format!("shadow particles depth {cascade}"),
            |p| p.uses(depth, Use::DepthWrite),
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                    colors: Vec::new(),
                    depth: Some(DepthAttachment {
                        resolve: None,
                        texture: ctx.texture(depth),
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    }),
                    extent: None,
                }));
                ctx.commands
                    .commands
                    .extend(c.draws(c.pipelines.depth, cascade));
                ctx.commands.push(Command::EndRenderPass);
                Ok(())
            })),
        );
        let c = casters.clone();
        graph.add_pass_recorded(
            &format!("shadow particles {cascade}"),
            |p| p.uses(optical, Use::ColorWrite),
            Some(Box::new(move |ctx: &mut PassContext<'_>| {
                ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                    colors: vec![ColorAttachment {
                        texture: ctx.texture(optical),
                        resolve: None,
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    }],
                    depth: None,
                    extent: None,
                }));
                ctx.commands
                    .commands
                    .extend(c.draws(c.pipelines.optical, cascade));
                ctx.commands.push(Command::EndRenderPass);
                Ok(())
            })),
        );
    }
}

/// The frame's particle casters as VSM draws them: their binning to the pages due this frame
/// (one unit per caster and view in range) and one draw per caster over its pairs.
pub(crate) struct PageCasters {
    pub(crate) bins: crate::vsm::UnitBins,
    pub(crate) pipeline: Pipeline,
    /// Per caster: its push constants.
    pub(crate) pushes: Vec<Vec<u8>>,
    /// The pool and layer buffers the draws write (barriered for `forward` and later frames).
    pub(crate) written: Vec<Buffer>,
}

impl PageCasters {
    /// The units of `casters` in the views `views(sphere)` gives each (sun levels, then local
    /// maps' mips), in caster order, drawn into dynamic pages when `dynamic`; and each caster's
    /// span of six vertices per slot.
    pub(crate) fn units(
        casters: &[ParticleCaster],
        views: impl Fn(Vec4) -> Vec<crate::vsm::ViewRun>,
        dynamic: bool,
    ) -> (Vec<crate::vsm::Unit>, Vec<crate::vsm::DrawSpan>) {
        let mut units = Vec::new();
        let mut spans = Vec::with_capacity(casters.len());
        for (d, c) in casters.iter().enumerate() {
            let first = units.len() as u32;
            units.extend(views(c.sphere).into_iter().map(|views| crate::vsm::Unit {
                sphere: c.sphere,
                draw: d as u32,
                views,
                instance: c.slice,
                dynamic,
            }));
            spans.push(crate::vsm::DrawSpan {
                first,
                units: units.len() as u32 - first,
                vertices: c.capacity.saturating_mul(6),
            });
        }
        (units, spans)
    }

    /// Each caster's push over the binning's pairs.
    pub(crate) fn pushes(
        device: &dyn Device,
        casters: &[ParticleCaster],
        bins: &crate::vsm::UnitBins,
        tables: (u32, u32),
    ) -> Result<Vec<Vec<u8>>, RenderError> {
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let (pairs, bases) = (index(bins.pairs)?, index(bins.bases)?);
        Ok(casters
            .iter()
            .enumerate()
            .map(|(d, c)| {
                SparxShadowPush {
                    pairs,
                    bases,
                    draw: d as u32,
                    ..SparxShadowPush::of(c, tables, 0)
                }
                .bytes()
            })
            .collect())
    }
}

/// `vsm.particles`: the casters' binning, then a 128 × 128 attachment-less pass of their pairs.
pub(crate) fn add_page_pass(graph: &mut RenderGraph, casters: PageCasters) {
    let side = NonZeroU32::new(crate::vsm::PAGE_TEXELS).unwrap_or(NonZeroU32::MIN);
    graph.add_pass_recorded(
        VSM_PASS,
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands
                .commands
                .extend(casters.bins.commands().iter().cloned());
            ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                colors: Vec::new(),
                depth: None,
                extent: Some([side, side]),
            }));
            ctx.commands.push(Command::SetPipeline(casters.pipeline));
            for (d, push) in casters.pushes.iter().enumerate() {
                ctx.commands.push(Command::PushConstants(push.clone()));
                ctx.commands.push(Command::DrawIndirect {
                    args: casters.bins.args,
                    offset: d as u64 * concordia_rhi::DRAW_INDIRECT_BYTES,
                });
            }
            ctx.commands.push(Command::EndRenderPass);
            ctx.commands
                .push(crate::vsm::pool_written(&casters.written));
            Ok(())
        })),
    );
}

/// A frame's particle shadow draws, by the technique the frame shadows with.
pub(crate) enum ParticleShadows {
    /// Over the cascades' layers.
    Cascades(CascadeCasters),
    /// Into the VSM layer's pages.
    Pages(PageCasters),
}

impl ParticleShadows {
    /// Adds the passes; `layers` are the cascades' layer textures (CSM).
    pub(crate) fn add_passes(
        self,
        graph: &mut RenderGraph,
        layers: &[(GraphTexture, GraphTexture)],
    ) {
        match self {
            Self::Cascades(c) => add_cascade_passes(graph, layers, c),
            Self::Pages(p) => add_page_pass(graph, p),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_sparx::format::Blend;

    fn sprite(blend: Blend, cast_shadows: bool) -> RendererDesc {
        RendererDesc::Sprite {
            material: "builtin:material/default".into(),
            blend,
            lighting: concordia_sparx::format::Lighting::Unlit,
            facing: concordia_sparx::format::Facing::Camera,
            sort: concordia_sparx::format::SortMode::None,
            size_attr: "size".into(),
            color_attr: "color".into(),
            flipbook: None,
            soft_fade: None,
            cast_shadows,
            pivot: concordia_sparx::format::CENTRE,
            sort_order: 0,
            param_attr: concordia_sparx::format::PARAM_ATTR.into(),
        }
    }

    #[test]
    fn only_casting_sprites_cast() {
        assert!(casts(&sprite(Blend::PremultipliedAlpha, true)));
        assert!(casts(&sprite(Blend::AlphaClip, true)));
        assert!(!casts(&sprite(Blend::PremultipliedAlpha, false)));
        assert!(casts(&sprite(Blend::Additive, true)));
        assert!(!casts(&sprite(Blend::Additive, false)));
    }

    #[test]
    fn units_cover_each_casters_views_with_six_vertices_a_slot() {
        let caster = |slice, capacity, x: f32| ParticleCaster {
            rows: 1,
            row: 0,
            material: 0,
            counters: 2,
            slice,
            capacity,
            sphere: Vec4::new(x, 0.0, 0.0, 1.0),
        };
        let casters = [caster(3, 10, 0.0), caster(0, 4, 5.0)];
        let (units, spans) = PageCasters::units(
            &casters,
            |s| {
                let run = |first, count| crate::vsm::ViewRun { first, count };
                match s.x > 1.0 {
                    true => vec![run(7, 1)],
                    false => vec![run(0, 2), run(7, 7)],
                }
            },
            true,
        );
        assert_eq!(units.len(), 3);
        assert_eq!(
            (
                units[2].draw,
                units[2].views.first,
                units[2].instance,
                units[2].dynamic
            ),
            (1, 7, 0, true)
        );
        assert_eq!(
            spans,
            [
                crate::vsm::DrawSpan {
                    first: 0,
                    units: 2,
                    vertices: 60
                },
                crate::vsm::DrawSpan {
                    first: 2,
                    units: 1,
                    vertices: 24
                }
            ]
        );
    }
}
