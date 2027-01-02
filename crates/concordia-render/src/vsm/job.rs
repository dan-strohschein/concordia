//! One frame's virtual-shadow-map work as the renderer plans it: the clipmap, the parameter and
//! depth-view blocks, the page buffers, and the graph passes that run them after the prepass.

use std::sync::Arc;

use concordia_core::math::{IVec2, Mat4, Vec3, Vec4};
use concordia_rhi::{Buffer, Device};

use super::cache::{CacheKey, CacheReset};
use super::clipmap::{Clipmap, stable_depth_range};
use super::frame::{Footprint, ParamsIn, depth_views, params_rows};
use super::gpu::{PageStore, PageWork, StoreReset, VsmPipelines, VsmPool, WorkShape, view_rows};
use super::ledger::{CasterInput, CasterLedger};
use super::pool::PoolLayout;
use super::settings::VsmSettings;
use super::views::ViewTables;
use crate::RenderError;
use crate::gpu::Uploads;
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};

/// What a frame's VSM work is planned from.
pub(crate) struct JobIn<'a> {
    pub(crate) settings: &'a VsmSettings,
    /// The sun's travel direction.
    pub(crate) light_dir: Vec3,
    /// The camera's position and (unjittered) view-projection.
    pub(crate) eye: Vec3,
    pub(crate) camera: Mat4,
    pub(crate) footprint: Footprint,
    pub(crate) pcf_radius: u32,
    /// Every caster's world bounds (min, max).
    pub(crate) casters: (Vec3, Vec3),
    /// The view the frame is for (each keeps its own page table, M10 10.6).
    pub(crate) view: u64,
    /// Every shadow caster this frame, by key (the ledger compares them with last frame's).
    pub(crate) states: Vec<(crate::visibility::VisKey, CasterInput)>,
    /// Each of `states`' draw.
    pub(crate) items: Vec<u32>,
    /// Shadowed spot and point lights in view: entity, light, importance (4.7c).
    pub(crate) locals: Vec<(concordia_core::id::EntityId, super::local::SlotLight, f32)>,
    /// Whether the sun casts (else only local lights mark pages).
    pub(crate) sun: bool,
    /// The sun's angular radius (4.7d) and the soft shadows' noise frame (0: a fixed pattern).
    pub(crate) soft: (f32, u32),
    /// The blended casters' world spheres (M10 10.3: lights reaching one get a transmittance layer).
    pub(crate) blended: Vec<Vec4>,
    /// Casting particles' world spheres (M10 10.3b): drawn every frame, so their pages are
    /// dynamic while caching.
    pub(crate) particles: Vec<Vec4>,
}

/// What virtual shadow maps keep between frames: the pool and its owners, the depth range, the
/// casters' ledger and each view's table, cache key, origins and local slots (M10 10.6).
#[derive(Default)]
pub(crate) struct VsmResources {
    pub(crate) pool: VsmPool,
    /// Physical page → its view slot and table entry + 1 (shared by the views).
    owners: PageStore,
    pub(crate) depth_range: Option<(f32, f32)>,
    views: ViewTables,
    ledger: CasterLedger<crate::visibility::VisKey>,
    /// The transmittance layer's chunks, while a blended caster casts (M10 10.3).
    layer: super::layer::LayerPool,
}

impl VsmResources {
    /// Frees the GPU buffers.
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        self.pool.destroy(device);
        self.owners.destroy(device);
        self.views.clear(device);
        self.layer.destroy(device);
    }

    /// Forgets the depth range (its settings changed).
    pub(crate) fn forget_depth_range(&mut self) {
        self.depth_range = None;
    }

    /// Clears every view's kept pages at its next frame for `why`.
    pub(crate) fn reset(&mut self, why: CacheReset) {
        self.views.reset_all(why);
    }

    /// Why the last drawn view's kept pages were last cleared.
    pub(crate) fn last_reset(&self) -> Option<CacheReset> {
        self.views.last_reset()
    }

    /// Views holding a page table.
    pub(crate) fn view_tables(&self) -> usize {
        self.views.len()
    }
}

