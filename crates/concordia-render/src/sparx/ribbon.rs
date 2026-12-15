//! Sparx ribbons (M11 11.9, ADR-0241): each instance slice's particles sorted by (`ribbon_id`,
//! `spawn_index`) with 11.8's bitonic network (`sparx_ribbon.slang` makes the keys, `sort.rs`
//! runs the stages: one sort, other keys), then one strip record per sorted entry
//! (`sparx_ribbon_strip`) and one `DrawIndirect` per slice of a segment per entry
//! (`sparx_draw.slang`'s `sparx_ribbon_vs`, shaded by the sprites' fragment stage).
//!
//! A ribbon joins entry `i` to `i + 1` when both are on one ribbon, they are at most `max_gap`
//! apart (so killed middles don't bridge) and the segment is among the ribbon's newest
//! `max_segments`.

use concordia_core::math::Vec3;
use concordia_rhi::{Buffer, BufferDesc, BufferUsage, Command, Device, MemoryLocation, Pipeline};
use concordia_shaders::ShaderCompiler;
use concordia_sparx::format::{Blend, Facing, Lighting, RendererDesc, RibbonFacing, RibbonUv};
use concordia_sparx::layout::AttributeLayout;

use super::draw::{NO_ATTRIBUTE, SpriteRow, SpriteStyle};
use super::pool::{PoolBuffers, all_access, barrier, draw_access};
use super::sort::{SortPipelines, SparxSortPush};
use crate::RenderError;
use crate::gpu::Uploads;

/// Words of one strip record (`RIBBON_STRIP_WORDS`).
pub const STRIP_WORDS: u32 = 16;
/// What a ribbon whose width attribute no module writes measures across, in metres.
pub const FALLBACK_WIDTH: f32 = 0.1;
const TILE: u32 = 1;
const AXIS: u32 = 2;

/// One strip record, decoded: the strip's edges at a particle, its u, whether it joins the next
/// record, its color, normal and ribbon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    /// The left edge (v = 0).
    pub left: Vec3,
    /// The right edge (v = 1).
    pub right: Vec3,
    /// The texture's u here.
    pub u: f32,
    /// Whether a segment joins this record to the next.
    pub joined: bool,
    /// The particle's color.
    pub color: [f32; 4],
    /// The strip's normal (toward the eye).
    pub normal: Vec3,
    /// The particle's ribbon.
    pub ribbon: u32,
}

impl Strip {
    /// A record from its [`STRIP_WORDS`] words.
    pub fn from_words(w: &[u32]) -> Self {
        debug_assert!(w.len() >= STRIP_WORDS as usize);
        let f = |i: usize| f32::from_bits(w[i]);
        let v = |i: usize| Vec3::new(f(i), f(i + 1), f(i + 2));
        Self {
            left: v(0),
            u: f(3),
            right: v(4),
            joined: w[7] != 0,
            color: [f(8), f(9), f(10), f(11)],
            normal: v(12),
            ribbon: w[15],
        }
    }
}

/// The push constants of both ribbon passes (`SparxRibbonPush`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SparxRibbonPush {
    /// The pool's attribute regions.
    pub attributes: u32,
    /// Its counters.
    pub counters: u32,
    /// The current alive lists.
    pub alive: u32,
    /// The simulation's draw arguments (a hidden slice draws none).
    pub sim_draws: u32,
    /// Per slice: its world matrix.
    pub instances: u32,
    /// Two key words per entry.
    pub keys: u32,
    /// The sorted slots.
    pub values: u32,
    /// The strip records.
    pub strips: u32,
    /// The ribbon's draw arguments.
    pub draws: u32,
    /// Slots per slice.
    pub capacity: u32,
    /// Entries per slice (a power of two, at least `capacity`).
    pub padded: u32,
    /// Words of one slice's attributes.
    pub pool_words: u32,
    /// Slices in the pool.
    pub slices: u32,
    /// Word offset of `position`.
    pub position: u32,
    /// Of `ribbon_id` ([`NO_ATTRIBUTE`]: all one ribbon).
    pub ribbon_id: u32,
    /// Of `spawn_index` ([`NO_ATTRIBUTE`]: by slot).
    pub spawn_index: u32,
    /// Of the width attribute ([`NO_ATTRIBUTE`]: [`FALLBACK_WIDTH`]).
    pub width: u32,
    /// The width attribute's words per slot (1, or 2 for a `Float2`).
    pub width_words: u32,
    /// Of the color attribute ([`NO_ATTRIBUTE`]: white).
    pub color: u32,
    /// Tiled u, axis facing.
    pub flags: u32,
    /// The most segments per ribbon.
    pub max_segments: u32,
    /// Metres per u when tiled.
    pub tile: f32,
    /// The longest joined gap.
    pub max_gap: f32,
    /// The facing axis.
    pub axis_x: f32,
    /// The facing axis.
    pub axis_y: f32,
    /// The facing axis.
    pub axis_z: f32,
    /// The eye.
    pub eye_x: f32,
    /// The eye.
    pub eye_y: f32,
    /// The eye.
    pub eye_z: f32,
}

