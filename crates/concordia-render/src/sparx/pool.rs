//! Attribute pools per emitter definition (ADR-0241 item 1): one slice of `capacity` slots per
//! live instance, the GPU buffers that hold them, and the allocator that hands slices out.
//!
//! Instance slice `s` owns `layout.instance_offset(s)` of the attribute buffer and words
//! `s * capacity..` of every list. A pool grows by whole slices, copying the old buffers into
//! larger ones at the same offsets, so a live instance never moves; a freed slice is reused by
//! the next instance (lowest first).

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;

use concordia_rhi::{
    Access, AccessFlags, Buffer, BufferBarrier, BufferDesc, BufferUsage, Command, Device, Layout,
    MemoryLocation, Stages,
};
use concordia_sparx::layout::AttributeLayout;

use crate::RenderError;
use crate::gpu::Uploads;
use crate::scan::{Scan, ScanPipelines};

/// Counter words per slice (`sparx_sim.slang`'s `SPARX_COUNTER_WORDS`).
pub const COUNTER_WORDS: u32 = 9;
/// The counters' word indices (`SPARX_ALIVE` …).
pub mod counter {
    /// Particles alive.
    pub const ALIVE: usize = 0;
    /// Free slots.
    pub const DEAD: usize = 1;
    /// The spawn counter: the next particle's `Id`.
    pub const SPAWNED: usize = 2;
    /// Killed so far.
    pub const KILLED: usize = 3;
    /// Spawns refused for want of a slot so far.
    pub const DROPPED: usize = 4;
    /// Particles that touched a collider in the last step (M21 21.56; collision sources only).
    pub const COLLIDED_NOW: usize = 8;
}
/// Words of indirect dispatch arguments: spawn at word 0, update and compact at word 3.
pub const DISPATCH_WORDS: u32 = 6;
/// Words of one slice's `DrawIndirect` arguments.
pub const DRAW_WORDS: u32 = 4;

/// Hands out instance slices: each live instance (by key) owns one, slices never overlap and
/// never move; the pool grows by whole slices when none is free.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SliceAllocator {
    slices: u32,
    owners: BTreeMap<u64, u32>,
    free: BTreeSet<u32>,
}

/// The slice an instance got and, when the pool had to grow, its new slice count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acquired {
    /// The instance's slice.
    pub slice: u32,
    /// Whether the instance is new to the pool (its slice must be emptied).
    pub new: bool,
    /// The pool's slice count after growing, if it grew.
    pub grew_to: Option<u32>,
}

impl SliceAllocator {
    /// An empty allocator (no slices yet).
    pub fn new() -> Self {
        Self::default()
    }

    /// Slices the pool holds (owned and free).
    pub fn slices(&self) -> u32 {
        self.slices
    }

    /// The slice `key` owns.
    pub fn slice_of(&self, key: u64) -> Option<u32> {
        self.owners.get(&key).copied()
    }

    /// Every live instance and its slice.
    pub fn owners(&self) -> &BTreeMap<u64, u32> {
        &self.owners
    }

    /// `key`'s slice: its own if it has one, else the lowest free one, growing the pool to twice
    /// its slices (at least one) when none is free.
    pub fn acquire(&mut self, key: u64) -> Acquired {
        if let Some(slice) = self.slice_of(key) {
            return Acquired {
                slice,
                new: false,
                grew_to: None,
            };
        }
        let mut grew_to = None;
        if self.free.is_empty() {
            let grown = self.slices.saturating_mul(2).max(1);
            self.free.extend(self.slices..grown);
            self.slices = grown;
            grew_to = Some(grown);
        }
        let slice = self.free.pop_first().unwrap_or(self.slices);
        self.owners.insert(key, slice);
        Acquired {
            slice,
            new: true,
            grew_to,
        }
    }

    /// Frees `key`'s slice for the next instance.
    pub fn release(&mut self, key: u64) -> Option<u32> {
        let slice = self.owners.remove(&key)?;
        self.free.insert(slice);
        Some(slice)
    }
}