/// One frame's VSM work.
#[derive(Debug, Clone)]
pub(crate) struct VsmJob {
    pub(crate) clipmap: Clipmap,
    pub(crate) work: PageWork,
    /// Bindless index of the parameter block.
    pub(crate) params: u32,
    /// Bindless index of the depth views (the camera, then each level).
    pub(crate) views: u32,
    /// The pool's buffers.
    pub(crate) pool: Vec<Buffer>,
    /// What is cleared before this frame (the view's cache was reset): the view's table and
    /// pages, or every owner too.
    pub(crate) store_reset: Option<StoreReset>,
    /// Bindless index and count of the spheres whose pages are stale.
    pub(crate) stale: (u32, u32),
    /// Bindless index and count of the dynamic casters' spheres.
    pub(crate) movers: (u32, u32),
    /// The dynamic casters' draws (the renderer draws them into dynamic pages).
    pub(crate) dynamic: Vec<u32>,
    /// `Static`-hinted casters that moved this frame.
    pub(crate) static_hint_moved: Vec<crate::visibility::VisKey>,
    /// Table ranges (first entry, count) released at the frame's start: local lights that changed
    /// or left their slot (4.7c).
    pub(crate) releases: Vec<(u32, u32)>,
    /// Each slot's light (4.7c; its rows carry the slot).
    pub(crate) local_lights: Vec<Option<concordia_core::id::EntityId>>,
    /// Each slot's light as its maps were made.
    pub(crate) local_slots: Vec<Option<super::local::SlotLight>>,
    /// Shadowed local lights beyond the slots.
    pub(crate) local_dropped: usize,
    /// Which lights have a transmittance layer (M10 10.3).
    pub(crate) layers: crate::shadow_layer::LayerPlan,
    /// The layer's chunks and their clearing, while a blended caster casts.
    pub(crate) layer: Option<super::layer::LayerJob>,
}

