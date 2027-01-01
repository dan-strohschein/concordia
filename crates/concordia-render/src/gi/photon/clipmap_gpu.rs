//! The global distance field on the GPU (M9 9.2b): `concordia-photon`'s clipmap model with one 3D
//! `R32Float` texture per level, addressed toroidally (world voxel mod the resolution, so a repeat
//! sampler wraps it), and a compute pass that rebuilds each dirty brick as the minimum over the
//! instances whose bounds reach it, sampling their fields from the distance-field atlas (9.1b).
//! `shaders/clipmap.slang` holds the pass and the sampling.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use concordia_bvh::{GpuBvh, Tree};
use concordia_core::math::{IVec3, Mat4, Vec3};
use concordia_photon::clipmap::{Clipmap, ClipmapSettings};
use concordia_rhi::{
    Command, CommandList, Device, Format, Pipeline, Texture, TextureDesc, TextureDimension,
    TextureUsage, transfer,
};
use concordia_sdf::MeshSdf;
use concordia_shaders::ShaderCompiler;

use super::card_tables::corner;
use crate::RenderError;
use crate::frame::row_bytes;
use crate::gi::Slot;
use crate::pipelines::compute_pipeline;

/// Threads per group of the composition pass.
const GROUP: u32 = 64;
/// How much dearer than when built the far field's hierarchy gets before it is built again.
const FAR_TREE_WEAR: f32 = 1.3;
/// Rows per instance in the instance buffer.
const INSTANCE_ROWS: usize = 11;

/// One instance to compose: its field, where its records start in the atlas, and its placement.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ClipInstance<'a> {
    pub field: &'a MeshSdf,
    pub first_record: u32,
    pub world: Mat4,
}

/// A level's texture and its bindless index (sampled and storage share it).
struct LevelTexture {
    texture: Texture,
    index: u32,
}

/// The clipmap on the GPU.
pub(crate) struct GpuClipmap {
    model: Clipmap,
    res: u32,
    brick: u32,
    levels: Vec<LevelTexture>,
    params: Slot,
    instances: Slot,
    bricks: Slot,
    /// The far field's instance rows (M9 9.8b2) and hierarchy.
    far: Slot,
    far_count: u32,
    /// The far field's hierarchy last frame, and its cost when it was built.
    far_tree: Option<(Tree, f32)>,
    compose: Pipeline,
}