concordia_shaders::shader_struct!(SparxRibbonPush {
    attributes,
    counters,
    alive,
    sim_draws,
    instances,
    keys,
    values,
    strips,
    draws,
    capacity,
    padded,
    pool_words,
    slices,
    position,
    ribbon_id,
    spawn_index,
    width,
    width_words,
    color,
    flags,
    max_segments,
    tile,
    max_gap,
    axis_x,
    axis_y,
    axis_z,
    eye_x,
    eye_y,
    eye_z
});

impl SparxRibbonPush {
    /// The push constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let words = [
            self.attributes,
            self.counters,
            self.alive,
            self.sim_draws,
            self.instances,
            self.keys,
            self.values,
            self.strips,
            self.draws,
            self.capacity,
            self.padded,
            self.pool_words,
            self.slices,
            self.position,
            self.ribbon_id,
            self.spawn_index,
            self.width,
            self.width_words,
            self.color,
            self.flags,
            self.max_segments,
            self.tile.to_bits(),
            self.max_gap.to_bits(),
            self.axis_x.to_bits(),
            self.axis_y.to_bits(),
            self.axis_z.to_bits(),
            self.eye_x.to_bits(),
            self.eye_y.to_bits(),
            self.eye_z.to_bits(),
        ];
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
}

/// The ribbon passes' pipelines (and the sort they share with sprites).
#[derive(Debug, Clone, Copy)]
pub(crate) struct RibbonPasses {
    keys: Pipeline,
    strip: Pipeline,
    sort: SortPipelines,
}

/// One ribbon renderer of one pool, to record.
pub(crate) struct RibbonInput<'a> {
    pub(crate) pool: &'a PoolBuffers,
    /// The current alive lists.
    pub(crate) alive: Buffer,
    /// Per slice: its world matrix (`Local` particles are placed by it).
    pub(crate) instances: Buffer,
    pub(crate) layout: &'a AttributeLayout,
    /// The `RendererDesc::Ribbon`.
    pub(crate) renderer: &'a RendererDesc,
    pub(crate) eye: Vec3,
}

/// What a recorded ribbon draws from: the strip records, the per-slice draw arguments and the
/// entries per slice.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RibbonBuffers {
    pub(crate) strips: Buffer,
    pub(crate) draws: Buffer,
    pub(crate) padded: u32,
}

impl RibbonPasses {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        let pass = |entry| {
            crate::pipelines::compute_pipeline(device, compiler, "sparx_ribbon.slang", entry)
        };
        Ok(Self {
            keys: pass("sparx_ribbon_keys")?,
            strip: pass("sparx_ribbon_strip")?,
            sort: SortPipelines::new(device, compiler)?,
        })
    }

    /// Records the keys, the sort's stages and the strip pass for `input` into `out` (ending with
    /// the barrier the draws need); the frame's buffers go to `keep`.
    pub(crate) fn record(
        &self,
        device: &dyn Device,
        up: &mut Uploads,
        input: &RibbonInput<'_>,
        out: &mut Vec<Command>,
        keep: &mut Vec<Buffer>,
    ) -> Result<RibbonBuffers, RenderError> {
        let pool = input.pool;
        let padded = super::sort::padded(pool.capacity);
        let entries = u64::from(pool.slices) * u64::from(padded);
        // Copyable, so tests can read them back; the draw arguments are indirect too.
        let storage = BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC;
        let mut scratch =
            |words: u64, usage: BufferUsage, label: &str| -> Result<Buffer, RenderError> {
                let b = up.alloc(
                    device,
                    &BufferDesc {
                        size: std::num::NonZeroU64::new(words.max(4) * 4)
                            .unwrap_or(std::num::NonZeroU64::MIN),
                        usage,
                        memory: MemoryLocation::GpuOnly,
                        label: label.into(),
                    },
                )?;
                keep.push(b);
                Ok(b)
            };
        let keys = scratch(entries * 2, storage, "sparx ribbon keys")?;
        let values = scratch(entries, storage, "sparx ribbon values")?;
        let strips = scratch(
            entries * u64::from(STRIP_WORDS),
            storage,
            "sparx ribbon strips",
        )?;
        let draws = scratch(
            u64::from(pool.slices) * 4,
            storage | BufferUsage::INDIRECT,
            "sparx ribbon draws",
        )?;
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let push = SparxRibbonPush {
            attributes: index(pool.attributes)?,
            counters: index(pool.counters)?,
            alive: index(input.alive)?,
            sim_draws: index(pool.draws)?,
            instances: index(input.instances)?,
            keys: index(keys)?,
            values: index(values)?,
            strips: index(strips)?,
            draws: index(draws)?,
            capacity: pool.capacity,
            padded,
            pool_words: (pool.pool_bytes / 4) as u32,
            slices: pool.slices,
            ..style(input.layout, input.renderer)?
        };
        let push = SparxRibbonPush {
            eye_x: input.eye.x,
            eye_y: input.eye.y,
            eye_z: input.eye.z,
            ..push
        };
        let groups = super::sim::groups(pool.slices * padded);
        let mut buffers = pool.buffers();
        buffers.extend([keys, values, strips, draws]);
        out.extend([
            barrier(&buffers, all_access(), all_access()),
            Command::SetPipeline(self.keys),
            Command::PushConstants(push.bytes()),
            Command::Dispatch { groups },
        ]);
        let sort = SparxSortPush {
            keys: push.keys,
            values: push.values,
            capacity: pool.capacity,
            padded,
            slices: pool.slices,
            ..SparxSortPush::default()
        };
        out.extend(super::sort::stage_commands(self.sort, sort, &buffers));
        out.extend([
            Command::SetPipeline(self.strip),
            Command::PushConstants(push.bytes()),
            Command::Dispatch { groups },
            barrier(&[strips, draws], all_access(), draw_access()),
        ]);
        Ok(RibbonBuffers {
            strips,
            draws,
            padded,
        })
    }
}

