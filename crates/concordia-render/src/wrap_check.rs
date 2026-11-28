//! The shared `wrap` shader helper against Rust's `rem_euclid` on the GPU (M8 8.12b). NVIDIA's
//! compiler returned wrong signed remainders for negative operands; lavapipe and Metal compute
//! them as C does, so this fails only on drivers like NVIDIA's when the helper regresses.

use std::num::NonZeroU64;

use concordia_rhi::{BufferDesc, BufferUsage, Command, MemoryLocation};

use crate::test_gpu;

#[test]
fn signed_wrap_is_euclidean_on_the_gpu() {
    let Some(device) = test_gpu::device() else {
        return;
    };
    let count = 1024u32;
    let out = device
        .create_buffer(&BufferDesc {
            size: NonZeroU64::new(u64::from(count) * 16).unwrap(),
            usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
            memory: MemoryLocation::GpuOnly,
            label: "wrap out".into(),
        })
        .unwrap();
    let index = device.buffer_index(out).unwrap().0;
    let pipeline = test_gpu::compute(device.as_ref(), "wrap_check.slang", "wrap_check");
    let push: Vec<u8> = [index, count]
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
    let mut wrong = Vec::new();
    for i in 0..count as i32 {
        let a = i - count as i32 / 2;
        let n = 1 + i % 13;
        let want = [
            a.rem_euclid(n),
            a.rem_euclid(12),
            (a - 7).rem_euclid(6),
            (a + 5).rem_euclid(6),
        ];
        let at = i as usize * 4;
        let have: Vec<i32> = got[at..at + 4].iter().map(|w| *w as i32).collect();
        if have != want {
            wrong.push((a, n, have, want));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {count} wrong, e.g. (a, n, gpu, cpu) {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(4)]
    );
}