impl GpuClipmap {
    /// A clipmap with `settings` and its level textures and pipeline.
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        settings: ClipmapSettings,
    ) -> Result<Self, RenderError> {
        let model =
            Clipmap::new(settings).map_err(|e| RenderError::InvalidSettings(e.to_string()))?;
        let res = settings.bricks.get() * settings.brick_voxels.get();
        let side = NonZeroU32::new(res).unwrap_or(NonZeroU32::MIN);
        let levels = (0..settings.levels)
            .map(|k| {
                let texture = device.create_texture(&TextureDesc {
                    width: side,
                    height: side,
                    depth: side,
                    dimension: TextureDimension::D3,
                    format: Format::R32Float,
                    usage: TextureUsage::SAMPLED
                        | TextureUsage::STORAGE
                        | TextureUsage::BINDLESS
                        | TextureUsage::COPY_SRC,
                    label: format!("global sdf level {k}"),
                    ..TextureDesc::default()
                })?;
                let index = device.texture_index(texture)?.0;
                Ok(LevelTexture { texture, index })
            })
            .collect::<Result<Vec<_>, RenderError>>()?;
        Ok(Self {
            model,
            res,
            brick: settings.brick_voxels.get(),
            levels,
            params: Slot::default(),
            instances: Slot::default(),
            bricks: Slot::default(),
            far: Slot::default(),
            far_count: 0,
            far_tree: None,
            compose: compute_pipeline(device, compiler, "clipmap.slang", "clipmap_compose")?,
        })
    }

    /// Places the levels round `camera` (bricks that enter become dirty).
    pub(crate) fn follow(&mut self, camera: Vec3) {
        self.model.follow(camera);
    }

    /// Marks the bricks near geometry that changed within `min..max`.
    pub(crate) fn mark_changed(&mut self, min: Vec3, max: Vec3) {
        self.model.mark_changed(min, max);
    }

    /// Level `k`'s dirty bricks (world brick coordinates).
    pub(crate) fn dirty_bricks(&self, k: usize) -> BTreeSet<[i32; 3]> {
        self.model.dirty(k).iter().map(|b| b.to_array()).collect()
    }

    /// Level `k`'s voxel in metres.
    pub(crate) fn voxel(&self, k: usize) -> f32 {
        self.model.voxel(k)
    }

    /// The distance level `k` stores at most (its truncation).
    pub(crate) fn truncation(&self, k: usize) -> f32 {
        self.model.margin(k)
    }

    /// `instance`'s world bounds (its field's bounds, transformed).
    pub(crate) fn world_bounds(&self, instance: &ClipInstance<'_>) -> (Vec3, Vec3) {
        let (lo, hi) = instance.field.bounds();
        (0..8)
            .map(|i| {
                let pick = |bit: u32, a: f32, b: f32| if i & bit == 0 { a } else { b };
                instance.world.transform_point3(Vec3::new(
                    pick(1, lo.x, hi.x),
                    pick(2, lo.y, hi.y),
                    pick(4, lo.z, hi.z),
                ))
            })
            .fold(
                (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                |(a, b), c| (a.min(c), b.max(c)),
            )
    }

    /// Up to `budget` dirty bricks per level rebuilt from `instances`, sampling the atlas at
    /// `atlas` (records, tables, texture): the commands to run (with a barrier after).
    pub(crate) fn update(
        &mut self,
        device: &dyn Device,
        atlas: [u32; 3],
        instances: &[ClipInstance<'_>],
        budget: usize,
    ) -> Result<CommandList, RenderError> {
        let mut params = Vec::new();
        let (mut instance_rows, mut brick_rows) = (Vec::new(), Vec::new());
        let mut jobs = Vec::new();
        for k in 0..self.levels.len() {
            let (lo, hi) = self
                .model
                .level_bounds(k)
                .unwrap_or((Vec3::ZERO, Vec3::ZERO));
            params.push([
                self.voxel(k).to_bits(),
                self.res,
                self.truncation(k).to_bits(),
                self.levels[k].index,
            ]);
            params.push(lo.extend(0.0).to_array().map(f32::to_bits));
            params.push(hi.extend(0.0).to_array().map(f32::to_bits));
            let bricks = self.model.take_dirty(k, budget);
            if bricks.is_empty() {
                continue;
            }
            let (first_instance, first_brick) =
                (instance_rows.len() / INSTANCE_ROWS, brick_rows.len());
            for instance in instances {
                instance_rows.extend(self.instance_rows(instance, k));
            }
            brick_rows.extend(
                bricks
                    .iter()
                    .map(|b| [b.x as u32, b.y as u32, b.z as u32, 0]),
            );
            jobs.push((k, first_instance, first_brick, bricks.len()));
        }
        self.params
            .write(device, &row_bytes(&params), "global sdf levels")?;
        self.instances
            .write(device, &row_bytes(&instance_rows), "global sdf instances")?;
        self.bricks
            .write(device, &row_bytes(&brick_rows), "global sdf bricks")?;
        let far = self.far_rows(instances);
        self.far_count = (far.len() / INSTANCE_ROWS) as u32;
        let far = row_bytes(&self.with_hierarchy(far));
        self.far.write(device, &far, "global sdf far field")?;
        let mut list = CommandList::new("global sdf");
        let voxels = self.brick.pow(3);
        for (k, first_instance, first_brick, count) in jobs {
            let push = [
                self.params.index(),
                k as u32,
                self.instances.index(),
                first_instance as u32,
                instances.len() as u32,
                atlas[0],
                atlas[1],
                atlas[2],
                self.bricks.index(),
                first_brick as u32,
                count as u32,
                self.brick,
            ];
            list.push(Command::SetPipeline(self.compose));
            list.push(Command::PushConstants(
                push.iter().flat_map(|w| w.to_le_bytes()).collect(),
            ));
            let threads = count as u32 * voxels;
            list.push(Command::Dispatch {
                groups: concordia_rhi::dispatch_rows(threads.div_ceil(GROUP)),
            });
        }
        let textures: Vec<Texture> = self.levels.iter().map(|l| l.texture).collect();
        list.push(texture_barrier(&textures));
        Ok(list)
    }

    /// The far field's rows (M9 9.8b2): every instance's, with the coarsest level's rows, once any
    /// reaches past that level; else none. (All of them, so the hierarchy keeps its shape as
    /// instances cross the edge; rays leaving the clipmap don't meet those inside it.)
    fn far_rows(&self, instances: &[ClipInstance<'_>]) -> Vec<[u32; 4]> {
        let last = self.levels.len().saturating_sub(1);
        let Some((lo, hi)) = self.model.level_bounds(last) else {
            return Vec::new();
        };
        let rows =
            crate::wide::collect(instances.len(), |i| self.instance_rows(&instances[i], last));
        let past = |r: &[[u32; 4]; INSTANCE_ROWS]| {
            corner(&r[3]).cmplt(lo).any() || corner(&r[4]).cmpgt(hi).any()
        };
        match rows.iter().any(past) {
            true => rows.into_flattened(),
            false => Vec::new(),
        }
    }

    /// `far`'s rows, a spare instance's, then the hierarchy over their bounds: last frame's shape
    /// fitted to them (M7 7.0d), built again when it no longer fits them well.
    fn with_hierarchy(&mut self, mut far: Vec<[u32; 4]>) -> Vec<[u32; 4]> {
        let bounds: Vec<(Vec3, Vec3)> = far
            .as_chunks::<INSTANCE_ROWS>()
            .0
            .iter()
            .map(|r| (corner(&r[3]), corner(&r[4])))
            .collect();
        // lavapipe reads one instance past the loop's end and follows its field's record: a zeroed
        // one keeps that read in bounds.
        far.extend([[0; 4]; INSTANCE_ROWS]);
        if bounds.is_empty() {
            self.far_tree = None;
            return far;
        }
        let kept = self.far_tree.take().and_then(|(mut tree, built)| {
            tree.refit(&bounds).ok()?;
            (tree.cost() <= built * FAR_TREE_WEAR).then_some((tree, built))
        });
        let (tree, _) = self.far_tree.insert(kept.unwrap_or_else(|| {
            let tree = Tree::build(&bounds);
            let cost = tree.cost();
            (tree, cost)
        }));
        far.extend(GpuBvh::packed_rows(tree));
        far
    }

    /// `instance`'s rows for level `k`: world → instance rows, bounds with its smallest axis scale
    /// and the record of its finest field level no finer than the clipmap's voxel, and its largest
    /// axis scale (the composition's bounds on stretching), the mesh's own bounds in its space,
    /// and instance → world's linear part (three rows), as `concordia_photon`'s
    /// `instance_distance` uses them.
    fn instance_rows(&self, instance: &ClipInstance<'_>, k: usize) -> [[u32; 4]; INSTANCE_ROWS] {
        let inv = instance.world.inverse();
        let rows = [inv.row(0), inv.row(1), inv.row(2)].map(|r| r.to_array().map(f32::to_bits));
        let scales = [
            instance.world.x_axis,
            instance.world.y_axis,
            instance.world.z_axis,
        ]
        .map(|c| c.truncate().length());
        let scale = scales.iter().copied().fold(f32::INFINITY, f32::min);
        let most = scales.iter().copied().fold(0.0f32, f32::max);
        let voxel = self.voxel(k);
        let level = (0..instance.field.levels())
            .rev()
            .find(|&l| instance.field.voxel(l) * scale <= voxel)
            .unwrap_or(0) as u32;
        let (lo, hi) = self.world_bounds(instance);
        let (mesh_lo, mesh_hi) = concordia_photon::clipmap::mesh_bounds(instance.field);
        let f = |v: [f32; 4]| v.map(f32::to_bits);
        [
            rows[0],
            rows[1],
            rows[2],
            f([lo.x, lo.y, lo.z, scale]),
            [
                hi.x.to_bits(),
                hi.y.to_bits(),
                hi.z.to_bits(),
                instance.first_record + level,
            ],
            f([most, 0.0, 0.0, 0.0]),
            f(mesh_lo.extend(0.0).to_array()),
            f(mesh_hi.extend(0.0).to_array()),
            f(instance.world.row(0).to_array()),
            f(instance.world.row(1).to_array()),
            f(instance.world.row(2).to_array()),
        ]
    }

    /// Level `k`'s stored distance at every voxel of its current bounds, world voxel order (x
    /// fastest), read back (tests and tools).
    pub(crate) fn read_level(
        &self,
        device: &dyn Device,
        k: usize,
    ) -> Result<Vec<(IVec3, f32)>, RenderError> {
        let Some((lo, _)) = self.model.level_bounds(k) else {
            return Ok(Vec::new());
        };
        let level = self.levels.get(k).ok_or_else(|| {
            RenderError::InvalidSettings(format!("the global sdf has no level {k}"))
        })?;
        let n = self.res as i32;
        let bytes = u64::from(self.res).pow(3) * 4;
        let readback = device.create_buffer(&concordia_rhi::BufferDesc {
            size: std::num::NonZeroU64::new(bytes).unwrap_or(std::num::NonZeroU64::MIN),
            usage: concordia_rhi::BufferUsage::COPY_DST,
            memory: concordia_rhi::MemoryLocation::Readback,
            label: "global sdf readback".into(),
        })?;
        let mut list = CommandList::new("global sdf readback");
        list.push(Command::CopyTextureToBuffer {
            src: level.texture,
            mip: 0,
            dst: readback,
            offset: 0,
            bytes_per_row: self.res * 4,
        });
        let read = transfer::submit_and_wait(device, &list)
            .and_then(|()| device.read_buffer(readback, 0, bytes));
        device.destroy_buffer(readback);
        let raw = read?;
        let origin = (lo / self.voxel(k)).round().as_ivec3();
        let mut out = Vec::with_capacity(raw.len() / 4);
        for i in 0..n * n * n {
            let w = origin + IVec3::new(i % n, (i / n) % n, i / (n * n));
            let t = w.rem_euclid(IVec3::splat(n));
            let at = ((t.x + n * (t.y + n * t.z)) * 4) as usize;
            out.push((
                w,
                f32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]),
            ));
        }
        Ok(out)
    }

    /// The bindless index of the levels' parameter rows (`clipmap.slang`'s `clip_level`; three
    /// per level: voxel, resolution, truncation and texture; the bounds' min; their max).
    pub(crate) fn params_index(&self) -> u32 {
        self.params.index()
    }

    /// Sparx's `scene_sdf` view (M11 11.8.2): the level rows' buffer and each level's voxel,
    /// resolution, truncation and bounds; `None` before the first update.
    pub(crate) fn sparx_view(
        &self,
    ) -> Option<(
        concordia_rhi::Buffer,
        concordia_sparx::interface::SdfClipmapInputs,
    )> {
        let buffer = self.params.buffer().ok()?;
        let levels = (0..self.levels.len())
            .map(|k| {
                let (lo, hi) = self
                    .model
                    .level_bounds(k)
                    .unwrap_or((Vec3::ZERO, Vec3::ZERO));
                concordia_sparx::interface::SdfClipLevel {
                    voxel: self.voxel(k),
                    res: self.res,
                    trunc: self.truncation(k),
                    lo: lo.to_array(),
                    hi: hi.to_array(),
                    cpu: None,
                }
            })
            .collect();
        Some((
            buffer,
            concordia_sparx::interface::SdfClipmapInputs { levels },
        ))
    }

    /// The far field's instance rows and their count (`clipmap.slang`'s `FarField`).
    pub(crate) fn far_refs(&self) -> [u32; 2] {
        [self.far.index(), self.far_count]
    }

    /// Its levels.
    pub(crate) fn levels(&self) -> u32 {
        self.levels.len() as u32
    }

    /// Each ray's first hit on level `k` (`clip_trace`), or `None` (tests; 9.5's tracer uses
    /// the same function).
    #[cfg(test)]
    pub(crate) fn trace_level(
        &self,
        device: &dyn Device,
        k: usize,
        rays: &[concordia_bvh::Ray],
    ) -> Result<Vec<Option<f32>>, RenderError> {
        let rows: Vec<u8> = rays
            .iter()
            .flat_map(|r| {
                [r.origin.extend(r.t_min), r.dir.extend(r.t_max)]
                    .into_iter()
                    .flat_map(|v| v.to_array())
            })
            .flat_map(f32::to_le_bytes)
            .collect();
        let input = transfer::upload(device, &rows, "clip rays")?;
        let out = transfer::storage_buffer(device, rays.len() as u64 * 4, "clip hits")?;
        let pipeline = crate::test_gpu::compute(device, "clipmap_check.slang", "clip_probe");
        let index = |b| device.buffer_index(b).map(|i| i.0);
        let push = [
            self.params_index(),
            k as u32,
            index(input)?,
            index(out)?,
            rays.len() as u32,
        ];
        let mut list = CommandList::new("clip trace");
        list.push(Command::SetPipeline(pipeline));
        list.push(Command::PushConstants(
            push.iter().flat_map(|w| w.to_le_bytes()).collect(),
        ));
        list.push(Command::Dispatch {
            groups: [(rays.len() as u32).div_ceil(GROUP), 1, 1],
        });
        transfer::submit_and_wait(device, &list)?;
        let raw = transfer::download(device, out, rays.len() as u64 * 4)?;
        device.destroy_buffer(input);
        device.destroy_buffer(out);
        Ok(raw
            .chunks(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .map(|t| (t >= 0.0).then_some(t))
            .collect())
    }
}

/// Every level's writes visible to later passes.
fn texture_barrier(textures: &[Texture]) -> Command {
    use concordia_rhi::{Access, AccessFlags, Layout, Stages, TextureBarrier};
    let access = Access {
        stages: Stages::COMPUTE,
        access: AccessFlags::SHADER_WRITE,
        layout: Layout::General,
    };
    let after = Access {
        stages: Stages::COMPUTE | Stages::FRAGMENT,
        access: AccessFlags::SHADER_READ,
        layout: Layout::General,
    };
    Command::Barrier {
        buffers: Vec::new(),
        textures: textures
            .iter()
            .map(|&texture| TextureBarrier {
                texture,
                before: access,
                after,
                aliasing: None,
            })
            .collect(),
    }
}