impl VsmJob {
    /// Plans the frame: fits the clipmap (keeping `depth_range` while the casters fit in it),
    /// ensures the pool, uploads the blocks and allocates the page buffers (kept in `keep`).
    pub(crate) fn prepare(
        device: &dyn Device,
        up: &mut Uploads,
        pipelines: VsmPipelines,
        input: &mut JobIn<'_>,
        res: &mut VsmResources,
        keep: &mut Vec<Buffer>,
    ) -> Result<Self, RenderError> {
        let s = input.settings;
        let layout = PoolLayout::new(s.pool_pages)
            .map_err(|e| RenderError::InvalidSettings(format!("[render.vsm] {e}")))?;
        let light_view = crate::shadow::light_rotation(input.light_dir);
        let range = stable_depth_range(light_z_range(&light_view, input.casters), res.depth_range);
        res.depth_range = Some(range);
        let clipmap = Clipmap::fit(input.light_dir, input.eye, s.levels, range);
        let (owners, fresh_owners) = res.owners.ensure(
            device,
            (s.pool_pages, u32::from(s.views)),
            "vsm page owners",
        )?;
        if fresh_owners {
            res.views.clear(device); // every table's pages are gone
        }
        let picked = res.views.select(input.view, usize::from(s.views));
        let view = res.views.slot(picked.slot);
        let local = view.locals.update(s.max_local_lights, &input.locals);
        let map_entries = super::local::FACES * super::local::MAP_ENTRIES;
        let sun_entries = u32::from(s.levels) * super::PAGES_PER_SIDE * super::PAGES_PER_SIDE;
        let local_entries = local.slots.len() as u32 * map_entries;
        let (table, fresh) =
            view.table
                .ensure(device, (sun_entries + local_entries, 0), "vsm table")?;
        if fresh && !picked.took {
            view.cache.reset(CacheReset::First);
        }
        let key = CacheKey {
            view: input.view,
            light_dir: input.light_dir,
            levels: s.levels,
            pool_pages: s.pool_pages,
            depth: range,
        };
        let reset = view.cache.begin(key, s.cache);
        let mut verdict = res.ledger.update(std::mem::take(&mut input.states));
        if !s.cache {
            // Uncached, every caster draws into the static pages (4.7a's frame, the oracle).
            verdict.dynamic.clear();
            verdict.dynamic_at.clear();
            verdict.dynamic_spheres.clear();
        } else {
            verdict.dynamic_spheres.extend_from_slice(&input.particles);
        }
        let origins: Vec<IVec2> = clipmap.levels.iter().map(|l| l.origin_page()).collect();
        let previous = match (reset, view.origins.len() == origins.len()) {
            (None, true) => std::mem::replace(&mut view.origins, origins.clone()),
            _ => {
                view.origins.clone_from(&origins);
                origins
            }
        };
        let stale = stale_for(&mut res.views, picked.slot, reset.is_some(), &verdict.stale);
        let stale_count = stale.len() as u32;
        let stale_buf = sphere_rows(device, up, &stale, "vsm stale spheres")?;
        let movers = &verdict.dynamic_spheres;
        let movers_buf = sphere_rows(device, up, movers, "vsm dynamic spheres")?;
        keep.extend([stale_buf, movers_buf]);
        let store_reset = reset.map(|_| match fresh_owners {
            true => StoreReset::All,
            false => StoreReset::View,
        });
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let view_rows = view_rows_buffer(device, up, &res.views)?;
        keep.push(view_rows);
        let chunks = res.pool.ensure(device, layout)?;
        let indices: Vec<u32> = chunks.iter().map(|(_, i)| *i).collect();
        let pool: Vec<Buffer> = chunks.iter().map(|(b, _)| *b).collect();
        let work = PageWork::prepare(
            device,
            up,
            pipelines,
            WorkShape {
                store: (table, owners),
                view: (picked.slot as u32, index(view_rows)?),
                levels: u32::from(s.levels),
                local_entries,
                pool: s.pool_pages,
                keep_frames: u32::from(s.keep_frames),
            },
            keep,
        )?;
        let layers = crate::shadow_layer::LayerPlan::new(input.sun, &input.blended, &local.slots);
        // One layer keyed by physical page, as the pool is: every view's pages carry theirs (M10
        // 10.6). It stays while any blended caster casts, whichever view is drawn, so a view
        // whose lights have none doesn't free another view's kept layer pages.
        let layer = match !input.blended.is_empty() {
            true => {
                let fresh = res.layer.ensure(device, layout)?;
                Some(super::layer::LayerJob::prepare(
                    device,
                    up,
                    fresh,
                    (pipelines.zero, layout),
                    keep,
                )?)
            }
            false => {
                res.layer.destroy(device);
                None
            }
        };
        let rows = super::local::local_rows(
            &local.slots,
            2 + u32::from(s.levels),
            sun_entries,
            &layers.locals,
        );
        let locals = up.buffer(device, &rows, "vsm locals")?;
        keep.push(locals);
        let params = params_rows(&ParamsIn {
            settings: s,
            clipmap: &clipmap,
            eye: input.eye,
            footprint: input.footprint,
            pcf_radius: input.pcf_radius,
            chunks: &indices,
            inv_view_proj: input.camera.inverse(),
            previous: &previous,
            tables: [index(work.table)?, index(work.dynamic)?, index(locals)?],
            sun: input.sun,
            soft: (u32::from(s.soft_samples), input.soft.0, input.soft.1),
        });
        let params = up.buffer(device, &params, "vsm params")?;
        let local_views = super::local::local_views(&local.slots);
        let views = up.buffer(
            device,
            &depth_views(&input.camera, &clipmap, &local_views),
            "depth views",
        )?;
        keep.extend([params, views]);
        Ok(Self {
            clipmap,
            work,
            params: index(params)?,
            views: index(views)?,
            pool,
            store_reset,
            stale: (index(stale_buf)?, stale_count),
            movers: (index(movers_buf)?, verdict.dynamic_spheres.len() as u32),
            dynamic: verdict
                .dynamic_at
                .iter()
                .map(|i| input.items[*i as usize])
                .collect(),
            static_hint_moved: verdict.static_hint_moved,
            releases: local
                .released
                .iter()
                .map(|k| (sun_entries + k * map_entries, map_entries))
                .collect(),
            local_lights: local.entities,
            local_slots: local.slots.clone(),
            local_dropped: local.dropped,
            layers,
            layer,
        })
    }
}