/// The push's renderer part: attribute offsets, u, facing, segments and gap.
fn style(
    layout: &AttributeLayout,
    renderer: &RendererDesc,
) -> Result<SparxRibbonPush, RenderError> {
    let RendererDesc::Ribbon {
        width_attr,
        color_attr,
        uv,
        facing,
        max_segments,
        max_gap,
        ..
    } = renderer
    else {
        return Err(RenderError::Sparx("not a ribbon renderer".into()));
    };
    let at = |name: &str| {
        layout
            .region(name)
            .map_or(NO_ATTRIBUTE, |r| (r.offset / 4) as u32)
    };
    let width = layout.region(width_attr);
    let (tile, tiled) = match uv {
        RibbonUv::Stretch => (1.0, 0),
        RibbonUv::Tile(metres) => (*metres, TILE),
    };
    let (axis, axial) = match facing {
        RibbonFacing::Camera => ([0.0; 3], 0),
        RibbonFacing::Axis(a) => (*a, AXIS),
    };
    Ok(SparxRibbonPush {
        position: at("position"),
        ribbon_id: at("ribbon_id"),
        spawn_index: at("spawn_index"),
        width: width.map_or(NO_ATTRIBUTE, |r| (r.offset / 4) as u32),
        width_words: width.map_or(1, |r| (r.stride / 4).clamp(1, 2)),
        color: at(color_attr),
        flags: tiled | axial,
        max_segments: (*max_segments).max(1),
        tile,
        max_gap: *max_gap,
        axis_x: axis[0],
        axis_y: axis[1],
        axis_z: axis[2],
        ..SparxRibbonPush::default()
    })
}

/// The draw row of a ribbon (a [`SpriteRow`] the sprites' fragment stage reads its blend and
/// lighting from; `sparx_ribbon_vs` reads the strips and entries per slice from it).
pub(crate) fn ribbon_row(
    strips: u32,
    padded: u32,
    blend: Blend,
    lighting: Lighting,
) -> [u32; super::draw::SPRITE_ROW_WORDS] {
    SpriteRow {
        attributes: strips,
        list: 0,
        list_stride: 0,
        instances: 0,
        scene_depth: None,
        capacity: padded,
        pool_words: 0,
        attrs: [NO_ATTRIBUTE; 8],
        params: NO_ATTRIBUTE,
        style: SpriteStyle {
            blend,
            lighting,
            facing: Facing::Camera,
            flipbook: None,
            soft_fade: None,
            pivot: concordia_sparx::format::CENTRE,
        },
        mesh: None,
    }
    .words()
}

/// The indirect draw of slice `slice`'s segments.
pub(crate) fn slice_draw(draws: Buffer, slice: u32) -> Command {
    Command::DrawIndirect {
        args: draws,
        offset: u64::from(slice) * concordia_rhi::DRAW_INDIRECT_BYTES,
    }
}