/// One definition's GPU buffers for `slices` slices.
#[derive(Debug)]
pub struct PoolBuffers {
    /// Slices the buffers hold.
    pub slices: u32,
    /// Slots per slice.
    pub capacity: u32,
    /// Bytes of one slice's attribute regions (`layout.pool_bytes()`).
    pub pool_bytes: u64,
    /// The attribute regions of every slice.
    pub attributes: Buffer,
    /// `COUNTER_WORDS` per slice.
    pub counters: Buffer,
    /// The dead stacks.
    pub dead: Buffer,
    /// The two alive lists (ping-pong).
    pub alive: [Buffer; 2],
    /// Survival flags.
    pub flags: Buffer,
    /// The flags' exclusive sums.
    pub prefix: Buffer,
    /// Collision flags per listed particle (M21 21.56: collision events).
    pub collide_flags: Buffer,
    /// Their exclusive sums.
    pub collide_prefix: Buffer,
    /// Per slice, the last step's contacts in list order.
    pub collided: Buffer,
    /// Spawn counts per slice and their exclusive sums.
    pub spawn_counts: Buffer,
    /// Exclusive sums of `spawn_counts`.
    pub spawn_prefix: Buffer,
    /// Listed counts per slice.
    pub work_counts: Buffer,
    /// Exclusive sums of `work_counts`.
    pub work_prefix: Buffer,
    /// Indirect dispatch arguments.
    pub dispatch: Buffer,
    /// `DrawIndirect` arguments per slice.
    pub draws: Buffer,
    /// The four scans: spawn counts, listed counts, flags, collision flags (the shared `scan`, V4).
    pub(crate) scans: [Scan; 4],
    scratch: Vec<Buffer>,
}

impl PoolBuffers {
    /// Buffers for `slices` slices of `layout`; contents undefined until [`init_commands`].
    pub(crate) fn new(
        device: &dyn Device,
        scan: ScanPipelines,
        layout: &AttributeLayout,
        slices: u32,
    ) -> Result<Self, RenderError> {
        let capacity = layout.capacity();
        let pool_bytes = layout.pool_bytes();
        let items = u64::from(slices) * u64::from(capacity);
        let attribute_bytes = u64::from(slices) * pool_bytes;
        if attribute_bytes > u64::from(u32::MAX) || items >= u64::from(u32::MAX) {
            return Err(RenderError::Sparx(format!(
                "{slices} slices of {capacity} particles ({attribute_bytes} bytes) exceed the 4 GiB \
                 a pool's 32-bit addresses reach"
            )));
        }
        let storage = BufferUsage::STORAGE
            | BufferUsage::BINDLESS
            | BufferUsage::COPY_SRC
            | BufferUsage::COPY_DST;
        let make = |bytes: u64, usage: BufferUsage, label: &str| {
            device.create_buffer(&BufferDesc {
                size: NonZeroU64::new(bytes.max(16)).unwrap_or(NonZeroU64::MIN),
                usage,
                memory: MemoryLocation::GpuOnly,
                label: format!("sparx {label}"),
            })
        };
        let words = |n: u64, label: &str| make(n * 4, storage, label);
        let indirect = storage | BufferUsage::INDIRECT;
        let n = u64::from(slices);
        let attributes = make(attribute_bytes, storage, "attributes")?;
        let counters = words(n * u64::from(COUNTER_WORDS), "counters")?;
        let dead = words(items, "dead")?;
        let alive = [words(items, "alive a")?, words(items, "alive b")?];
        let flags = words(items, "flags")?;
        let prefix = words(items + 1, "prefix")?;
        let collide_flags = words(items, "collide flags")?;
        let collide_prefix = words(items + 1, "collide prefix")?;
        let collided = words(items, "collided")?;
        let spawn_counts = words(n, "spawn counts")?;
        let spawn_prefix = words(n + 1, "spawn prefix")?;
        let work_counts = words(n, "work counts")?;
        let work_prefix = words(n + 1, "work prefix")?;
        let dispatch = make(u64::from(DISPATCH_WORDS) * 4, indirect, "dispatch")?;
        let draws = make(n * u64::from(DRAW_WORDS) * 4, indirect, "draws")?;
        let up = Uploads::new();
        let mut scratch = Vec::new();
        let mut scan_of = |values, out, valid| {
            Scan::prepare(device, &up, scan, (values, out), valid, &mut scratch)
        };
        let scans = [
            scan_of(spawn_counts, spawn_prefix, slices)?,
            scan_of(work_counts, work_prefix, slices)?,
            scan_of(flags, prefix, items as u32)?,
            scan_of(collide_flags, collide_prefix, items as u32)?,
        ];
        Ok(Self {
            slices,
            capacity,
            pool_bytes,
            attributes,
            counters,
            dead,
            alive,
            flags,
            prefix,
            collide_flags,
            collide_prefix,
            collided,
            spawn_counts,
            spawn_prefix,
            work_counts,
            work_prefix,
            dispatch,
            draws,
            scans,
            scratch,
        })
    }