impl VsmJob {
    /// What binning this view's casters reads.
    pub(crate) fn bin_blocks(
        &self,
        device: &dyn Device,
    ) -> Result<super::bin::BinBlocks, RenderError> {
        Ok(super::bin::BinBlocks {
            params: self.params,
            views: self.views,
            table: device.buffer_index(self.work.table)?.0,
            due: device.buffer_index(self.work.due)?.0,
        })
    }
}

/// View `slot`'s stale spheres this frame: those queued while other views drew and this frame's
/// `now` (none after a `reset`: its table starts empty); `now` is queued for the other views.
fn stale_for(views: &mut ViewTables, slot: usize, reset: bool, now: &[Vec4]) -> Vec<Vec4> {
    let mut stale = views.slot(slot).take_pending();
    stale.extend_from_slice(now);
    views.queue_stale(slot, now);
    if reset {
        stale.clear();
    }
    stale
}

/// World spheres as `float4` rows, with a zero row after (never empty).
fn sphere_rows(
    device: &dyn Device,
    up: &mut Uploads,
    spheres: &[Vec4],
    label: &str,
) -> Result<Buffer, RenderError> {
    Ok(
        up.buffer_filled(device, (spheres.len() + 1) * 16, label, &mut |rows| {
            concordia_core::wide::set(rows.as_chunks_mut().0, |i| {
                let sphere = spheres.get(i).copied().unwrap_or(Vec4::ZERO);
                crate::frame::le_row(sphere.to_array().map(f32::to_bits))
            });
        })?,
    )
}

/// The view rows (each slot's table and idle frames) uploaded for the eviction kernels.
fn view_rows_buffer(
    device: &dyn Device,
    up: &mut Uploads,
    views: &ViewTables,
) -> Result<Buffer, RenderError> {
    let rows = views
        .rows()
        .into_iter()
        .map(|(table, idle)| {
            let table = table.map(|t| device.buffer_index(t)).transpose()?;
            Ok((table.map_or(0, |i| i.0), idle))
        })
        .collect::<Result<Vec<_>, RenderError>>()?;
    Ok(up.buffer(device, &view_rows(&rows), "vsm view rows")?)
}

/// The light-space z range (far, near) of the box `bounds`.
fn light_z_range(light_view: &Mat4, (lo, hi): (Vec3, Vec3)) -> (f32, f32) {
    (0..8).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), i| {
        let p = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let z = light_view.transform_point3(p).z;
        (a.min(z), b.max(z))
    })
}

