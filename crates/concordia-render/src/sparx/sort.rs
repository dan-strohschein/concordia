//! `sparx.sort` (M11 11.8, ADR-0241 item 4): back-to-front order of each instance slice's alive
//! particles by (quantized view depth, `Id`), Batcher's bitonic network in compute
//! (`sparx_sort.slang`).
//!
//! **Per pool, not per instance:** every slice of a definition's pool is sorted on its own (a
//! segment of `padded` entries) but in the same dispatches, so like the simulation the dispatch
//! count follows definitions, never instances. There was no sort in the renderer to reuse: the
//! translucent pass sorts its draws on the CPU, and `scan` is a prefix sum.

use concordia_core::math::Vec3;
use concordia_rhi::{Buffer, Command, Device, Pipeline};
use concordia_shaders::ShaderCompiler;

use crate::RenderError;

/// The sort's pipelines.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SortPipelines {
    keys: Pipeline,
    step: Pipeline,
    /// Mesh particles' indexed indirect arguments (`sparx_mesh_args`, M11 11.8.3).
    pub(crate) mesh_args: Pipeline,
}

impl SortPipelines {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        let pass =
            |entry| crate::pipelines::compute_pipeline(device, compiler, "sparx_sort.slang", entry);
        Ok(Self {
            keys: pass("sparx_sort_keys")?,
            step: pass("sparx_sort_step")?,
            mesh_args: pass("sparx_mesh_args")?,
        })
    }
}

/// Push constants of both sort passes (`SparxSortPush`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SparxSortPush {
    /// The pool's attribute regions.
    pub attributes: u32,
    /// Its counters.
    pub counters: u32,
    /// The current alive lists.
    pub alive: u32,
    /// Per slice: its world matrix.
    pub instances: u32,
    /// Two key words per entry.
    pub keys: u32,
    /// The sorted slots.
    pub values: u32,
    /// Slots per slice.
    pub capacity: u32,
    /// Entries per slice (a power of two, at least `capacity`).
    pub padded: u32,
    /// Words of one slice's attributes.
    pub pool_words: u32,
    /// Word offset of `position`.
    pub position: u32,
    /// Word offset of `id`.
    pub id: u32,
    /// Slices in the pool.
    pub slices: u32,
    /// The network's stage.
    pub k: u32,
    /// Its distance.
    pub j: u32,
    /// The eye.
    pub eye_x: f32,
    /// The eye.
    pub eye_y: f32,
    /// The eye.
    pub eye_z: f32,
    /// The view direction.
    pub forward_x: f32,
    /// The view direction.
    pub forward_y: f32,
    /// The view direction.
    pub forward_z: f32,
}

concordia_shaders::shader_struct!(SparxSortPush {
    attributes,
    counters,
    alive,
    instances,
    keys,
    values,
    capacity,
    padded,
    pool_words,
    position,
    id,
    slices,
    k,
    j,
    eye_x,
    eye_y,
    eye_z,
    forward_x,
    forward_y,
    forward_z
});

impl SparxSortPush {
    /// The push constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        let words = [
            self.attributes,
            self.counters,
            self.alive,
            self.instances,
            self.keys,
            self.values,
            self.capacity,
            self.padded,
            self.pool_words,
            self.position,
            self.id,
            self.slices,
            self.k,
            self.j,
            self.eye_x.to_bits(),
            self.eye_y.to_bits(),
            self.eye_z.to_bits(),
            self.forward_x.to_bits(),
            self.forward_y.to_bits(),
            self.forward_z.to_bits(),
        ];
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// The view the keys measure depth in.
    pub fn with_view(mut self, eye: Vec3, forward: Vec3) -> Self {
        [self.eye_x, self.eye_y, self.eye_z] = eye.to_array();
        [self.forward_x, self.forward_y, self.forward_z] = forward.to_array();
        self
    }
}

/// Push constants of `sparx_mesh_args`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SparxMeshArgsPush {
    /// The pool's finalized sprite draw arguments.
    pub draws: u32,
    /// The indexed arguments written (5 words per slice).
    pub out: u32,
    /// Slices in the pool.
    pub slices: u32,
    /// The mesh's index count.
    pub indices: u32,
    /// Slots per slice.
    pub capacity: u32,
}