    /// Every buffer, for barriers and destruction.
    pub fn buffers(&self) -> Vec<Buffer> {
        let mut out = vec![
            self.attributes,
            self.counters,
            self.dead,
            self.alive[0],
            self.alive[1],
            self.flags,
            self.prefix,
            self.collide_flags,
            self.collide_prefix,
            self.collided,
            self.spawn_counts,
            self.spawn_prefix,
            self.work_counts,
            self.work_prefix,
            self.dispatch,
            self.draws,
        ];
        out.extend(&self.scratch);
        out
    }

    /// Copies of `old`'s state (attributes, counters, lists and draw arguments of its slices) into `self`, at
    /// the same offsets; `self` holds at least as many slices.
    pub fn copy_from(&self, old: &PoolBuffers) -> Vec<Command> {
        debug_assert!(self.slices >= old.slices && self.capacity == old.capacity);
        let items = u64::from(old.slices) * u64::from(old.capacity) * 4;
        let copies = [
            (
                old.attributes,
                self.attributes,
                u64::from(old.slices) * old.pool_bytes,
            ),
            (
                old.counters,
                self.counters,
                u64::from(old.slices * COUNTER_WORDS) * 4,
            ),
            (old.dead, self.dead, items),
            (old.alive[0], self.alive[0], items),
            (old.alive[1], self.alive[1], items),
            (old.flags, self.flags, items),
            (old.collide_flags, self.collide_flags, items),
            (old.collided, self.collided, items),
            (
                old.draws,
                self.draws,
                u64::from(old.slices * DRAW_WORDS) * 4,
            ),
        ];
        let mut out = vec![barrier(
            &old.buffers(),
            all_access(),
            access(Stages::COPY, AccessFlags::COPY_READ),
        )];
        out.extend(copies.iter().filter(|c| c.2 > 0).map(|&(src, dst, size)| {
            Command::CopyBuffer {
                src,
                src_offset: 0,
                dst,
                dst_offset: 0,
                size,
            }
        }));
        out.push(barrier(
            &self.buffers(),
            access(Stages::COPY, AccessFlags::COPY_WRITE),
            all_access(),
        ));
        out
    }

    /// Destroys every buffer (after the GPU is done with them).
    pub fn destroy(self, device: &dyn Device) {
        for buffer in self.buffers() {
            device.destroy_buffer(buffer);
        }
    }
}

fn access(stages: Stages, access: AccessFlags) -> Access {
    Access {
        stages,
        access,
        layout: Layout::General,
    }
}

/// Every way a Sparx pass touches a buffer: compute reads and writes, indirect argument reads.
pub(crate) fn all_access() -> Access {
    access(
        Stages::COMPUTE | Stages::DRAW_INDIRECT,
        AccessFlags::SHADER_READ | AccessFlags::SHADER_WRITE | AccessFlags::INDIRECT_READ,
    )
}

/// How the frame's draws read a pool: vertex pulling and indirect draw arguments (M11 11.8).
pub(crate) fn draw_access() -> Access {
    access(
        Stages::VERTEX | Stages::FRAGMENT | Stages::DRAW_INDIRECT,
        AccessFlags::SHADER_READ | AccessFlags::INDIRECT_READ,
    )
}

/// A barrier on `buffers` from `before` to `after`.
pub(crate) fn barrier(buffers: &[Buffer], before: Access, after: Access) -> Command {
    Command::Barrier {
        buffers: buffers
            .iter()
            .map(|&buffer| BufferBarrier {
                buffer,
                before,
                after,
            })
            .collect(),
        textures: Vec::new(),
    }
}