/// `vsm.age`, `vsm.mark` (from each of the camera's single-sample `depths`, `size` pixels: the
/// opaque prepass and the translucent surfaces', M9 9.8a1), `vsm.allocate` and `vsm.clear`, in
/// that order after the prepass.
pub(crate) fn add_page_passes(
    graph: &mut RenderGraph,
    job: &VsmJob,
    (depths, size): (Vec<GraphTexture>, [u32; 2]),
    device: Arc<dyn Device>,
) {
    let begin = job.work.begin(job.store_reset, job.params, &job.releases);
    graph.add_pass_recorded(
        "vsm.age",
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(begin.iter().cloned());
            Ok(())
        })),
    );
    let invalidate = job.work.invalidate(job.stale, (job.params, job.views));
    graph.add_pass_recorded(
        "vsm.invalidate",
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(invalidate.iter().cloned());
            Ok(())
        })),
    );
    let mark = job.work.clone();
    let (params, views) = (job.params, job.views);
    let read = depths.clone();
    graph.add_pass_recorded(
        "vsm.mark",
        |p| {
            for depth in &read {
                p.uses(*depth, Use::SampledRead);
            }
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            for depth in &depths {
                let depth = device.texture_index(ctx.texture(*depth))?.0;
                ctx.commands
                    .commands
                    .extend(mark.mark((depth, size), (params, views)));
            }
            Ok(())
        })),
    );
    let allocate = job.work.allocate(job.movers, (job.params, job.views));
    graph.add_pass_recorded(
        "vsm.allocate",
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(allocate.iter().cloned());
            Ok(())
        })),
    );
    let mut clear = job.work.clear(job.params, &job.pool);
    if let Some(layer) = &job.layer {
        // A fresh layer is zeroed first; the pages to draw are cleared to no blended caster.
        clear.splice(0..0, layer.zero.iter().cloned());
        clear.extend(job.work.layer_clear(layer.list, &layer.buffers));
    }
    graph.add_pass_recorded(
        "vsm.clear",
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(clear.iter().cloned());
            Ok(())
        })),
    );
}

/// What draws a frame's VSM casters, one page per pair (M4 4.7a2): the levels' meshlet job (its
/// cull runs as `vsm.cull`), then per layer (static, dynamic; 4.7b) the binning of its casters
/// (`vsm.bin`) and each draw's push constants and arguments (`vsm.render`); the composite copies
/// static pages into dynamic ones between the two.
pub(crate) struct CasterDraws {
    pub(crate) cull: Option<crate::meshlet_pass::MeshletJob>,
    /// The page pipelines (M1 casters by kind, meshlets).
    pub(crate) pipelines: crate::pipelines::VsmCasters,
    /// Static casters into pages to redraw, then dynamic casters into dynamic (or polluted) pages.
    pub(crate) layers: [CasterLayer; 2],
    /// The composite's dispatch (static → dynamic copies).
    pub(crate) composite: Vec<concordia_rhi::Command>,
    /// The pool, written here and read by `forward`.
    pub(crate) pool: Vec<Buffer>,
    /// Slots in the levels' meshlet plan (their cull codes are read back).
    pub(crate) entries: u32,
}

/// One class of casters' binning and draws.
#[derive(Default)]
pub(crate) struct CasterLayer {
    pub(crate) meshlet_bins: Option<super::bin::MeshletBins>,
    pub(crate) unit_bins: Option<super::bin::UnitBins>,
    /// Per M1 caster draw: its push constants (`VsmPagePush`), how it is drawn (M10 10.3) and the
    /// pipeline running its shader graph, if any (ADR-0386).
    pub(crate) m1: Vec<(
        Vec<u8>,
        crate::shadow_layer::CasterKind,
        Option<concordia_rhi::Pipeline>,
    )>,
    /// The meshlet pairs' push constants (`MeshletPagePush`).
    pub(crate) meshlet_push: Vec<u8>,
}

impl CasterLayer {
    /// The binning's dispatches.
    fn bin(&self) -> impl Iterator<Item = &concordia_rhi::Command> {
        let meshlets = self.meshlet_bins.iter().flat_map(|b| b.commands());
        meshlets.chain(self.unit_bins.iter().flat_map(|b| b.commands()))
    }