concordia_shaders::shader_struct!(SparxMeshArgsPush {
    draws,
    out,
    slices,
    indices,
    capacity
});

impl SparxMeshArgsPush {
    /// The push constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        [
            self.draws,
            self.out,
            self.slices,
            self.indices,
            self.capacity,
        ]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect()
    }
}

/// Entries a slice of `capacity` slots sorts in: the next power of two.
pub fn padded(capacity: u32) -> u32 {
    capacity.max(1).next_power_of_two()
}

/// The `(k, j)` stages of a bitonic network over `n` (a power of two) entries, in order.
pub fn stages(n: u32) -> Vec<(u32, u32)> {
    debug_assert!(n.is_power_of_two(), "{n} is not a power of two");
    let mut out = Vec::new();
    let mut k = 2;
    while k <= n {
        let mut j = k / 2;
        while j > 0 {
            out.push((k, j));
            j /= 2;
        }
        k *= 2;
    }
    out
}

/// The sort's commands: keys, then every stage, each behind a barrier on `keys` and `values`
/// (`push` names the buffers; `k` and `j` are filled per stage).
pub(crate) fn commands(
    pipelines: SortPipelines,
    push: SparxSortPush,
    pool: &[Buffer],
) -> Vec<Command> {
    let groups = super::sim::groups(push.slices * push.padded);
    let mut out = vec![
        sync(pool),
        Command::SetPipeline(pipelines.keys),
        Command::PushConstants(push.bytes()),
        Command::Dispatch { groups },
    ];
    out.extend(stage_commands(pipelines, push, pool));
    out
}

/// The network's stages alone over keys some other pass wrote (ribbons, 11.9: one sort, other
/// keys): `push` needs only `keys`, `values`, `padded` and `slices`.
pub(crate) fn stage_commands(
    pipelines: SortPipelines,
    push: SparxSortPush,
    pool: &[Buffer],
) -> Vec<Command> {
    let groups = super::sim::groups(push.slices * push.padded);
    let mut out = vec![sync(pool), Command::SetPipeline(pipelines.step)];
    for (k, j) in stages(push.padded) {
        out.extend([
            Command::PushConstants(SparxSortPush { k, j, ..push }.bytes()),
            Command::Dispatch { groups },
            sync(pool),
        ]);
    }
    out
}

fn sync(pool: &[Buffer]) -> Command {
    super::pool::barrier(pool, super::pool::all_access(), super::pool::all_access())
}

/// The CPU mirror of the order: `(depth, id)` pairs sorted back to front, ties by id.
pub fn reference_order(mut keys: Vec<(f32, u32)>) -> Vec<(f32, u32)> {
    let key = |(d, id): &(f32, u32)| (0x7f80_0000u32 - d.clamp(0.0, 3.0e38).to_bits(), *id);
    keys.sort_by_key(key);
    keys
}

#[cfg(test)]
mod unit {
    use super::*;

    /// The network has log2(n)(log2(n) + 1) / 2 stages and sorts every input of size n (checked
    /// on the CPU over all 0/1 inputs of 8, Knuth's zero-one principle).
    #[test]
    fn bitonic_stages_sort_every_zero_one_input() {
        assert_eq!(stages(1).len(), 0);
        assert_eq!(stages(8).len(), 6);
        assert_eq!(stages(4096).len(), 78);
        assert_eq!(padded(1000), 1024);
        for bits in 0u32..256 {
            let mut v: Vec<u32> = (0..8).map(|i| (bits >> i) & 1).collect();
            for (k, j) in stages(8) {
                for i in 0..8usize {
                    let l = i ^ j as usize;
                    if l > i && ((v[l] < v[i]) == ((i as u32 & k) == 0)) {
                        v.swap(i, l);
                    }
                }
            }
            assert!(v.windows(2).all(|w| w[0] <= w[1]), "{bits:08b}: {v:?}");
        }
        let order = reference_order(vec![(1.0, 3), (5.0, 1), (1.0, 2), (0.0, 0)]);
        assert_eq!(order.iter().map(|o| o.1).collect::<Vec<_>>(), [1, 2, 3, 0]);
    }
}
