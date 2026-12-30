//! The lattice's origin cell on the CPU and the GPU (M9 9.0b5): computed once on the CPU and
//! passed as integers, so `probe_at` and the shader agree even on a half cell, where Rust's
//! `round` and the GPU's `round` (ties to even on lavapipe and NVIDIA) differ.

use std::num::NonZeroU64;

use concordia_core::math::{UVec3, Vec3};
use concordia_rhi::{BufferDesc, BufferUsage, Command, MemoryLocation};

use crate::gi::{GiInputs, GiProbes, GiScene, ProbeGrid};
use crate::test_gpu;

/// A lattice whose origin sits exactly on half cells (x 2.5 cells, y −0.5, z −3.5).
fn half_cell_grid() -> ProbeGrid {
    ProbeGrid {
        origin: Vec3::new(2.5, -0.5, -3.5) * 0.5,
        counts: UVec3::new(4, 3, 5),
        spacing: 0.5,
    }
}

#[test]
fn the_parameter_block_carries_the_origin_cell() {
    let grid = half_cell_grid();
    let rows = super::gpu::origin_row(&grid);
    let cell = rows.map(|w| w as i32);
    assert_eq!(
        &cell[..3],
        &[3, -1, -4],
        "Rust rounds half away from zero, once"
    );
}

#[test]
fn origin_cell_agrees_between_cpu_and_gpu_on_half_cells() {
    let Some(device) = test_gpu::device() else {
        return;
    };
    let compiler = test_gpu::compiler();
    let mut gi = GiProbes::new(device.as_ref(), &compiler).unwrap();
    let grid = half_cell_grid();
    let inputs = GiInputs {
        grid,
        rays: 4,
        ..Default::default()
    };
    gi.update(device.as_ref(), &GiScene::default(), &inputs)
        .unwrap();
    let count = grid.counts.x * grid.counts.y * grid.counts.z;
    let out = device
        .create_buffer(&BufferDesc {
            size: NonZeroU64::new(u64::from(count) * 16).unwrap(),
            usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
            memory: MemoryLocation::GpuOnly,
            label: "world cells".into(),
        })
        .unwrap();
    let pipeline = test_gpu::compute(device.as_ref(), "gi_check.slang", "gi_world_cells");
    let push: Vec<u8> = [gi.params_index(), device.buffer_index(out).unwrap().0]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    test_gpu::run_commands(
        device.as_ref(),
        [
            Command::SetPipeline(pipeline),
            Command::PushConstants(push),
            Command::Dispatch {
                groups: [count.div_ceil(64), 1, 1],
            },
        ],
    );
    let got = test_gpu::download(device.as_ref(), out, u64::from(count) * 16);
    for slot in 0..count {
        let at = slot as usize * 4;
        let cell = [got[at] as i32, got[at + 1] as i32, got[at + 2] as i32];
        assert_eq!(
            gi.probe_at(&grid, cell),
            Some(slot),
            "slot {slot}: the GPU's world cell {cell:?} maps back to it on the CPU"
        );
    }
}

/// A CPU write never lands in a buffer that one of the frames in flight reads.
#[test]
fn each_write_keeps_the_frames_in_flight_unchanged() {
    let Some(device) = test_gpu::device() else {
        return;
    };
    let mut slot = super::gpu::Slot::default();
    let used: Vec<u32> = (0..9u8)
        .map(|k| {
            slot.write(device.as_ref(), &[k; 64], "slot").unwrap();
            slot.index()
        })
        .collect();
    let frames = crate::Renderer::MAX_FRAMES_IN_FLIGHT;
    for w in used.windows(frames) {
        let distinct: std::collections::BTreeSet<_> = w.iter().collect();
        assert_eq!(distinct.len(), frames, "{used:?}");
    }
}