    /// The layer's page draws, inside a 128 × 128 attachment-less pass: each M1 draw with its
    /// kind's pipeline (opaque, cut-out, or blended into the transmittance layer).
    fn draw(&self, pipelines: crate::pipelines::VsmCasters) -> Vec<concordia_rhi::Command> {
        use crate::shadow_layer::CasterKind;
        use concordia_rhi::Command;
        let mut out = Vec::new();
        if let Some(units) = &self.unit_bins {
            let mut bound = None;
            for (d, (push, kind, shaped)) in self.m1.iter().enumerate() {
                let pipeline = match kind {
                    CasterKind::Opaque => pipelines.m1,
                    CasterKind::Cutout => shaped.unwrap_or(pipelines.cutout),
                    CasterKind::Translucent => shaped.unwrap_or(pipelines.translucent),
                };
                if bound != Some(pipeline) {
                    out.push(Command::SetPipeline(pipeline));
                    bound = Some(pipeline);
                }
                out.push(Command::PushConstants(push.clone()));
                out.push(Command::DrawIndirect {
                    args: units.args,
                    offset: d as u64 * concordia_rhi::DRAW_INDIRECT_BYTES,
                });
            }
        }
        if let Some(m) = &self.meshlet_bins {
            out.push(Command::SetPipeline(pipelines.meshlets));
            out.push(Command::PushConstants(self.meshlet_push.clone()));
            out.push(Command::DrawIndirect {
                args: m.args,
                offset: 0,
            });
        }
        out
    }

    /// The pair totals' buffers (for the stats).
    pub(crate) fn totals(&self) -> impl Iterator<Item = Buffer> + '_ {
        let meshlets = self.meshlet_bins.iter().map(|b| b.totals);
        meshlets.chain(self.unit_bins.iter().map(|b| b.totals))
    }
}

/// `vsm.cull` (compute route), `vsm.bin` (both layers) and `vsm.render`: a 128 × 128
/// attachment-less pass of the static layer, the composite, then a pass of the dynamic layer.
pub(crate) fn add_render_pass(graph: &mut RenderGraph, draws: CasterDraws) {
    use concordia_rhi::{Command, RenderPassDesc};
    if let Some(job) = &draws.cull {
        job.add_named_pass(graph, "vsm.cull");
    }
    let bin: Vec<Command> = draws
        .layers
        .iter()
        .flat_map(CasterLayer::bin)
        .cloned()
        .collect();
    graph.add_pass_recorded(
        "vsm.bin",
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(bin.iter().cloned());
            Ok(())
        })),
    );
    let side =
        std::num::NonZeroU32::new(super::table::PAGE_TEXELS).unwrap_or(std::num::NonZeroU32::MIN);
    let pass = move || {
        Command::BeginRenderPass(RenderPassDesc {
            colors: Vec::new(),
            depth: None,
            extent: Some([side, side]),
        })
    };
    graph.add_pass_recorded(
        "vsm.render",
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            let [statics, dynamics] = &draws.layers;
            ctx.commands.push(pass());
            ctx.commands.commands.extend(statics.draw(draws.pipelines));
            ctx.commands.push(Command::EndRenderPass);
            ctx.commands.push(pool_written(&draws.pool));
            ctx.commands
                .commands
                .extend(draws.composite.iter().cloned());
            ctx.commands.push(pass());
            ctx.commands.commands.extend(dynamics.draw(draws.pipelines));
            ctx.commands.push(Command::EndRenderPass);
            ctx.commands.push(pool_written(&draws.pool));
            Ok(())
        })),
    );
}

/// Fragment writes of the pool before the composite's and `forward`'s reads and the next draws.
pub(crate) fn pool_written(pool: &[Buffer]) -> concordia_rhi::Command {
    use concordia_rhi::{Access, AccessFlags, BufferBarrier, Layout, Stages};
    let access = |stages, access| Access {
        stages,
        access,
        layout: Layout::General,
    };
    concordia_rhi::Command::Barrier {
        buffers: pool
            .iter()
            .map(|&buffer| BufferBarrier {
                buffer,
                before: access(Stages::FRAGMENT, AccessFlags::SHADER_WRITE),
                after: access(
                    Stages::FRAGMENT | Stages::COMPUTE,
                    AccessFlags::SHADER_READ | AccessFlags::SHADER_WRITE,
                ),
            })
            .collect(),
        textures: Vec::new(),
    }
}
